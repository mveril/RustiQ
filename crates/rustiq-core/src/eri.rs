// src/eri.rs
#![allow(
    non_snake_case,
    reason = "Symbols follow established matrix and Gaussian integral notation"
)]

#[cfg(test)]
use mendeleev::Element;
use std::f64::consts::PI;
#[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
#[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
use std::time::{Duration, Instant};
mod compact;
#[cfg(feature = "experimental-stored-integral")]
pub(crate) mod experimental;
pub(crate) use compact::CompactEriBuildError;
pub use compact::{CompactEri, CompactEriMut};
pub(crate) mod index;
use crate::basis::gaussian::basis::Basis;
#[cfg(not(feature = "experimental-stored-integral"))]
use crate::basis::gaussian::basis::{gaussian_product_center, hermite_terms, HermiteTerm};
use crate::calculation::EriProgress;
#[cfg(not(feature = "experimental-stored-integral"))]
use crate::cancellation::CancellationKind;
use crate::cancellation::CancellationToken;
use crate::config::{validated::PositiveFiniteF64, DEFAULT_ERI_SCHWARZ_THRESHOLD};
#[cfg(not(feature = "experimental-stored-integral"))]
use crate::math_utils::boys::CachedBoysFunction;
use index::PairIndex;
use nalgebra::Point3;
#[cfg(not(feature = "experimental-stored-integral"))]
use nalgebra::Vector3;
#[cfg(not(feature = "experimental-stored-integral"))]
use rayon::prelude::*;
#[cfg(not(feature = "experimental-stored-integral"))]
use smallvec::SmallVec;
use thiserror::Error;

const ERI_SELF_INTEGRAL_NEGATIVE_TOLERANCE: f64 = 1e-12;
#[cfg(not(feature = "experimental-stored-integral"))]
const COULOMB_CACHE_SMALLVEC_CAPACITY: usize = 128;

#[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
const CACHE_SIZE_BUCKET_LIMITS: [usize; 8] = [16, 32, 64, 128, 256, 512, 1024, usize::MAX];

#[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
static COULOMB_CACHE_SIZE_COUNT: AtomicU64 = AtomicU64::new(0);
#[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
static COULOMB_CACHE_SIZE_SUM: AtomicU64 = AtomicU64::new(0);
#[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
static COULOMB_CACHE_SIZE_MAX: AtomicUsize = AtomicUsize::new(0);
#[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
static COULOMB_CACHE_SIZE_BUCKETS: [AtomicU64; 8] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];

/// Computes the 1D overlap integral for two primitive Gaussian functions.
///
/// $$ S = \left( \frac{\pi}{p} \right)^{1/2} \exp\left( -\frac{\mu}{p} (A - B)^2 \right) $$
///
/// where $p = \alpha_a + \alpha_b$ and $\mu = \alpha_a \alpha_b$.
///
/// # Arguments
///
/// * `PAx` - x coordinate of the PA vector.
/// * `PBx` - x coordinate of the PB vector.
/// * `gamma` - $p = \alpha_a + \alpha_b$.
///
/// # Returns
///
/// The 1D overlap integral.
#[allow(
    dead_code,
    reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
)]
#[allow(
    clippy::doc_markdown,
    reason = "MathJax renders Gaussian integral notation as mathematical expressions"
)]
pub fn overlap_1d(PAx: f64, PBx: f64, gamma: f64) -> f64 {
    let T = gamma * (PAx - PBx).powi(2);
    (PI / gamma).sqrt() * (-T).exp()
}

/// Computes the 1D kinetic integral for two primitive Gaussian functions.
///
/// $$ T = \frac{\alpha_a \alpha_b}{\gamma} (3) S $$
///
/// for s orbitals.
///
/// # Arguments
///
/// * `PAx` - x coordinate of the PA vector.
/// * `PBx` - x coordinate of the PB vector.
/// * `gamma` - $\gamma = \alpha_a + \alpha_b$.
/// * `alpha_a` - Gaussian exponent of the first function.
/// * `alpha_b` - Gaussian exponent of the second function.
///
/// # Returns
///
/// The 1D kinetic integral.
#[allow(
    dead_code,
    reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
)]
#[allow(
    clippy::doc_markdown,
    reason = "MathJax renders Gaussian integral notation as mathematical expressions"
)]
pub fn kinetic_1d(PAx: f64, PBx: f64, gamma: f64, alpha_a: f64, alpha_b: f64) -> f64 {
    let S = overlap_1d(PAx, PBx, gamma);
    (alpha_a * alpha_b / gamma) * 3.0 * S
}

/// Computes the ERI integral for Gaussian s primitives.
///
/// $$ (ss|ss) = \frac{2 \pi^{5/2}}{p q \sqrt{p + q}} K_{ab} K_{cd} F_0(T) $$
///
/// # Arguments
///
/// * `alpha_p`, `alpha_q`, `alpha_r`, `alpha_s` - Primitive exponents.
/// * `A` - Position of center A.
/// * `B` - Position of center B.
/// * `C` - Position of center C.
/// * `D` - Position of center D.
///
/// # Returns
///
/// The value of the primitive ERI integral.
#[allow(
    clippy::too_many_arguments,
    dead_code,
    reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use; Scientific setup requires these distinct inputs; keeping the existing interface avoids a broader refactor"
)]
#[allow(
    clippy::doc_markdown,
    reason = "MathJax renders the primitive ERI equation as a mathematical expression"
)]
pub fn compute_eri_primitive(
    alpha_p: f64,
    alpha_q: f64,
    alpha_r: f64,
    alpha_s: f64,
    A: Point3<f64>,
    B: Point3<f64>,
    C: Point3<f64>,
    D: Point3<f64>,
) -> f64 {
    let p = alpha_p + alpha_q;
    let q = alpha_r + alpha_s;
    let alpha = (p * q) / (p + q);

    // Calculate centers P and Q
    let P = (alpha_p * A.coords + alpha_q * B.coords) / p;
    let Q = (alpha_r * C.coords + alpha_s * D.coords) / q;

    // Calculate distances
    let AB_sq = (A.coords - B.coords).norm_squared();
    let CD_sq = (C.coords - D.coords).norm_squared();
    let PQ_sq = (P - Q).norm_squared();

    // Calculate exponential factors
    let K_ab = (-alpha_p * alpha_q * AB_sq / p).exp();
    let K_cd = (-alpha_r * alpha_s * CD_sq / q).exp();
    // Calculate the Boys function
    let T = alpha * PQ_sq;
    let F0 = crate::math_utils::boys_function(0, T);

    // Calculate the prefactor
    let prefactor = (2.0 * PI.powf(2.5)) / (p * q * (p + q).sqrt());

    prefactor * K_ab * K_cd * F0
}

