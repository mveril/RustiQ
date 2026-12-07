use std::{
    mem::MaybeUninit,
    ops::{Index, IndexMut},
    sync::Arc,
};

use rayon::prelude::*;
use thiserror::Error;

use super::index::EriIndex;

#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum CompactEriBuildError {
    #[error("expected {expected} compact ERI values, received {actual}")]
    InvalidLength { expected: usize, actual: usize },
}

/// Compact AO ERI values. Clones share storage until a value is modified.
#[derive(Debug, Clone)]
pub struct CompactEri {
    storage: Arc<[f64]>,
}

impl CompactEri {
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
        if size == 0 {
            0
        } else {
            EriIndex::new(size - 1, size - 1, size - 1, size - 1).0 + 1
        }
    }

    pub(crate) fn checked_storage_len(basis_functions: usize) -> Option<usize> {
        fn triangular(value: usize) -> Option<usize> {
            let next = value.checked_add(1)?;
            if value.is_multiple_of(2) {
                (value / 2).checked_mul(next)
            } else {
                value.checked_mul(next / 2)
            }
        }

        triangular(triangular(basis_functions)?)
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
            storage: values.into(),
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

    #[allow(
        dead_code,
        reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
    )]
    #[must_use]
    pub fn Zeroed(size: usize) -> Self {
        Self {
            storage: (0..Self::storage_len(size)).map(|_| 0.0).collect(),
        }
    }

    /// Builds a compact ERI tensor from values yielded in compact storage order.
    #[allow(
        unsafe_code,
        reason = "Initializing the Arc slice in place avoids duplicating the potentially multi-gigabyte ERI buffer"
    )]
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

    pub(crate) fn from_cancellable_values(
        size: usize,
        token: &crate::cancellation::CancellationToken,
        value: impl Fn(usize) -> f64 + Sync,
    ) -> Result<Self, crate::cancellation::Cancelled> {
        token.check()?;
        let len = Self::storage_len(size);
        Self::try_initialize_storage(len, |slots| {
            // Tiny tensors are cheaper to fill locally than to schedule in Rayon.
            if len <= 6 {
                for (index, slot) in slots.iter_mut().enumerate() {
                    slot.write(value(index));
                }
                return token.check();
            }
            slots
                .par_chunks_mut(32)
                .enumerate()
                .try_for_each(|(batch, slots)| {
                    token.check()?;
                    for (offset, slot) in slots.iter_mut().enumerate() {
                        slot.write(value(batch * 32 + offset));
                    }
                    Ok::<_, crate::cancellation::Cancelled>(())
                })?;
            token.check()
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
    }

    #[allow(
        unsafe_code,
        reason = "Completing the in-place allocation after every slot was initialized avoids a second ERI buffer"
    )]
    fn try_initialize_storage<E>(
        storage_len: usize,
        initialize: impl FnOnce(&mut [MaybeUninit<f64>]) -> Result<(), E>,
    ) -> Result<Self, E> {
        let mut storage = Arc::<[f64]>::new_uninit_slice(storage_len);
        let slots =
            Arc::get_mut(&mut storage).expect("newly allocated ERI storage must be uniquely owned");
        initialize(slots)?;

        // SAFETY: The private initializers return Ok only after writing every
        // slot. An error or panic drops Arc<[MaybeUninit<f64>]> without assuming
        // initialization, including a partially cancelled parallel fill.
        let storage = unsafe { storage.assume_init() };
        Ok(Self { storage })
    }
}

impl Index<EriIndex> for CompactEri {
    type Output = f64;

    fn index(&self, index: EriIndex) -> &Self::Output {
        &self.storage[index.0]
    }
}

impl IndexMut<EriIndex> for CompactEri {
    fn index_mut(&mut self, index: EriIndex) -> &mut Self::Output {
        &mut Arc::make_mut(&mut self.storage)[index.0]
    }
}

impl Index<(usize, usize, usize, usize)> for CompactEri {
    type Output = f64;

    fn index(&self, index: (usize, usize, usize, usize)) -> &Self::Output {
        let (mu, nu, lambda, sigma) = index;
        &self[EriIndex::new(mu, nu, lambda, sigma)]
    }
}

