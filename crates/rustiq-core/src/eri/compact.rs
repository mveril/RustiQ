use std::{
    mem::MaybeUninit,
    ops::{Index, IndexMut},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};

use rayon::prelude::*;
use thiserror::Error;

use super::index::{triangular_number, EriIndex};
use crate::cancellation::CancellationCheck;

const FILL_BATCH_SIZE: usize = 32;
const UPDATE_INTERVAL: Duration = Duration::from_millis(125);

#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum CompactEriBuildError {
    #[error("expected {expected} compact ERI values, received {actual}")]
    InvalidLength { expected: usize, actual: usize },
    #[error("could not allocate {values} AO ERI values")]
    AllocationFailed { values: usize },
}

enum StorageInitError<E> {
    Allocation,
    Initialization(E),
}

/// Compact AO ERI values. Clones share storage; use [`Self::try_make_mut`]
/// or [`Self::try_set`] to request explicit, budgeted mutable access.
#[derive(Debug, Clone)]
pub struct CompactEri {
    storage: Arc<Vec<f64>>,
    pub(crate) computation_version: u32,
}

impl CompactEri {
    /// Obtains mutable access, reserving a copy only when storage is shared.
    ///
    /// The budget applies to the additional payload, not existing allocations.
    ///
    /// # Errors
    /// Returns an error if detaching exceeds the budget or allocation fails.
    ///
    /// # Panics
    /// Panics only if the internal unique-ownership invariant is violated.
    pub fn try_make_mut(
        &mut self,
        limit: crate::config::MemoryLimit,
    ) -> Result<CompactEriMut<'_>, super::EriError> {
        if Arc::get_mut(&mut self.storage).is_none() {
            let len = self.storage.len();
            let required = (len * std::mem::size_of::<f64>()) as u64;
            let budget = limit.resolve()?.as_u64();
            if required > budget {
                return Err(super::EriError::MemoryBudgetExceeded {
                    required,
                    limit: budget,
                });
            }
            let mut values = Vec::new();
            values
                .try_reserve_exact(len)
                .map_err(|_| super::EriError::AllocationFailed { values: len })?;
            values.extend_from_slice(&self.storage);
            self.storage = Arc::new(values);
        }
        Ok(CompactEriMut {
            storage: Arc::get_mut(&mut self.storage)
                .expect("ERI storage is unique")
                .as_mut_slice(),
        })
    }

    /// Sets an integral, copying shared storage only when it fits the budget.
    ///
    /// # Errors
    /// Returns an error for an invalid index, insufficient budget or failed allocation.
    pub fn try_set(
        &mut self,
        index: (usize, usize, usize, usize),
        value: f64,
        limit: crate::config::MemoryLimit,
    ) -> Result<(), super::EriError> {
        let i = EriIndex::checked_new(index.0, index.1, index.2, index.3)
            .filter(|i| i.0 < self.storage.len())
            .ok_or(super::EriError::InvalidIndex { index })?;
        self.try_make_mut(limit)?[i] = value;
        Ok(())
    }

    #[allow(
        dead_code,
        reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
    )]
    #[must_use]
    pub fn len(&self) -> usize {
        self.storage.len()
    }

    #[allow(
        dead_code,
        reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
    )]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.storage.is_empty()
    }

    pub(crate) fn storage_len(size: usize) -> usize {
        Self::checked_storage_len(size).expect("compact ERI length fits")
    }

    pub(crate) fn checked_storage_len(basis_functions: usize) -> Option<usize> {
        triangular_number(triangular_number(basis_functions)?)
    }

    /// Allocates a zeroed tensor within the given payload budget.
    ///
    /// # Errors
    /// Returns an error if its size overflows, exceeds the budget, or cannot be reserved.
    pub fn try_zeroed(
        size: usize,
        limit: crate::config::MemoryLimit,
    ) -> Result<Self, super::EriError> {
        let len = super::check_eri_budget(size, limit.resolve()?.as_u64())?;
        Self::try_initialize_storage(len, |slots| {
            for slot in slots.iter_mut() {
                slot.write(0.0);
            }
            Ok::<_, std::convert::Infallible>(())
        })
        .map_err(|error| match error {
            StorageInitError::Allocation => super::EriError::AllocationFailed { values: len },
            StorageInitError::Initialization(never) => match never {},
        })
    }

    /// Returns the values in the stable compact ordering used by persistence.
    pub(crate) fn ordered_values(&self) -> &[f64] {
        &self.storage
    }

    /// Builds an ERI tensor from values in the stable compact ordering.
    pub(crate) fn from_ordered_values(
        basis_functions: usize,
        values: Vec<f64>,
    ) -> Result<Self, CompactEriBuildError> {
        let expected = Self::storage_len(basis_functions);
        let actual = values.len();
        if actual != expected {
            return Err(CompactEriBuildError::InvalidLength { expected, actual });
        }
        Ok(Self {
            storage: Arc::new(values),
            computation_version: crate::persistence::AO_ERI_COMPUTATION_VERSION,
        })
    }

    /// Builds a compact ERI tensor directly from an exact-size iterator.
    pub(crate) fn from_ordered_values_iter<I>(
        basis_functions: usize,
        values: I,
    ) -> Result<Self, CompactEriBuildError>
    where
        I: ExactSizeIterator<Item = f64>,
    {
        let expected = Self::storage_len(basis_functions);
        let actual = values.len();
        if actual != expected {
            return Err(CompactEriBuildError::InvalidLength { expected, actual });
        }

        let mut values = values;
        Self::from_exact_len_with(expected, |slots| {
            let initialized =
                slots
                    .iter_mut()
                    .zip(&mut values)
                    .fold(0, |initialized, (slot, value)| {
                        slot.write(value);
                        initialized + 1
                    });
            if initialized == expected && values.next().is_some() {
                initialized.saturating_add(1)
            } else {
                initialized
            }
        })
    }

    /// Builds a compact ERI tensor from values yielded in compact storage order.
    pub(crate) fn from_ordered_values_par_iter<I>(
        size: usize,
        par_iter: I,
    ) -> Result<Self, CompactEriBuildError>
    where
        I: IndexedParallelIterator<Item = f64>,
    {
        let storage_len = Self::storage_len(size);
        let actual = par_iter.len();
        if actual != storage_len {
            return Err(CompactEriBuildError::InvalidLength {
                expected: storage_len,
                actual,
            });
        }

        Self::from_exact_len_with(storage_len, |slots| {
            par_iter
                .zip(slots.par_iter_mut())
                .fold(
                    || 0,
                    |initialized, (value, slot)| {
                        slot.write(value);
                        initialized + 1
                    },
                )
                .sum()
        })
    }

    pub(crate) fn from_cancellable_values<T: CancellationCheck>(
        size: usize,
        token: &T,
        progress: Option<&mut dyn FnMut(usize)>,
        value: impl Fn(usize) -> f64 + Sync,
    ) -> Result<Self, super::EriError> {
        token
            .check()
            .map_err(Into::<crate::cancellation::Cancelled>::into)?;
        let len = Self::storage_len(size);
        Self::try_initialize_storage(len, |slots| {
            // Tiny tensors are cheaper to fill locally than to schedule in Rayon.
            if len <= 6 {
                for (index, slot) in slots.iter_mut().enumerate() {
                    slot.write(value(index));
                }
                return token.check();
            }
            if let Some(report) = progress {
                fill_with_progress(slots, token, &value, report)?;
            } else {
                fill_batches(slots, 0, token, &value, |_| {})?;
            }
            token.check()
        })
        .map_err(|error| match error {
            StorageInitError::Allocation => super::EriError::AllocationFailed { values: len },
            StorageInitError::Initialization(error) => super::EriError::Cancelled(error.into()),
        })
    }

    fn from_exact_len_with(
        storage_len: usize,
        initialize: impl FnOnce(&mut [MaybeUninit<f64>]) -> usize,
    ) -> Result<Self, CompactEriBuildError> {
        Self::try_initialize_storage(storage_len, |slots| {
            let actual = initialize(slots);
            if actual != storage_len {
                return Err(CompactEriBuildError::InvalidLength {
                    expected: storage_len,
                    actual,
                });
            }
            Ok(())
        })
        .map_err(|error| match error {
            StorageInitError::Allocation => CompactEriBuildError::AllocationFailed {
                values: storage_len,
            },
            StorageInitError::Initialization(error) => error,
        })
    }

    #[allow(
        unsafe_code,
        reason = "Completing the in-place allocation after every slot was initialized avoids a second ERI buffer"
    )]
    fn try_initialize_storage<E>(
        storage_len: usize,
        initialize: impl FnOnce(&mut [MaybeUninit<f64>]) -> Result<(), E>,
    ) -> Result<Self, StorageInitError<E>> {
        let mut storage = Vec::<f64>::new();
        storage
            .try_reserve_exact(storage_len)
            .map_err(|_| StorageInitError::Allocation)?;
        initialize(&mut storage.spare_capacity_mut()[..storage_len])
            .map_err(StorageInitError::Initialization)?;

        // SAFETY: The private initializers return Ok only after writing every
        // slot. An error or panic drops an empty Vec without assuming
        // initialization, including a partially cancelled parallel fill.
        unsafe { storage.set_len(storage_len) };
        Ok(Self {
            storage: Arc::new(storage),
            computation_version: crate::persistence::AO_ERI_COMPUTATION_VERSION,
        })
    }
}