///
/// # Arguments
///
/// * `basis` - Reference to the `Basis` object containing all basis functions.
///
/// # Returns
///
/// A 4D tensor containing all ERI integrals.
#[derive(Debug, Error, PartialEq)]
#[non_exhaustive]
pub enum EriError {
    #[error("integral 0.4.3 stored ERI setup failed ({reason})")]
    ExperimentalSetup { reason: String },
    #[error("integral 0.4.3 stored ERI {index} is non-finite")]
    ExperimentalNonFinite { index: usize },
    /// The available memory needed to resolve a percentage budget is unknown.
    #[error(transparent)]
    MemoryDiscovery(#[from] crate::config::MemoryDiscoveryError),
    #[error(transparent)]
    Cancelled(#[from] crate::cancellation::Cancelled),
    #[error(
        "AO ERI storage size overflows the addressable range for {basis_functions} basis functions"
    )]
    StorageSizeOverflow { basis_functions: usize },
    #[error("AO ERI payload requires {required} bytes, exceeding its {limit}-byte memory budget")]
    MemoryBudgetExceeded { required: u64, limit: u64 },
    #[error("stored AO ERI backend requires an estimated {required} bytes for the {payload}-byte payload and workspace for one worker, exceeding the {limit}-byte memory budget")]
    StoredBackendMemoryBudgetExceeded {
        required: u128,
        payload: u64,
        limit: u64,
    },
    #[error("could not allocate storage for {values} AO ERI values")]
    AllocationFailed { values: usize },
    #[error("AO ERI index {index:?} is out of bounds")]
    InvalidIndex { index: (usize, usize, usize, usize) },
    #[error("supplied AO ERI has {actual} values, expected {expected} for {basis_functions} basis functions")]
    InvalidValueCount {
        basis_functions: usize,
        expected: usize,
        actual: usize,
    },
    #[error("non-finite Coulomb self-integral for AO pair {pair_index}: {value}")]
    NonFiniteSelfIntegral { pair_index: usize, value: f64 },
    #[error(
        "negative Coulomb self-integral for AO pair {pair_index}: {value:.6e} (tolerance {tolerance:.6e})"
    )]
    NegativeSelfIntegral {
        pair_index: usize,
        value: f64,
        tolerance: f64,
    },
}

pub fn electron_repulsion_ints(basis: &Basis) -> Result<CompactEri, EriError> {
    electron_repulsion_ints_with_threshold(
        basis,
        Some(
            PositiveFiniteF64::try_new(DEFAULT_ERI_SCHWARZ_THRESHOLD)
                .expect("default ERI Schwarz threshold is valid"),
        ),
    )
}

pub(crate) fn electron_repulsion_ints_with_threshold(
    basis: &Basis,
    schwarz_threshold: Option<PositiveFiniteF64>,
) -> Result<CompactEri, EriError> {
    electron_repulsion_ints_cancellable(
        basis,
        schwarz_threshold,
        crate::resources::automatic_memory_limit(),
        CancellationToken::default(),
        None,
    )
}

pub(crate) fn electron_repulsion_ints_cancellable(
    basis: &Basis,
    schwarz_threshold: Option<PositiveFiniteF64>,
    memory_limit: bytesize::ByteSize,
    token: CancellationToken<'_>,
    progress: Option<&mut dyn FnMut(EriProgress)>,
) -> Result<CompactEri, EriError> {
    token.check()?;
    let plan = StoredEriPlan::admit(basis, memory_limit.as_u64())?;
    build_stored_eri(basis, schwarz_threshold, plan, token, progress)
}

/// Allocation-free admission result for a fresh stored ERI build.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StoredEriPlan {
    len: usize,
    pub(crate) limit: u64,
    #[cfg(feature = "experimental-stored-integral")]
    workers: usize,
}

impl StoredEriPlan {
    pub(crate) fn admit(basis: &Basis, limit: u64) -> Result<Self, EriError> {
        let len = check_eri_budget(basis.nbasis(), limit)?;
        #[cfg(feature = "experimental-stored-integral")]
        let workers = {
            use crate::integral_adapter::{admitted_workers, IntegralAdapterError};
            let payload = eri_payload_bytes(len);
            // Reserve the packed payload before assigning workspace to workers.
            admitted_workers(basis, limit - payload).map_err(|error| match error {
                IntegralAdapterError::MemoryBudgetExceeded { required, .. } => {
                    EriError::StoredBackendMemoryBudgetExceeded {
                        required: required.saturating_add(u128::from(payload)),
                        payload,
                        limit,
                    }
                }
                other => EriError::ExperimentalSetup {
                    reason: other.to_string(),
                },
            })?
        };
        Ok(Self {
            len,
            limit,
            #[cfg(feature = "experimental-stored-integral")]
            workers,
        })
    }
}