impl IndexMut<(usize, usize, usize, usize)> for CompactEri {
    fn index_mut(&mut self, index: (usize, usize, usize, usize)) -> &mut Self::Output {
        let (mu, nu, lambda, sigma) = index;
        &mut self[EriIndex::new(mu, nu, lambda, sigma)]
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn cancellation_from_a_parallel_batch_discards_partial_storage() {
        let token = crate::cancellation::CancellationToken::new();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(2)
            .build()
            .unwrap();
        let result = pool.install(|| {
            super::CompactEri::from_cancellable_values(16, &token, |index| {
                assert!(rayon::current_thread_index().is_some());
                if index == 0 {
                    token.cancel();
                }
                1.0
            })
        });
        assert!(matches!(result, Err(crate::cancellation::Cancelled)));
    }

    use super::*;
    use crate::eri::index::PairIndex;
    use ndarray::Array4;
    use proptest::prelude::*;

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "Persistence and copy-on-write tests require exact preservation of stored values"
    )]
    fn clones_share_values_and_detach_on_mutation() {
        let mut original = CompactEri::Zeroed(2);
        original[(0, 0, 0, 0)] = 1.0;
        let mut cloned = original.clone();
        assert_eq!(
            original.ordered_values().as_ptr(),
            cloned.ordered_values().as_ptr()
        );
        cloned[EriIndex::new(0, 0, 0, 0)] = 2.0;
        assert_eq!(original[(0, 0, 0, 0)], 1.0);
        assert_eq!(cloned[(0, 0, 0, 0)], 2.0);
        original[(0, 0, 0, 0)] = 3.0;
        assert_eq!(cloned[(0, 0, 0, 0)], 2.0);
    }

    #[test]
    fn test_compact_eri_allocates_unique_quartets() {
        let basis_functions = 4;
        let pair_count = basis_functions * (basis_functions + 1) / 2;
        let unique_quartets = pair_count * (pair_count + 1) / 2;

        let eri = CompactEri::Zeroed(basis_functions);

        assert_eq!(eri.storage.len(), unique_quartets);
    }

    #[test]
    fn test_storage_len_matches_pair_of_pairs_triangular_count() {
        for basis_functions in 0..=256 {
            let pair_count = basis_functions * (basis_functions + 1) / 2;
            let unique_quartets = pair_count * (pair_count + 1) / 2;

            assert_eq!(CompactEri::storage_len(basis_functions), unique_quartets);
        }
    }

    #[test]
    fn checked_storage_len_rejects_overflowing_basis_function_counts() {
        assert_eq!(CompactEri::checked_storage_len(usize::MAX), None);
        assert_eq!(CompactEri::checked_storage_len(4), Some(55));
    }

    #[test]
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

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "Symmetry and storage indexing must retrieve the exact stored fixture values"
    )]
    fn test_compact_eri_indexes_eightfold_symmetry() {
        let mut eri = CompactEri::Zeroed(4);

        eri[(0, 1, 2, 3)] = 42.0;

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

    #[test]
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
        let mut compact = CompactEri::Zeroed(basis_functions);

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
                        compact[(mu, nu, lambda, sigma)] = value;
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

    #[test]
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

    #[test]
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
        #[test]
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

    #[test]
    fn test_parallel_eri_storage_handles_empty_and_singleton_tensors() {
        let empty =
            CompactEri::from_ordered_values_par_iter(0, rayon::iter::empty::<f64>()).unwrap();
        assert!(empty.is_empty());

        let singleton =
            CompactEri::from_ordered_values_par_iter(1, rayon::iter::once(2.75_f64)).unwrap();
        assert_eq!(singleton.ordered_values(), &[2.75]);
    }

    #[test]
    fn test_in_place_storage_initialization_miri() {
        let expected = [0.25, 1.25, 2.25, 3.25, 4.25, 5.25];
        let eri = CompactEri::from_ordered_values_iter(2, expected.into_iter()).unwrap();

        assert_eq!(eri.ordered_values(), expected);
    }

    #[test]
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

    #[test]
    fn test_compact_eri_zero_size_has_no_storage() {
        let eri = CompactEri::Zeroed(0);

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