fn fill_batches<T: CancellationCheck>(
    slots: &mut [MaybeUninit<f64>],
    offset: usize,
    token: &T,
    value: &(impl Fn(usize) -> f64 + Sync),
    batch_completed: impl Fn(usize) + Sync,
) -> Result<(), T::Error> {
    slots
        .par_chunks_mut(FILL_BATCH_SIZE)
        .enumerate()
        .try_for_each(|(batch, slots)| {
            token.check()?;
            for (index, slot) in slots.iter_mut().enumerate() {
                slot.write(value(offset + batch * FILL_BATCH_SIZE + index));
            }
            batch_completed(slots.len());
            Ok(())
        })
}

fn fill_with_progress<T: CancellationCheck>(
    slots: &mut [MaybeUninit<f64>],
    token: &T,
    value: &(impl Fn(usize) -> f64 + Sync),
    report: &mut dyn FnMut(usize),
) -> Result<(), T::Error> {
    let len = slots.len();
    // An external caller can observe progress while Rayon fills one continuous
    // range. Blocking a Rayon worker here could starve its own pool.
    if rayon::current_thread_index().is_none() {
        let completed = AtomicUsize::new(0);
        let result = thread::scope(|scope| {
            let (done, completion) = mpsc::channel::<()>();
            let slots = &mut *slots;
            let completed = &completed;
            let worker = thread::Builder::new()
                .spawn_scoped(scope, move || {
                    let _done = done;
                    fill_batches(slots, 0, token, value, |count| {
                        // This counter describes completed writes. The observer
                        // never reads the storage while the workers own it.
                        completed.fetch_add(count, Ordering::Relaxed);
                    })
                })
                .ok()?;
            let mut last = 0;
            while completion.recv_timeout(UPDATE_INTERVAL) == Err(mpsc::RecvTimeoutError::Timeout) {
                let count = completed.load(Ordering::Relaxed);
                if count > last && count < len {
                    report(count);
                    last = count;
                }
            }
            Some(
                worker
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            )
        });
        if let Some(result) = result {
            return result;
        }
    }

    // Keep nested executions in the caller's Rayon pool. Each window returns
    // control to the observer and adapts to changes in the cost of the entries.
    let mut completed = 0;
    let mut window = FILL_BATCH_SIZE * rayon::current_num_threads();
    let mut last_update = Instant::now();
    while completed < len {
        let end = completed + window.min(len - completed);
        let start = Instant::now();
        fill_batches(&mut slots[completed..end], completed, token, value, |_| {})?;
        completed = end;
        token.check()?;
        let now = Instant::now();
        if completed < len && now.duration_since(last_update) >= UPDATE_INTERVAL {
            report(completed);
            last_update = now;
            token.check()?;
        }
        let elapsed = now.duration_since(start);
        if elapsed < Duration::from_millis(25) {
            window = window.saturating_mul(2);
        } else if elapsed > Duration::from_millis(100) {
            window = (window / 2).max(FILL_BATCH_SIZE);
        }
    }
    Ok(())
}