pub(crate) fn build_stored_eri(
    basis: &Basis,
    schwarz_threshold: Option<PositiveFiniteF64>,
    plan: StoredEriPlan,
    token: CancellationToken<'_>,
    progress: Option<&mut dyn FnMut(EriProgress)>,
) -> Result<CompactEri, EriError> {
    token.check()?;
    let total = plan.len;
    let build = |advance: Option<&mut dyn FnMut(usize)>| {
        #[cfg(feature = "experimental-stored-integral")]
        {
            experimental::build(basis, schwarz_threshold, plan, token, advance)
        }
        #[cfg(not(feature = "experimental-stored-integral"))]
        match token.kind() {
            CancellationKind::Never(token) => {
                electron_repulsion_ints_checked(basis, schwarz_threshold, &token, advance)
            }
            CancellationKind::Cancellable(token) => {
                electron_repulsion_ints_checked(basis, schwarz_threshold, token, advance)
            }
        }
    };
    with_eri_progress(total, progress, build)
}

pub(crate) fn with_eri_progress<T, E>(
    total: usize,
    progress: Option<&mut dyn FnMut(EriProgress)>,
    build: impl FnOnce(Option<&mut dyn FnMut(usize)>) -> Result<T, E>,
) -> Result<T, E> {
    let Some(report) = progress else {
        return build(None);
    };

    report(EriProgress::Started { total });
    let result = build(Some(&mut |completed| {
        report(EriProgress::Advanced { completed, total });
    }));
    report(if result.is_ok() {
        EriProgress::Finished { total }
    } else {
        EriProgress::Interrupted
    });
    result
}

fn checked_eri_storage_len(basis_functions: usize) -> Result<usize, EriError> {
    let len = CompactEri::checked_storage_len(basis_functions)
        .ok_or(EriError::StorageSizeOverflow { basis_functions })?;
    len.checked_mul(std::mem::size_of::<f64>())
        .filter(|&bytes| isize::try_from(bytes).is_ok())
        .ok_or(EriError::StorageSizeOverflow { basis_functions })?;
    Ok(len)
}

fn eri_payload_bytes(checked_len: usize) -> u64 {
    (checked_len * size_of::<f64>()) as u64
}

pub(crate) fn check_eri_budget(basis_functions: usize, limit: u64) -> Result<usize, EriError> {
    let len = checked_eri_storage_len(basis_functions)?;
    let required = eri_payload_bytes(len);
    if required > limit {
        return Err(EriError::MemoryBudgetExceeded { required, limit });
    }
    Ok(len)
}

#[cfg(not(feature = "experimental-stored-integral"))]
fn electron_repulsion_ints_checked<T: crate::cancellation::CancellationCheck>(
    basis: &Basis,
    schwarz_threshold: Option<PositiveFiniteF64>,
    token: &T,
    progress: Option<&mut dyn FnMut(usize)>,
) -> Result<CompactEri, EriError> {
    token.check_cancelled()?;
    let n = basis.nbasis();
    #[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
    let setup = crate::bench_stage::Stage::new("native_eri_setup");
    let pairs = build_pair_expansions(basis, token)?;
    let bounds = build_pair_schwarz_bounds(&pairs, token)?;
    let threshold = schwarz_threshold.map_or(0.0, PositiveFiniteF64::into_inner);
    #[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
    drop(setup);
    #[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
    let _generation = crate::bench_stage::Stage::new("native_eri_generation");
    build_compact_eri(n, &pairs, &bounds, threshold, token, progress)
}

#[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
#[allow(
    dead_code,
    reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
)]
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct EriTimingBreakdown {
    pub basis_functions: usize,
    pub pair_count: usize,
    pub compact_integrals: usize,
    pub pair_expansions: Duration,
    pub schwarz_bounds: Duration,
    pub compact_fill: Duration,
    pub total: Duration,
    pub coulomb_cache_sizes: CacheSizeStats,
}

#[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
#[allow(
    dead_code,
    reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
)]
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct CacheSizeStats {
    pub count: u64,
    pub total_len: u64,
    pub max_len: usize,
    pub buckets: [(usize, u64); 8],
}

#[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
#[allow(
    dead_code,
    reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
)]
impl CacheSizeStats {
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        reason = "Cache statistics are approximate floating-point means, not exact integer counts"
    )]
    pub fn mean_len(&self) -> f64 {
        if self.count == 0 {
            0.0
        } else {
            self.total_len as f64 / self.count as f64
        }
    }

    #[must_use]
    pub fn count_at_most(&self, max_len: usize) -> u64 {
        self.buckets
            .iter()
            .filter(|(limit, _)| *limit <= max_len)
            .map(|(_, count)| *count)
            .sum()
    }
}

#[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
#[allow(
    dead_code,
    reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
)]
pub fn electron_repulsion_ints_timed(
    basis: &Basis,
) -> Result<(CompactEri, EriTimingBreakdown), EriError> {
    electron_repulsion_ints_timed_with_observer(basis, |_, _| {})
}