impl Index<EriIndex> for CompactEri {
    type Output = f64;

    fn index(&self, index: EriIndex) -> &Self::Output {
        &self.storage[index.0]
    }
}

impl Index<(usize, usize, usize, usize)> for CompactEri {
    type Output = f64;

    fn index(&self, index: (usize, usize, usize, usize)) -> &Self::Output {
        let (mu, nu, lambda, sigma) = index;
        &self[EriIndex::new(mu, nu, lambda, sigma)]
    }
}

/// Exclusive mutable view of compact AO ERI values.
///
/// Constructed by [`CompactEri::try_make_mut`]; indexing never allocates.
#[derive(Debug)]
pub struct CompactEriMut<'a> {
    storage: &'a mut [f64],
}

impl Index<EriIndex> for CompactEriMut<'_> {
    type Output = f64;

    fn index(&self, index: EriIndex) -> &Self::Output {
        &self.storage[index.0]
    }
}

impl IndexMut<EriIndex> for CompactEriMut<'_> {
    fn index_mut(&mut self, index: EriIndex) -> &mut Self::Output {
        &mut self.storage[index.0]
    }
}

impl Index<(usize, usize, usize, usize)> for CompactEriMut<'_> {
    type Output = f64;

    fn index(&self, index: (usize, usize, usize, usize)) -> &Self::Output {
        let (mu, nu, lambda, sigma) = index;
        &self[EriIndex::new(mu, nu, lambda, sigma)]
    }
}