#[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
pub fn electron_repulsion_ints_timed_with_observer(
    basis: &Basis,
    mut observer: impl FnMut(&'static str, Duration),
) -> Result<(CompactEri, EriTimingBreakdown), EriError> {
    let token = crate::cancellation::NeverCancellationToken;
    reset_coulomb_cache_size_stats();
    let total_start = Instant::now();
    let n = basis.nbasis();
    check_eri_budget(n, crate::resources::automatic_memory_limit().as_u64())?;

    let pair_expansions_start = Instant::now();
    let pair_expansions = build_pair_expansions(basis, &token)?;
    let pair_expansions_elapsed = pair_expansions_start.elapsed();
    observer("pair expansions", pair_expansions_elapsed);

    let schwarz_bounds_start = Instant::now();
    let pair_bounds = build_pair_schwarz_bounds(&pair_expansions, &token)?;
    let schwarz_bounds_elapsed = schwarz_bounds_start.elapsed();
    observer("schwarz bounds", schwarz_bounds_elapsed);

    let compact_fill_start = Instant::now();
    let integrals = build_compact_eri(
        n,
        &pair_expansions,
        &pair_bounds,
        PositiveFiniteF64::try_new(DEFAULT_ERI_SCHWARZ_THRESHOLD)
            .expect("default ERI Schwarz threshold is valid")
            .into_inner(),
        &token,
        None,
    )?;
    let compact_fill_elapsed = compact_fill_start.elapsed();
    observer("compact fill", compact_fill_elapsed);
    let total_elapsed = total_start.elapsed();

    let breakdown = EriTimingBreakdown {
        basis_functions: n,
        pair_count: pair_expansions.len(),
        compact_integrals: integrals.len(),
        pair_expansions: pair_expansions_elapsed,
        schwarz_bounds: schwarz_bounds_elapsed,
        compact_fill: compact_fill_elapsed,
        total: total_elapsed,
        coulomb_cache_sizes: coulomb_cache_size_stats(),
    };

    Ok((integrals, breakdown))
}

#[cfg(not(feature = "experimental-stored-integral"))]
fn build_compact_eri<T: crate::cancellation::CancellationCheck>(
    basis_function_count: usize,
    pair_expansions: &[PairExpansion],
    pair_bounds: &[f64],
    schwarz_threshold: f64,
    token: &T,
    progress: Option<&mut dyn FnMut(usize)>,
) -> Result<CompactEri, EriError> {
    CompactEri::from_cancellable_values(basis_function_count, token, progress, |index| {
        let (pq, rs) = PairIndex(index).indices();
        let bound = pair_bounds[pq] * pair_bounds[rs];
        if bound < schwarz_threshold {
            0.0
        } else if pq == rs {
            bound
        } else {
            compute_eri_pair(&pair_expansions[pq], &pair_expansions[rs])
        }
    })
}

#[cfg(not(feature = "experimental-stored-integral"))]
struct PairPrimitive {
    exponent_sum: f64,
    center: Point3<f64>,
    coefficient: f64,
    terms: Vec<HermiteTerm>,
    max_orders: Vector3<u8>,
}

#[cfg(not(feature = "experimental-stored-integral"))]
type PairExpansion = Vec<PairPrimitive>;

#[cfg(not(feature = "experimental-stored-integral"))]
fn build_pair_expansions<T: crate::cancellation::CancellationCheck>(
    basis: &Basis,
    token: &T,
) -> Result<Vec<PairExpansion>, EriError> {
    let n = basis.nbasis();
    let n_pairs = n * (n + 1) / 2;
    let expand = |pair_index| {
        token.check_cancelled()?;
        let (i, j) = PairIndex(pair_index).indices();
        Ok(build_pair_expansion(basis, i, j))
    };
    if n_pairs <= 3 {
        return (0..n_pairs).map(expand).collect();
    }
    (0..n_pairs).into_par_iter().map(expand).collect()
}

#[cfg(not(feature = "experimental-stored-integral"))]
fn build_pair_expansion(basis: &Basis, i: usize, j: usize) -> PairExpansion {
    let shell_i = &basis.shells[basis.shell_ids[i]];
    let shell_j = &basis.shells[basis.shell_ids[j]];
    let origin_i = shell_i.origin;
    let origin_j = shell_j.origin;
    let mut expansion = Vec::new();

    for component_i in &basis.normalized_components[i] {
        for component_j in &basis.normalized_components[j] {
            for primitive_i in &component_i.primitives {
                for primitive_j in &component_j.primitives {
                    let exponent_sum = primitive_i.exponent + primitive_j.exponent;
                    let e = hermite_coefficients_3d(
                        component_i.angular_momentum,
                        component_j.angular_momentum,
                        origin_i - origin_j,
                        primitive_i.exponent,
                        primitive_j.exponent,
                    );
                    expansion.push(PairPrimitive {
                        exponent_sum,
                        center: gaussian_product_center(
                            primitive_i.exponent,
                            &origin_i,
                            primitive_j.exponent,
                            &origin_j,
                        ),
                        coefficient: primitive_i.coefficient * primitive_j.coefficient,
                        max_orders: Vector3::new(
                            u8::try_from(e[0].len() - 1)
                                .expect("validated pair Hermite order fits in u8"),
                            u8::try_from(e[1].len() - 1)
                                .expect("validated pair Hermite order fits in u8"),
                            u8::try_from(e[2].len() - 1)
                                .expect("validated pair Hermite order fits in u8"),
                        ),
                        terms: hermite_terms(&e),
                    });
                }
            }
        }
    }

    expansion
}

#[cfg(not(feature = "experimental-stored-integral"))]
fn build_pair_schwarz_bounds<T: crate::cancellation::CancellationCheck>(
    pair_expansions: &[PairExpansion],
    token: &T,
) -> Result<Vec<f64>, EriError> {
    let bound = |(pair_index, pair_expansion): (usize, &PairExpansion)| {
        token.check_cancelled()?;
        let raw = compute_eri_pair(pair_expansion, pair_expansion);
        schwarz_bound_from_self_integral(pair_index, raw)
    };
    if pair_expansions.len() <= 3 {
        return pair_expansions.iter().enumerate().map(bound).collect();
    }
    pair_expansions.par_iter().enumerate().map(bound).collect()
}

/// Counts the retained lower-triangular entries after ordering the bounds.
/// Multiplication is deliberately identical to the screening predicate.
#[cfg(any(test, feature = "bench"))]
fn screened_value_count(bounds: &mut [f64], threshold: f64) -> Option<usize> {
    bounds.sort_unstable_by(|a, b| b.total_cmp(a));
    bounds
        .iter()
        .enumerate()
        .try_fold(0usize, |total, (row, &bound)| {
            let count = bounds[..=row].partition_point(|&other| bound * other >= threshold);
            total.checked_add(count)
        })
}

#[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
pub(crate) fn estimate_screened_eri(
    basis: &Basis,
    threshold: f64,
) -> Result<(usize, usize, usize), EriError> {
    let token = crate::cancellation::NeverCancellationToken;
    let n = basis.nbasis();
    let total = checked_eri_storage_len(n)?;
    let pairs = build_pair_expansions(basis, &token)?;
    let mut bounds = build_pair_schwarz_bounds(&pairs, &token)?;
    let pair_count = bounds.len();
    let retained = screened_value_count(&mut bounds, threshold)
        .ok_or(EriError::StorageSizeOverflow { basis_functions: n })?;
    Ok((pair_count, total, retained))
}

fn schwarz_bound_from_self_integral(pair_index: usize, raw: f64) -> Result<f64, EriError> {
    if !raw.is_finite() {
        return Err(EriError::NonFiniteSelfIntegral {
            pair_index,
            value: raw,
        });
    }
    if raw < -ERI_SELF_INTEGRAL_NEGATIVE_TOLERANCE {
        return Err(EriError::NegativeSelfIntegral {
            pair_index,
            value: raw,
            tolerance: ERI_SELF_INTEGRAL_NEGATIVE_TOLERANCE,
        });
    }

    Ok(raw.max(0.0).sqrt())
}

#[cfg(not(feature = "experimental-stored-integral"))]
fn compute_eri_pair(pair_ab: &PairExpansion, pair_cd: &PairExpansion) -> f64 {
    let mut eri = 0.0;
    for primitive_ab in pair_ab {
        for primitive_cd in pair_cd {
            eri += primitive_ab.coefficient
                * primitive_cd.coefficient
                * compute_eri_pair_primitive(primitive_ab, primitive_cd);
        }
    }
    eri
}

#[cfg(not(feature = "experimental-stored-integral"))]
fn compute_eri_pair_primitive(primitive_ab: &PairPrimitive, primitive_cd: &PairPrimitive) -> f64 {
    let p = primitive_ab.exponent_sum;
    let q = primitive_cd.exponent_sum;
    let alpha = p * q / (p + q);
    let pq = primitive_ab.center - primitive_cd.center;

    let max_orders = primitive_ab.max_orders + primitive_cd.max_orders;
    let mut coulomb_cache =
        CoulombAuxiliaryCache::new(max_orders.x, max_orders.y, max_orders.z, alpha, pq);

    let mut eri = 0.0;
    for term_ab in &primitive_ab.terms {
        for term_cd in &primitive_cd.terms {
            let orders = term_ab.orders + term_cd.orders;
            let sign = if term_cd.orders.sum() % 2 == 0 {
                1.0
            } else {
                -1.0
            };
            eri +=
                term_ab.coefficient * term_cd.coefficient * sign * coulomb_cache.value(orders, 0);
        }
    }

    2.0 * PI.powf(2.5) / (p * q * (p + q).sqrt()) * eri
}

#[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
fn reset_coulomb_cache_size_stats() {
    COULOMB_CACHE_SIZE_COUNT.store(0, Ordering::Relaxed);
    COULOMB_CACHE_SIZE_SUM.store(0, Ordering::Relaxed);
    COULOMB_CACHE_SIZE_MAX.store(0, Ordering::Relaxed);
    for bucket in &COULOMB_CACHE_SIZE_BUCKETS {
        bucket.store(0, Ordering::Relaxed);
    }
}

#[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
fn record_coulomb_cache_size(len: usize) {
    COULOMB_CACHE_SIZE_COUNT.fetch_add(1, Ordering::Relaxed);
    COULOMB_CACHE_SIZE_SUM.fetch_add(len as u64, Ordering::Relaxed);
    COULOMB_CACHE_SIZE_MAX.fetch_max(len, Ordering::Relaxed);

    let bucket_index = CACHE_SIZE_BUCKET_LIMITS
        .iter()
        .position(|limit| len <= *limit)
        .expect("last cache size bucket must be unbounded");
    COULOMB_CACHE_SIZE_BUCKETS[bucket_index].fetch_add(1, Ordering::Relaxed);
}

#[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
fn coulomb_cache_size_stats() -> CacheSizeStats {
    let mut buckets = [(0, 0); 8];
    for (index, limit) in CACHE_SIZE_BUCKET_LIMITS.iter().copied().enumerate() {
        buckets[index] = (
            limit,
            COULOMB_CACHE_SIZE_BUCKETS[index].load(Ordering::Relaxed),
        );
    }

    CacheSizeStats {
        count: COULOMB_CACHE_SIZE_COUNT.load(Ordering::Relaxed),
        total_len: COULOMB_CACHE_SIZE_SUM.load(Ordering::Relaxed),
        max_len: COULOMB_CACHE_SIZE_MAX.load(Ordering::Relaxed),
        buckets,
    }
}

#[cfg(not(feature = "experimental-stored-integral"))]
fn hermite_coefficients_3d(
    i_max: Vector3<u8>,
    j_max: Vector3<u8>,
    q: Vector3<f64>,
    a: f64,
    b: f64,
) -> [Vec<f64>; 3] {
    [
        hermite_coefficients(i_max.x, j_max.x, q.x, a, b),
        hermite_coefficients(i_max.y, j_max.y, q.y, a, b),
        hermite_coefficients(i_max.z, j_max.z, q.z, a, b),
    ]
}

#[cfg(not(feature = "experimental-stored-integral"))]
fn hermite_coefficients(i_max: u8, j_max: u8, qx: f64, a: f64, b: f64) -> Vec<f64> {
    let t_max = i_max + j_max;
    let mut cache = HermiteCoefficientCache::new(i_max, j_max, t_max, qx, a, b);
    (0..=t_max).map(|t| cache.value(i_max, j_max, t)).collect()
}

#[cfg(not(feature = "experimental-stored-integral"))]
struct HermiteCoefficientCache {
    j_len: usize,
    t_len: usize,
    qx: f64,
    a: f64,
    b: f64,
    values: Vec<f64>,
}

#[cfg(not(feature = "experimental-stored-integral"))]
impl HermiteCoefficientCache {
    fn new(i_max: u8, j_max: u8, t_max: u8, qx: f64, a: f64, b: f64) -> Self {
        let len = (i_max as usize + 1) * (j_max as usize + 1) * (t_max as usize + 2);
        Self {
            j_len: j_max as usize + 1,
            t_len: t_max as usize + 2,
            qx,
            a,
            b,
            values: vec![f64::NAN; len],
        }
    }

    fn value(&mut self, i: u8, j: u8, t: u8) -> f64 {
        if t > i + j {
            return 0.0;
        }
        let index = self.index(i, j, t);
        let cached = self.values[index];
        if !cached.is_nan() {
            return cached;
        }

        let value = if i == 0 && j == 0 && t == 0 {
            let p = self.a + self.b;
            let reduced_exp = self.a * self.b / p;
            (-reduced_exp * self.qx.powi(2)).exp()
        } else if i == 0 && j == 0 {
            0.0
        } else {
            let p = self.a + self.b;
            let reduced_exp = self.a * self.b / p;
            if i > 0 {
                let lower_i = i - 1;
                let left = if t > 0 {
                    self.value(lower_i, j, t - 1) / (2.0 * p)
                } else {
                    0.0
                };
                let middle = -(reduced_exp * self.qx / self.a) * self.value(lower_i, j, t);
                let right = (f64::from(t) + 1.0) * self.value(lower_i, j, t + 1);
                left + middle + right
            } else {
                let lower_j = j - 1;
                let left = if t > 0 {
                    self.value(i, lower_j, t - 1) / (2.0 * p)
                } else {
                    0.0
                };
                let middle = (reduced_exp * self.qx / self.b) * self.value(i, lower_j, t);
                let right = (f64::from(t) + 1.0) * self.value(i, lower_j, t + 1);
                left + middle + right
            }
        };
        self.values[index] = value;
        value
    }

    fn index(&self, i: u8, j: u8, t: u8) -> usize {
        ((i as usize * self.j_len) + j as usize) * self.t_len + t as usize
    }
}

#[cfg(not(feature = "experimental-stored-integral"))]
struct CoulombAuxiliaryCache {
    u_len: usize,
    v_len: usize,
    n_len: usize,
    p: f64,
    pc: Vector3<f64>,
    boys: CachedBoysFunction,
    values: SmallVec<[f64; COULOMB_CACHE_SMALLVEC_CAPACITY]>,
}

#[cfg(not(feature = "experimental-stored-integral"))]
impl CoulombAuxiliaryCache {
    fn new(t_max: u8, u_max: u8, v_max: u8, p: f64, pc: Vector3<f64>) -> Self {
        let n_max = t_max + u_max + v_max;
        let len = (t_max as usize + 1)
            * (u_max as usize + 1)
            * (v_max as usize + 1)
            * (n_max as usize + 1);
        #[cfg(all(feature = "bench", not(feature = "experimental-stored-integral")))]
        record_coulomb_cache_size(len);
        let mut values = SmallVec::new();
        values.resize(len, f64::NAN);

        Self {
            u_len: u_max as usize + 1,
            v_len: v_max as usize + 1,
            n_len: n_max as usize + 1,
            p,
            boys: CachedBoysFunction::new(n_max, p * pc.norm_squared()),
            pc,
            values,
        }
    }

    fn value(&mut self, orders: Vector3<u8>, n: u8) -> f64 {
        self.value_at(orders.x, orders.y, orders.z, n)
    }

    #[allow(
        clippy::many_single_char_names,
        reason = "Indices and exponents follow the standard notation for this integral or contraction"
    )]
    fn value_at(&mut self, t: u8, u: u8, v: u8, n: u8) -> f64 {
        let index = self.index(t, u, v, n);
        let cached = self.values[index];
        if !cached.is_nan() {
            return cached;
        }

        let value = if t == 0 && u == 0 && v == 0 {
            let p = self.p;
            let boys = self.boys[n];
            (-2.0 * p).powi(i32::from(n)) * boys
        } else if t > 0 {
            let pc_x = self.pc.x;
            let lower = if t >= 2 {
                (f64::from(t) - 1.0) * self.value_at(t - 2, u, v, n + 1)
            } else {
                0.0
            };
            lower + pc_x * self.value_at(t - 1, u, v, n + 1)
        } else if u > 0 {
            let pc_y = self.pc.y;
            let lower = if u >= 2 {
                (f64::from(u) - 1.0) * self.value_at(t, u - 2, v, n + 1)
            } else {
                0.0
            };
            lower + pc_y * self.value_at(t, u - 1, v, n + 1)
        } else {
            let pc_z = self.pc.z;
            let lower = if v >= 2 {
                (f64::from(v) - 1.0) * self.value_at(t, u, v - 2, n + 1)
            } else {
                0.0
            };
            lower + pc_z * self.value_at(t, u, v - 1, n + 1)
        };
        self.values[index] = value;
        value
    }

    fn index(&self, t: u8, u: u8, v: u8, n: u8) -> usize {
        (((t as usize * self.u_len) + u as usize) * self.v_len + v as usize) * self.n_len
            + n as usize
    }
}

#[cfg(test)]
mod tests {
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn screened_count_matches_quadratic_predicate() {
        for threshold in [0.0, 0.25, 0.5, 1.0, 2.0] {
            for input in [vec![], vec![0.0], vec![1.0, 0.5, 0.0, 1.0, 0.25]] {
                let expected = input
                    .iter()
                    .enumerate()
                    .map(|(i, a)| input[..=i].iter().filter(|b| *a * **b >= threshold).count())
                    .sum::<usize>();
                let mut bounds = input;
                assert_eq!(
                    super::screened_value_count(&mut bounds, threshold),
                    Some(expected)
                );
            }
        }
    }
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn checked_storage_length_rejects_overflow() {
        assert_eq!(super::checked_eri_storage_len(4).unwrap(), 55);
        assert!(matches!(
            super::checked_eri_storage_len(usize::MAX),
            Err(super::EriError::StorageSizeOverflow { .. })
        ));
        if usize::BITS >= 64 {
            assert_eq!(
                super::checked_eri_storage_len(556).unwrap() as u64,
                11_988_719_281
            );
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn dense_payload_budget_is_checked_before_allocation() {
        assert!(super::check_eri_budget(2, 48).is_ok());
        assert!(matches!(
            super::check_eri_budget(2, 47),
            Err(super::EriError::MemoryBudgetExceeded {
                required: 48,
                limit: 47
            })
        ));
        if usize::BITS >= 64 {
            assert!(matches!(
                super::check_eri_budget(556, 16 * 1024 * 1024 * 1024),
                Err(super::EriError::MemoryBudgetExceeded {
                    required: 95_909_754_248,
                    ..
                })
            ));
        }
    }
    use super::*;
    use crate::basis::gaussian::contraction::Contraction;
    use crate::molecules::Atom;
    use crate::molecules::Geometry;
    use crate::test_utils;
    use approx::assert_abs_diff_eq;
    use nalgebra::point;

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_schwarz_bound_rejects_materially_negative_self_integral() {
        let raw = -1e-4;

        assert_eq!(
            schwarz_bound_from_self_integral(7, raw),
            Err(EriError::NegativeSelfIntegral {
                pair_index: 7,
                value: raw,
                tolerance: ERI_SELF_INTEGRAL_NEGATIVE_TOLERANCE,
            })
        );
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_schwarz_bound_clamps_negative_roundoff_to_zero() {
        let raw = -ERI_SELF_INTEGRAL_NEGATIVE_TOLERANCE / 2.0;

        assert_eq!(schwarz_bound_from_self_integral(0, raw), Ok(0.0));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_schwarz_bound_uses_non_negative_self_integral() {
        assert_eq!(schwarz_bound_from_self_integral(0, 0.25), Ok(0.5));
    }

    /// Structure for a simple contraction (s-orbital, STO-3G).
    #[allow(
        dead_code,
        reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
    )]
    fn create_sto3g_contraction() -> Contraction {
        let coefficients = vec![0.154_328_97, 0.535_328_14, 0.444_634_54];
        // Arguments: l = 0 (s-orbital), pure = false (Cartesian)
        Contraction::new(0, false, coefficients)
    }

    /// Helper function to create an H2 geometry.
    fn create_h2_geometry() -> Geometry {
        let h = Element::H; // Hydrogen
        let atom1 = Atom::new(h, point![0.0, 0.0, -1.40]);
        let atom2 = Atom::new(h, point![0.0, 0.0, 1.40]);
        Geometry::new("Hydrogen molecule (H2)".to_string(), vec![atom1, atom2])
    }

    fn create_distant_h2_geometry() -> Geometry {
        let h = Element::H;
        let atom1 = Atom::new(h, point![0.0, 0.0, -100.0]);
        let atom2 = Atom::new(h, point![0.0, 0.0, 100.0]);
        Geometry::new(
            "Distant hydrogen molecule (H2)".to_string(),
            vec![atom1, atom2],
        )
    }

    /// Test ERI calculation for two s functions at the same center.
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_compute_eri_s_same_center() {
        let alpha_p = 0.5;
        let alpha_q = 0.5;
        let alpha_r = 0.5;
        let alpha_s = 0.5;

        let A = Point3::new(0.0, 0.0, 0.0);
        let B = Point3::new(0.0, 0.0, 0.0);
        let C = Point3::new(0.0, 0.0, 0.0);
        let D = Point3::new(0.0, 0.0, 0.0);

        let eri = compute_eri_primitive(alpha_p, alpha_q, alpha_r, alpha_s, A, B, C, D);

        // Calculate the expected value
        let expected_eri = (2.0 * PI.powf(2.5))
            / (alpha_p + alpha_q)
            / (alpha_r + alpha_s)
            / (alpha_p + alpha_q + alpha_r + alpha_s).sqrt();

        assert_abs_diff_eq!(eri, expected_eri, epsilon = 1e-6);
    }

    /// Test ERI calculation for s functions with different centers.
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_compute_eri_s_different_centers() {
        // Exponents
        let alpha_p = 0.5;
        let alpha_q = 0.5;
        let alpha_r = 0.5;
        let alpha_s = 0.5;

        // Center positions (in bohrs)
        let A = Point3::new(0.0, 0.0, 0.0);
        let B = Point3::new(0.0, 0.0, 1.0);
        let C = Point3::new(0.0, 0.0, 0.0);
        let D = Point3::new(0.0, 0.0, -1.0);

        let eri = compute_eri_primitive(alpha_p, alpha_q, alpha_r, alpha_s, A, B, C, D);

        let expected_eri = 12.838_834_347_631_737;

        // Check
        assert_abs_diff_eq!(eri, expected_eri, epsilon = 1e-6);
    }

    /// Test ERI calculation for the H2 hydrogen molecule.
    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures (#334)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_eri_hydrogen_molecule() {
        let basis_file = test_utils::load_minimal_basis_file();
        let geom = create_h2_geometry();
        let basis = Basis::try_load(&basis_file, &geom).unwrap();

        // Calculate ERI integrals for the whole molecule
        let eri_tensor = electron_repulsion_ints(&basis).unwrap();

        // Select the (0,1,0,1) integral for H2
        let eri = eri_tensor[(0, 1, 0, 1)];

        let expected_eri = 0.039_595_701_902_556_416;

        // Check
        assert_abs_diff_eq!(eri, expected_eri, epsilon = 1e-6);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures (#334)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_eri_hydrogen_molecule_self_integral() {
        let basis_file = test_utils::load_minimal_basis_file();
        let geom = create_h2_geometry();
        let basis = Basis::try_load(&basis_file, &geom).unwrap();

        // Calculate ERI integrals for the whole molecule
        let eri_tensor = electron_repulsion_ints(&basis).unwrap();

        // Select the (0,0,0,0) integral for H2
        let eri = eri_tensor[(0, 0, 0, 0)];

        // Approximate expected value for the self-integral (based on theory or other software)
        // This value should be obtained with reference software such as PySCF for better precision.
        let expected_eri_self = 0.774_605_943_919_897_8;

        // Check
        assert_abs_diff_eq!(eri, expected_eri_self, epsilon = 1e-6);
    }

    #[cfg(not(feature = "experimental-stored-integral"))]
    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures (#334)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_parallel_eri_tensor_matches_sequential_pair_calculation() {
        let basis_file = test_utils::load_minimal_basis_file();
        let geom = create_h2_geometry();
        let basis = Basis::try_load(&basis_file, &geom).unwrap();
        let token = crate::cancellation::CancellationTokenSource::new();
        let pair_expansions = build_pair_expansions(&basis, &token).unwrap();
        let pair_bounds = build_pair_schwarz_bounds(&pair_expansions, &token).unwrap();
        let eri_tensor = electron_repulsion_ints(&basis).unwrap();

        for mu in 0..basis.nbasis() {
            for nu in 0..basis.nbasis() {
                for lambda in 0..basis.nbasis() {
                    for sigma in 0..basis.nbasis() {
                        let pair_pq = PairIndex::new(mu, nu).0;
                        let pair_rs = PairIndex::new(lambda, sigma).0;
                        let schwarz_bound = pair_bounds[pair_pq] * pair_bounds[pair_rs];
                        let expected = if schwarz_bound < DEFAULT_ERI_SCHWARZ_THRESHOLD {
                            0.0
                        } else if pair_pq == pair_rs {
                            schwarz_bound
                        } else {
                            compute_eri_pair(&pair_expansions[pair_pq], &pair_expansions[pair_rs])
                        };

                        assert_abs_diff_eq!(
                            eri_tensor[(mu, nu, lambda, sigma)],
                            expected,
                            epsilon = 1e-12
                        );
                    }
                }
            }
        }
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures (#334)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    #[allow(
        clippy::float_cmp,
        reason = "The test distinguishes exact screened zeros or verifies that screening changes the computed result"
    )]
    fn test_eri_schwarz_screening_skips_negligible_pair_products() {
        let basis_file = test_utils::load_minimal_basis_file();
        let geom = create_distant_h2_geometry();
        let basis = Basis::try_load(&basis_file, &geom).unwrap();

        let eri_tensor = electron_repulsion_ints(&basis).unwrap();

        assert_eq!(eri_tensor[(0, 1, 0, 1)], 0.0);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures (#334)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    #[allow(
        clippy::float_cmp,
        reason = "The test distinguishes exact screened zeros or verifies that screening changes the computed result"
    )]
    fn test_custom_eri_schwarz_threshold_controls_screening() {
        let basis_file = test_utils::load_minimal_basis_file();
        let geom = create_h2_geometry();
        let basis = Basis::try_load(&basis_file, &geom).unwrap();

        let default_eri = electron_repulsion_ints(&basis).unwrap();
        let mut progress = Vec::new();
        let threshold = Some(PositiveFiniteF64::try_new(1.0).unwrap());
        let screened_eri = electron_repulsion_ints_cancellable(
            &basis,
            threshold,
            crate::resources::automatic_memory_limit(),
            CancellationToken::never(),
            Some(&mut |event| progress.push(event)),
        )
        .unwrap();
        let unobserved = electron_repulsion_ints_with_threshold(&basis, threshold).unwrap();
        assert_eq!(screened_eri.ordered_values(), unobserved.ordered_values());
        assert_eq!(progress.first(), Some(&EriProgress::Started { total: 6 }));
        assert_eq!(progress.last(), Some(&EriProgress::Finished { total: 6 }));

        assert!(default_eri[(0, 0, 0, 0)] > 0.0);
        assert_eq!(screened_eri[(0, 0, 0, 0)], 0.0);
    }

    /// Test the symmetry of ERI matrices.
    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures (#334)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_eri_symmetry() {
        let geom = create_h2_geometry();
        let basis_file = test_utils::load_minimal_basis_file();
        let basis = Basis::try_load(&basis_file, &geom).unwrap();

        let eri_tensor = electron_repulsion_ints(&basis).unwrap();

        for p in 0..basis.nbasis() {
            for q in 0..basis.nbasis() {
                for r in 0..basis.nbasis() {
                    for s in 0..basis.nbasis() {
                        assert_abs_diff_eq!(
                            eri_tensor[(p, q, r, s)],
                            eri_tensor[(q, p, r, s)],
                            epsilon = 1e-6
                        );
                        assert_abs_diff_eq!(
                            eri_tensor[(p, q, r, s)],
                            eri_tensor[(p, q, s, r)],
                            epsilon = 1e-6
                        );
                        assert_abs_diff_eq!(
                            eri_tensor[(p, q, r, s)],
                            eri_tensor[(r, s, p, q)],
                            epsilon = 1e-6
                        );
                        assert_abs_diff_eq!(
                            eri_tensor[(p, q, r, s)],
                            eri_tensor[(q, p, s, r)],
                            epsilon = 1e-6
                        );
                    }
                }
            }
        }
    }
}