impl IndexMut<(usize, usize, usize, usize)> for CompactEriMut<'_> {
    fn index_mut(&mut self, index: (usize, usize, usize, usize)) -> &mut Self::Output {
        let (mu, nu, lambda, sigma) = index;
        &mut self[EriIndex::new(mu, nu, lambda, sigma)]
    }
}

#[cfg(test)]
mod tests {
    #[cfg_attr(
        target_family = "wasm",
        ignore = "Parallel or allocator-specific behavior not yet qualified (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn allocation_failure_is_recoverable() {
        let result = super::CompactEri::try_initialize_storage(usize::MAX, |_| Ok::<_, ()>(()));
        assert!(matches!(result, Err(super::StorageInitError::Allocation)));
        let limit = crate::config::MemoryLimit::Fixed(bytesize::ByteSize::b(48));
        let eri = super::CompactEri::try_zeroed(2, limit).unwrap();
        assert_eq!(eri.ordered_values(), &[0.0; 6]);
        assert!(matches!(
            super::CompactEri::try_zeroed(
                2,
                crate::config::MemoryLimit::Fixed(bytesize::ByteSize::b(47))
            ),
            Err(crate::eri::EriError::MemoryBudgetExceeded { .. })
        ));
    }
    #[cfg_attr(target_family = "wasm", ignore = "Requires native threads or panic unwinding")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn cancellation_from_a_parallel_batch_discards_partial_storage() {
        let token = crate::cancellation::CancellationTokenSource::new();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(2)
            .build()
            .unwrap();
        let result = pool.install(|| {
            super::CompactEri::from_cancellable_values(16, &token, None, |index| {
                assert!(rayon::current_thread_index().is_some());
                if index == 0 {
                    token.cancel();
                }
                1.0
            })
        });
        assert!(matches!(
            result,
            Err(crate::eri::EriError::Cancelled(
                crate::cancellation::Cancelled
            ))
        ));
    }

    #[cfg_attr(target_family = "wasm", ignore = "Requires native threads or panic unwinding")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn observed_parallel_fill_reports_ordered_counts_and_preserves_storage() {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .unwrap();
        pool.install(|| {
            let caller = std::thread::current().id();
            let token = crate::cancellation::NeverCancellationToken;
            let mut counts = Vec::new();
            let observed = CompactEri::from_cancellable_values(
                16,
                &token,
                Some(&mut |count| {
                    assert_eq!(std::thread::current().id(), caller);
                    counts.push(count);
                }),
                |index| {
                    if index == 0 {
                        std::thread::sleep(Duration::from_millis(130));
                    }
                    f64::from(u32::try_from(index).unwrap())
                },
            )
            .unwrap();
            let expected = CompactEri::from_cancellable_values(16, &token, None, |index| {
                f64::from(u32::try_from(index).unwrap())
            })
            .unwrap();
            assert_eq!(observed.ordered_values(), expected.ordered_values());
            assert_ne!(counts, [] as [usize; 0]);
            assert!(counts.windows(2).all(|pair| pair[0] < pair[1]));
            assert!(counts
                .into_iter()
                .all(|count| count > 0 && count < expected.len()));
        });
    }

    #[cfg_attr(target_family = "wasm", ignore = "Requires native threads or panic unwinding")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn cancellation_from_external_progress_discards_partial_storage() {
        let caller = std::thread::current().id();
        let source = crate::cancellation::CancellationTokenSource::new();
        let mut counts = Vec::new();
        let result = CompactEri::from_cancellable_values(
            4,
            &source,
            Some(&mut |count| {
                assert_eq!(std::thread::current().id(), caller);
                counts.push(count);
                source.cancel();
            }),
            |index| {
                // Leave the first batch free to finish while another batch
                // waits for the observer. Bound the wait if reporting breaks.
                if index == FILL_BATCH_SIZE {
                    let start = Instant::now();
                    while !source.is_cancelled() && start.elapsed() < Duration::from_secs(3) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
                1.0
            },
        );
        assert!(matches!(
            result,
            Err(crate::eri::EriError::Cancelled(
                crate::cancellation::Cancelled
            ))
        ));
        assert_eq!(counts, [FILL_BATCH_SIZE]);
    }

    use super::*;
    use crate::eri::index::PairIndex;
    use ndarray::Array4;
    use proptest::prelude::*;

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    #[allow(
        clippy::float_cmp,
        reason = "Persistence and copy-on-write tests require exact preservation of stored values"
    )]
    fn clones_share_values_and_detach_on_mutation() {
        let mut original = CompactEri::try_zeroed(2, crate::config::MemoryLimit::Auto).unwrap();
        original
            .try_set((0, 0, 0, 0), 1.0, crate::config::MemoryLimit::Auto)
            .unwrap();
        let mut cloned = original.clone();
        assert!(matches!(
            cloned.try_set((usize::MAX, 0, 0, 0), 2.0, crate::config::MemoryLimit::Auto),
            Err(crate::eri::EriError::InvalidIndex { .. })
        ));
        assert_eq!(
            original.ordered_values().as_ptr(),
            cloned.ordered_values().as_ptr()
        );
        assert!(matches!(
            cloned.try_set(
                (0, 0, 0, 0),
                2.0,
                crate::config::MemoryLimit::Fixed(bytesize::ByteSize::b(1))
            ),
            Err(crate::eri::EriError::MemoryBudgetExceeded { .. })
        ));
        assert_eq!(
            original.ordered_values().as_ptr(),
            cloned.ordered_values().as_ptr()
        );
        assert_eq!(cloned[(0, 0, 0, 0)], 1.0);
        {
            let mut values = cloned
                .try_make_mut(crate::config::MemoryLimit::Fixed(bytesize::ByteSize::b(48)))
                .unwrap();
            values[(0, 0, 0, 0)] = 2.0;
            values[(0, 0, 1, 1)] = 4.0;
        }
        assert_eq!(original[(0, 0, 1, 1)], 0.0);
        assert_eq!(cloned[(0, 0, 1, 1)], 4.0);
        assert_eq!(original[(0, 0, 0, 0)], 1.0);
        assert_eq!(cloned[(0, 0, 0, 0)], 2.0);
        original
            .try_set(
                (0, 0, 0, 0),
                3.0,
                crate::config::MemoryLimit::Fixed(bytesize::ByteSize::b(1)),
            )
            .unwrap();
        assert_eq!(cloned[(0, 0, 0, 0)], 2.0);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_compact_eri_allocates_unique_quartets() {
        let basis_functions = 4;
        let pair_count = basis_functions * (basis_functions + 1) / 2;
        let unique_quartets = pair_count * (pair_count + 1) / 2;

        let eri =
            CompactEri::try_zeroed(basis_functions, crate::config::MemoryLimit::Auto).unwrap();

        assert_eq!(eri.storage.len(), unique_quartets);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_storage_len_matches_pair_of_pairs_triangular_count() {
        for basis_functions in 0..=256 {
            let pair_count = basis_functions * (basis_functions + 1) / 2;
            let unique_quartets = pair_count * (pair_count + 1) / 2;

            assert_eq!(CompactEri::storage_len(basis_functions), unique_quartets);
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn checked_storage_len_rejects_overflowing_basis_function_counts() {
        assert_eq!(CompactEri::checked_storage_len(usize::MAX), None);
        assert_eq!(CompactEri::checked_storage_len(4), Some(55));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_compact_index_decoding_round_trips() {
        for basis_functions in 0..=64 {
            for compact_index in 0..CompactEri::storage_len(basis_functions) {
                let (pair_pq, pair_rs) = PairIndex(compact_index).indices();
                let (mu, nu) = PairIndex(pair_pq).indices();
                let (lambda, sigma) = PairIndex(pair_rs).indices();

                assert!(mu < basis_functions);
                assert!(nu <= mu);
                assert!(lambda < basis_functions);
                assert!(sigma <= lambda);
                assert_eq!(
                    EriIndex::new(mu, nu, lambda, sigma).0,
                    compact_index,
                    "round-trip mismatch for size {basis_functions} at {compact_index}"
                );
            }
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    #[allow(
        clippy::float_cmp,
        reason = "Symmetry and storage indexing must retrieve the exact stored fixture values"
    )]
    fn test_compact_eri_indexes_eightfold_symmetry() {
        let mut eri = CompactEri::try_zeroed(4, crate::config::MemoryLimit::Auto).unwrap();

        eri.try_set((0, 1, 2, 3), 42.0, crate::config::MemoryLimit::Auto)
            .unwrap();

        for index in [
            (0, 1, 2, 3),
            (1, 0, 2, 3),
            (0, 1, 3, 2),
            (1, 0, 3, 2),
            (2, 3, 0, 1),
            (3, 2, 0, 1),
            (2, 3, 1, 0),
            (3, 2, 1, 0),
        ] {
            assert_eq!(eri[index], 42.0);
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    #[allow(
        clippy::float_cmp,
        reason = "Symmetry and storage indexing must retrieve the exact stored fixture values"
    )]
    fn test_compact_eri_matches_dense_array4_with_eri_symmetry() {
        let basis_functions = 5;
        let mut dense = Array4::zeros((
            basis_functions,
            basis_functions,
            basis_functions,
            basis_functions,
        ));
        let mut compact =
            CompactEri::try_zeroed(basis_functions, crate::config::MemoryLimit::Auto).unwrap();

        for mu in 0..basis_functions {
            for nu in 0..=mu {
                for lambda in 0..basis_functions {
                    for sigma in 0..=lambda {
                        let pair_left = EriIndex::new(mu, nu, 0, 0).0;
                        let pair_right = EriIndex::new(lambda, sigma, 0, 0).0;
                        if pair_left < pair_right {
                            continue;
                        }

                        let value = unique_value(mu, nu, lambda, sigma);
                        compact
                            .try_set(
                                (mu, nu, lambda, sigma),
                                value,
                                crate::config::MemoryLimit::Auto,
                            )
                            .unwrap();
                        for index in eri_permutations(mu, nu, lambda, sigma) {
                            dense[index] = value;
                        }
                    }
                }
            }
        }

        for mu in 0..basis_functions {
            for nu in 0..basis_functions {
                for lambda in 0..basis_functions {
                    for sigma in 0..basis_functions {
                        assert_eq!(
                            compact[(mu, nu, lambda, sigma)],
                            dense[(mu, nu, lambda, sigma)],
                            "mismatch for ({mu}, {nu}, {lambda}, {sigma})"
                        );
                    }
                }
            }
        }
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Parallel or allocator-specific behavior not yet qualified (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    #[allow(
        clippy::cast_precision_loss,
        reason = "Fixture dimensions and quadrature orders are small enough to be represented exactly in f64"
    )]
    #[allow(
        clippy::float_cmp,
        reason = "Symmetry and storage indexing must retrieve the exact stored fixture values"
    )]
    fn test_compact_eri_from_ordered_values_par_iter_uses_compact_order() {
        let basis_functions = 5;
        let storage_len = CompactEri::storage_len(basis_functions);

        let eri = CompactEri::from_ordered_values_par_iter(
            basis_functions,
            (0..storage_len)
                .into_par_iter()
                .map(|compact_index| compact_index as f64 + 0.25),
        )
        .unwrap();

        assert_eq!(eri[(0, 0, 0, 0)], 0.25);
        assert_eq!(eri[(1, 0, 0, 0)], 1.25);
        assert_eq!(eri[(1, 0, 1, 0)], 2.25);
        assert_eq!(
            eri[(4, 4, 4, 4)],
            CompactEri::storage_len(basis_functions) as f64 - 0.75
        );
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_compact_eri_from_exact_size_iterator_rejects_invalid_length() {
        let error = CompactEri::from_ordered_values_iter(2, [0.5, 1.5].into_iter()).unwrap_err();

        assert_eq!(
            error,
            CompactEriBuildError::InvalidLength {
                expected: 6,
                actual: 2,
            }
        );
    }

    proptest! {
        #[cfg_attr(
            target_family = "wasm",
            ignore = "Property runner portability not yet qualified (#336)"
        )]
        #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
        fn test_compact_eri_from_ordered_values_par_iter_rejects_invalid_lengths(
            basis_functions in 0usize..=8,
            values in prop::collection::vec(any::<f64>(), 0..300),
        ) {
            let expected = CompactEri::storage_len(basis_functions);
            let actual = values.len();
            prop_assume!(actual != expected);

            let error = CompactEri::from_ordered_values_par_iter(
                basis_functions,
                values.into_par_iter(),
            )
            .unwrap_err();

            prop_assert_eq!(
                error,
                CompactEriBuildError::InvalidLength { expected, actual }
            );
        }
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Parallel or allocator-specific behavior not yet qualified (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_parallel_eri_storage_handles_empty_and_singleton_tensors() {
        let empty =
            CompactEri::from_ordered_values_par_iter(0, rayon::iter::empty::<f64>()).unwrap();
        assert!(empty.is_empty());

        let singleton =
            CompactEri::from_ordered_values_par_iter(1, rayon::iter::once(2.75_f64)).unwrap();
        assert_eq!(singleton.ordered_values(), &[2.75]);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Parallel or allocator-specific behavior not yet qualified (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_in_place_storage_initialization_miri() {
        let expected = [0.25, 1.25, 2.25, 3.25, 4.25, 5.25];
        let eri = CompactEri::from_ordered_values_iter(2, expected.into_iter()).unwrap();

        assert_eq!(eri.ordered_values(), expected);
    }

    #[cfg_attr(target_family = "wasm", ignore = "Requires native threads or panic unwinding")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_parallel_eri_storage_does_not_complete_after_iterator_panic() {
        let result = std::panic::catch_unwind(|| {
            CompactEri::from_ordered_values_par_iter(
                2,
                (0..6).into_par_iter().map(|index| {
                    assert_ne!(index, 3, "intentional evaluator panic");
                    f64::from(index)
                }),
            )
            .unwrap();
        });
        assert!(result.is_err());
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_compact_eri_zero_size_has_no_storage() {
        let eri = CompactEri::try_zeroed(0, crate::config::MemoryLimit::Auto).unwrap();

        assert!(eri.storage.is_empty());
    }

    #[allow(
        clippy::cast_precision_loss,
        reason = "Fixture dimensions and quadrature orders are small enough to be represented exactly in f64"
    )]
    fn unique_value(mu: usize, nu: usize, lambda: usize, sigma: usize) -> f64 {
        let compact_index = EriIndex::new(mu, nu, lambda, sigma).0;
        compact_index as f64 + 0.25
    }

    fn eri_permutations(
        mu: usize,
        nu: usize,
        lambda: usize,
        sigma: usize,
    ) -> [(usize, usize, usize, usize); 8] {
        [
            (mu, nu, lambda, sigma),
            (nu, mu, lambda, sigma),
            (mu, nu, sigma, lambda),
            (nu, mu, sigma, lambda),
            (lambda, sigma, mu, nu),
            (sigma, lambda, mu, nu),
            (lambda, sigma, nu, mu),
            (sigma, lambda, nu, mu),
        ]
    }
}
