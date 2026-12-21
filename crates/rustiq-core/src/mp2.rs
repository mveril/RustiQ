#![allow(
    clippy::doc_markdown,
    reason = "MathJax renders the module MP2 equations as mathematical expressions"
)]
//! Second-order Møller--Plesset correlation energy.
//!
//! For canonical RHF orbitals, this module evaluates
//!
//! $$
//! E_{\mathrm{MP2}} =
//! \sum_{ij}^{\mathrm{occ}} \sum_{ab}^{\mathrm{virt}}
//! \frac{(ia\mid jb)\left[2(ia\mid jb) - (ib\mid ja)\right]}
//! {\varepsilon_i + \varepsilon_j - \varepsilon_a - \varepsilon_b}.
//! $$
//!
//! Here, $(ia\mid jb)$ denotes an AO-to-MO transformed ERI. Frozen orbitals
//! are excluded from the occupied sums. UHF MP2 is evaluated as separate
//! same-spin and opposite-spin terms. Non-finite or near-zero denominators are
//! rejected to prevent numerically singular perturbative contributions.

mod blocked;
pub(crate) use blocked::Source;
#[cfg(feature = "direct-scf")]
pub(crate) mod direct;
#[cfg(any(test, feature = "bench"))]
use crate::eri::index::{EriIndex, PairIndex};
pub use blocked::{Mp2MemoryPlan, Mp2Sector};
use nalgebra::{DMatrix, DVector};
#[cfg(any(test, feature = "bench"))]
use rayon::prelude::*;
use thiserror::Error;

use crate::{
    cancellation::CancellationToken,
    eri::CompactEri,
    hf::{
        numerical_error::{ensure_finite_value, ensure_finite_values, NumericalError},
        scf::ScfCalculation,
        uhf::UhfCalculation,
    },
};

#[derive(Debug, Clone, Copy)]
pub struct Mp2Input<'a> {
    pub mo_coefficients: &'a DMatrix<f64>,
    pub orbital_energies: &'a DVector<f64>,
    pub occupied_orbitals: usize,
    pub frozen_orbitals: usize,
    pub two_electron_integrals: &'a CompactEri,
}

/// MP2 correlation correction and corrected electronic energy, in Hartree.
///
/// This result remains constructible because [`crate::calculation::Mp2Calculation`] is a public
/// implementation point for supported external calculations.
///
/// ```
/// use rustiq_core::{
///     calculation::{
///         CalculationError, CalculationEvent, CalculationExecutionError, ExecutionContext,
///         Mp2Calculation, Mp2Result,
///     },
///     config::Mp2Config,
/// };
///
/// struct ExternalMp2;
/// impl Mp2Calculation for ExternalMp2 {
///     fn mp2_with_context(
///         &self,
///         _: Mp2Config,
///         mut context: ExecutionContext<'_, impl FnMut(CalculationEvent<'_>)>,
///     ) -> Result<Mp2Result, CalculationExecutionError> {
///         let (token, _) = context.split();
///         token.check().map_err(CalculationError::from)?;
///         Ok(Mp2Result {
///             correlation_energy: -0.01,
///             electronic_energy: -1.0,
///         })
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mp2Result {
    /// Second-order correction to the HF electronic energy.
    pub correlation_energy: f64,
    /// HF electronic energy plus the MP2 correlation correction.
    /// Add nuclear repulsion for the total molecular energy.
    pub electronic_energy: f64,
}

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum Mp2Error {
    /// The available memory needed to resolve a percentage budget is unknown.
    #[error(transparent)]
    MemoryDiscovery(#[from] crate::config::MemoryDiscoveryError),
    #[error("MP2 requires stored AO electron repulsion integrals")]
    MissingAoEri,
    #[error("MP2 after density-fitted HF requires the direct-scf feature for conventional direct integrals")]
    DirectRequiredAfterDensityFitting,
    #[error("Direct MP2 integral setup failed: {0}")]
    DirectSetup(String),
    #[error(transparent)]
    Cancelled(#[from] crate::cancellation::Cancelled),
    #[error("MP2 energy denominator {denominator} Hartree is too close to zero (minimum magnitude: {threshold} Hartree)")]
    NearZeroDenominator { denominator: f64, threshold: f64 },
    #[error(
        "MP2 input dimensions do not match: MO coefficients are {coeff_rows}x{coeff_cols}, orbital energies have length {energy_len}"
    )]
    DimensionMismatch {
        coeff_rows: usize,
        coeff_cols: usize,
        energy_len: usize,
    },
    #[error(
        "UHF MP2 coefficient dimensions do not match: alpha is {alpha_rows}x{alpha_cols}, beta is {beta_rows}x{beta_cols}"
    )]
    SpinDimensionMismatch {
        alpha_rows: usize,
        alpha_cols: usize,
        beta_rows: usize,
        beta_cols: usize,
    },
    #[error(
        "closed-shell MP2 requires at least one occupied and one virtual orbital, but got {occupied} occupied orbitals out of {total}"
    )]
    InvalidOrbitalPartition { occupied: usize, total: usize },
    #[error("frozen orbitals ({frozen}) must be less than occupied orbitals ({occupied})")]
    InvalidFrozenOrbitalCount { frozen: usize, occupied: usize },
    #[error("MP2 workspace size exceeds the addressable range")]
    SizeOverflow,
    #[error("MP2 memory budget must be positive")]
    InvalidMemoryLimit,
    #[error("MP2 workspace requires at least {}, but the budget is {}",
        bytesize::ByteSize::b(*required).display().iec(),
        bytesize::ByteSize::b(*budget).display().iec())]
    InsufficientMemory { required: u64, budget: u64 },
    #[error(transparent)]
    Numerical(#[from] NumericalError),
}

impl Mp2Error {
    pub(crate) fn input_label(&self) -> &'static str {
        match self {
            Self::InvalidFrozenOrbitalCount { .. } => "frozen orbital count",
            _ => "MP2 memory limit",
        }
    }
}

// Absolute floor in Hartree: reject numerically singular perturbation terms.
// This is a numerical guard, not a criterion for MP2's physical validity.
const MIN_MP2_DENOMINATOR: f64 = 1e-12;

fn validate_denominator(denominator: f64) -> Result<(), Mp2Error> {
    ensure_finite_value(denominator, "MP2 energy denominator")?;
    if denominator.abs() <= MIN_MP2_DENOMINATOR {
        return Err(Mp2Error::NearZeroDenominator {
            denominator,
            threshold: MIN_MP2_DENOMINATOR,
        });
    }
    Ok(())
}

pub fn rhf_closed_shell(
    scf: &ScfCalculation<'_>,
    frozen_orbitals: usize,
) -> Result<Mp2Result, Mp2Error> {
    rhf_closed_shell_with_memory(
        scf,
        frozen_orbitals,
        crate::resources::automatic_memory_limit().as_u64(),
    )
}

pub(crate) fn rhf_closed_shell_with_memory(
    scf: &ScfCalculation<'_>,
    frozen_orbitals: usize,
    budget: u64,
) -> Result<Mp2Result, Mp2Error> {
    let input = Mp2Input {
        mo_coefficients: &scf.mo_coefficients,
        orbital_energies: &scf.orbital_energies,
        occupied_orbitals: scf.occupied_orbitals,
        frozen_orbitals,
        two_electron_integrals: scf.ao_eri().ok_or(Mp2Error::MissingAoEri)?,
    };
    let correlation_energy = correlation_energy_with_memory(&input, budget, &mut |_| {})?;
    Ok(Mp2Result {
        correlation_energy,
        electronic_energy: scf.energy + correlation_energy,
    })
}

pub fn uhf_unrestricted(
    scf: &UhfCalculation<'_>,
    frozen_orbitals: usize,
) -> Result<Mp2Result, Mp2Error> {
    uhf_unrestricted_with_memory(
        scf,
        frozen_orbitals,
        crate::resources::automatic_memory_limit().as_u64(),
    )
}

pub(crate) fn uhf_unrestricted_with_memory(
    scf: &UhfCalculation<'_>,
    frozen_orbitals: usize,
    budget: u64,
) -> Result<Mp2Result, Mp2Error> {
    let alpha = Mp2SpinInput {
        mo_coefficients: &scf.mo_coefficients.alpha,
        orbital_energies: &scf.orbital_energies.alpha,
        occupied_orbitals: scf.occupied_orbitals.alpha,
        frozen_orbitals,
    };
    let beta = Mp2SpinInput {
        mo_coefficients: &scf.mo_coefficients.beta,
        orbital_energies: &scf.orbital_energies.beta,
        occupied_orbitals: scf.occupied_orbitals.beta,
        frozen_orbitals,
    };

    let correlation_energy = uhf_correlation_energy_with_memory(
        alpha,
        beta,
        scf.ao_eri().ok_or(Mp2Error::MissingAoEri)?,
        budget,
        &mut |_| {},
    )?;

    Ok(Mp2Result {
        correlation_energy,
        electronic_energy: scf.energy + correlation_energy,
    })
}

pub(crate) fn correlation_energy(input: &Mp2Input<'_>) -> Result<f64, Mp2Error> {
    correlation_energy_with_memory(
        input,
        crate::resources::automatic_memory_limit().as_u64(),
        &mut |_| {},
    )
}

pub(crate) fn correlation_energy_with_memory(
    input: &Mp2Input<'_>,
    budget: u64,
    report: &mut impl FnMut(Mp2MemoryPlan),
) -> Result<f64, Mp2Error> {
    correlation_energy_with_memory_cancellable(input, budget, report, CancellationToken::default())
}

pub(crate) fn correlation_energy_with_memory_cancellable(
    input: &Mp2Input<'_>,
    budget: u64,
    report: &mut impl FnMut(Mp2MemoryPlan),
    token: CancellationToken<'_>,
) -> Result<f64, Mp2Error> {
    rhf_energy(
        Mp2SpinInput {
            mo_coefficients: input.mo_coefficients,
            orbital_energies: input.orbital_energies,
            occupied_orbitals: input.occupied_orbitals,
            frozen_orbitals: input.frozen_orbitals,
        },
        Source::Stored(input.two_electron_integrals),
        budget,
        report,
        token,
    )
}

pub(crate) fn rhf_energy(
    input: Mp2SpinInput<'_>,
    source: Source<'_>,
    budget: u64,
    report: &mut impl FnMut(Mp2MemoryPlan),
    token: CancellationToken<'_>,
) -> Result<f64, Mp2Error> {
    token.check()?;
    let mo_coefficients = input.mo_coefficients;
    let orbital_energies = input.orbital_energies;

    if mo_coefficients.ncols() > mo_coefficients.nrows()
        || orbital_energies.len() != mo_coefficients.ncols()
    {
        return Err(Mp2Error::DimensionMismatch {
            coeff_rows: mo_coefficients.nrows(),
            coeff_cols: mo_coefficients.ncols(),
            energy_len: orbital_energies.len(),
        });
    }

    let total_orbitals = mo_coefficients.ncols();
    let occupied_orbitals = input.occupied_orbitals;
    let frozen_orbitals = input.frozen_orbitals;
    if occupied_orbitals == 0 || occupied_orbitals >= total_orbitals {
        return Err(Mp2Error::InvalidOrbitalPartition {
            occupied: occupied_orbitals,
            total: total_orbitals,
        });
    }
    if frozen_orbitals >= occupied_orbitals {
        return Err(Mp2Error::InvalidFrozenOrbitalCount {
            frozen: frozen_orbitals,
            occupied: occupied_orbitals,
        });
    }

    ensure_finite_values(orbital_energies, "orbital energies")?;

    let spin = Mp2SpinInput {
        mo_coefficients,
        orbital_energies,
        occupied_orbitals,
        frozen_orbitals,
    };
    blocked::energy_cancellable(spin, spin, source, budget, Mp2Sector::Rhf, report, token)
}

#[cfg(any(test, feature = "bench"))]
fn build_ovov_integrals(input: &Mp2Input<'_>) -> DMatrix<f64> {
    let mo_coefficients = input.mo_coefficients;
    let basis_functions = mo_coefficients.nrows();
    let total_orbitals = mo_coefficients.ncols();
    let occupied_orbitals = input.occupied_orbitals;
    let frozen_orbitals = input.frozen_orbitals;
    let active_occupied_orbitals = occupied_orbitals - frozen_orbitals;
    let virtual_orbitals = total_orbitals - occupied_orbitals;
    let pair_count = active_occupied_orbitals * virtual_orbitals;

    let ao_pair_matrix = build_ao_pair_matrix(input.two_electron_integrals, basis_functions);
    let orbital_pair_transform =
        build_orbital_pair_transform(mo_coefficients, frozen_orbitals, occupied_orbitals);

    if pair_count == 0 {
        return DMatrix::zeros(0, 0);
    }

    orbital_pair_transform.transpose() * ao_pair_matrix * orbital_pair_transform
}

pub(crate) fn uhf_correlation_energy(
    alpha: Mp2SpinInput<'_>,
    beta: Mp2SpinInput<'_>,
    two_electron_integrals: &CompactEri,
) -> Result<f64, Mp2Error> {
    uhf_correlation_energy_with_memory(
        alpha,
        beta,
        two_electron_integrals,
        crate::resources::automatic_memory_limit().as_u64(),
        &mut |_| {},
    )
}

pub(crate) fn uhf_correlation_energy_with_memory(
    alpha: Mp2SpinInput<'_>,
    beta: Mp2SpinInput<'_>,
    two_electron_integrals: &CompactEri,
    budget: u64,
    report: &mut impl FnMut(Mp2MemoryPlan),
) -> Result<f64, Mp2Error> {
    uhf_correlation_energy_with_memory_cancellable(
        alpha,
        beta,
        Source::Stored(two_electron_integrals),
        budget,
        report,
        CancellationToken::default(),
    )
}

pub(crate) fn uhf_correlation_energy_with_memory_cancellable(
    alpha: Mp2SpinInput<'_>,
    beta: Mp2SpinInput<'_>,
    two_electron_integrals: Source<'_>,
    budget: u64,
    report: &mut impl FnMut(Mp2MemoryPlan),
    token: CancellationToken<'_>,
) -> Result<f64, Mp2Error> {
    token.check()?;
    validate_spin_input(&alpha)?;
    validate_spin_input(&beta)?;
    if alpha.frozen_orbitals > alpha.occupied_orbitals
        || beta.frozen_orbitals > beta.occupied_orbitals
    {
        return Err(Mp2Error::InvalidFrozenOrbitalCount {
            frozen: alpha.frozen_orbitals.max(beta.frozen_orbitals),
            occupied: alpha.occupied_orbitals.min(beta.occupied_orbitals),
        });
    }

    let alpha_total_orbitals = alpha.mo_coefficients.ncols();
    let beta_total_orbitals = beta.mo_coefficients.ncols();
    if alpha.mo_coefficients.shape() != beta.mo_coefficients.shape() {
        return Err(Mp2Error::SpinDimensionMismatch {
            alpha_rows: alpha.mo_coefficients.nrows(),
            alpha_cols: alpha_total_orbitals,
            beta_rows: beta.mo_coefficients.nrows(),
            beta_cols: beta_total_orbitals,
        });
    }

    ensure_finite_values(alpha.orbital_energies, "alpha orbital energies")?;
    ensure_finite_values(beta.orbital_energies, "beta orbital energies")?;

    let dense_bytes = blocked::uhf_dense_bytes(alpha, beta)?;
    let mut dense_report = |mut plan: Mp2MemoryPlan| {
        plan.dense_workspace_bytes = dense_bytes;
        report(plan);
    };

    let aa = blocked::energy_cancellable(
        alpha,
        alpha,
        two_electron_integrals,
        budget,
        Mp2Sector::UhfAlphaAlpha,
        &mut dense_report,
        token,
    )?;
    let bb = blocked::energy_cancellable(
        beta,
        beta,
        two_electron_integrals,
        budget,
        Mp2Sector::UhfBetaBeta,
        &mut dense_report,
        token,
    )?;
    let ab = blocked::energy_cancellable(
        alpha,
        beta,
        two_electron_integrals,
        budget,
        Mp2Sector::UhfAlphaBeta,
        &mut dense_report,
        token,
    )?;
    let result = aa + bb + ab;
    ensure_finite_value(result, "MP2 correlation energy")?;
    Ok(result)
}

#[cfg(any(test, feature = "bench"))]
fn build_ao_pair_matrix(
    two_electron_integrals: &CompactEri,
    basis_functions: usize,
) -> DMatrix<f64> {
    let pair_count = basis_function_pair_count(basis_functions);
    let mut matrix = DMatrix::zeros(pair_count, pair_count);

    // DMatrix stores columns contiguously; each worker owns a disjoint column.
    // Read both symmetric entries directly from CompactEri to avoid staging rows.
    matrix
        .as_mut_slice()
        .par_chunks_mut(pair_count.max(1))
        .enumerate()
        .for_each(|(right_pair_index, column)| {
            let right_pair = PairIndex(right_pair_index);
            for (left_pair_index, value) in column.iter_mut().enumerate() {
                *value = two_electron_integrals
                    [EriIndex::from_pairs(PairIndex(left_pair_index), right_pair)];
            }
        });

    matrix
}

#[cfg(any(test, feature = "bench"))]
fn build_orbital_pair_transform(
    mo_coefficients: &DMatrix<f64>,
    occupied_start: usize,
    occupied_end: usize,
) -> DMatrix<f64> {
    let basis_functions = mo_coefficients.nrows();
    let virtual_start = occupied_end;
    let active_occupied_orbitals = occupied_end - occupied_start;
    let virtual_orbitals = mo_coefficients.ncols() - virtual_start;
    let pair_count = active_occupied_orbitals * virtual_orbitals;
    let ao_pair_count = basis_function_pair_count(basis_functions);
    let mut transform = DMatrix::zeros(ao_pair_count, pair_count);

    // Mutate final column storage directly, including when the matrix is empty.
    transform
        .as_mut_slice()
        .par_chunks_mut(ao_pair_count.max(1))
        .enumerate()
        .for_each(|(column, values)| {
            let i = column / virtual_orbitals;
            let a = column % virtual_orbitals;
            let i_orbital = occupied_start + i;
            let a_orbital = virtual_start + a;
            for (ao_pair_index, value) in values.iter_mut().enumerate() {
                let (mu, nu) = PairIndex(ao_pair_index).indices();
                *value = pair_transform_coefficient(mo_coefficients, mu, nu, i_orbital, a_orbital);
            }
        });

    transform
}

fn validate_spin_input(input: &Mp2SpinInput<'_>) -> Result<(), Mp2Error> {
    if input.mo_coefficients.ncols() > input.mo_coefficients.nrows()
        || input.orbital_energies.len() != input.mo_coefficients.ncols()
    {
        return Err(Mp2Error::DimensionMismatch {
            coeff_rows: input.mo_coefficients.nrows(),
            coeff_cols: input.mo_coefficients.ncols(),
            energy_len: input.orbital_energies.len(),
        });
    }

    let total_orbitals = input.mo_coefficients.ncols();
    if total_orbitals == 0 || input.occupied_orbitals > total_orbitals {
        return Err(Mp2Error::InvalidOrbitalPartition {
            occupied: input.occupied_orbitals,
            total: total_orbitals,
        });
    }

    Ok(())
}

#[cfg(any(test, feature = "bench"))]
fn same_spin_correlation_energy(
    ovov_integrals: &DMatrix<f64>,
    orbital_energies: &DVector<f64>,
    occupied_orbitals: usize,
    frozen_orbitals: usize,
) -> Result<f64, Mp2Error> {
    let active_occupied_orbitals = occupied_orbitals - frozen_orbitals;
    let virtual_orbitals = orbital_energies.len() - occupied_orbitals;

    let correlation_energy: f64 = (0..active_occupied_orbitals)
        .into_par_iter()
        .map(|i| -> Result<f64, Mp2Error> {
            let i_orbital = frozen_orbitals + i;
            let mut partial_energy = 0.0;

            for j in 0..active_occupied_orbitals {
                let j_orbital = frozen_orbitals + j;
                for a in 0..virtual_orbitals {
                    let a_orbital = occupied_orbitals + a;
                    let ia = orbital_pair_index(i, a, virtual_orbitals);
                    let ja = orbital_pair_index(j, a, virtual_orbitals);
                    for b in 0..virtual_orbitals {
                        // Antisymmetry makes these same-spin contributions identically zero.
                        if i == j || a == b {
                            continue;
                        }
                        let b_orbital = occupied_orbitals + b;
                        let ib = orbital_pair_index(i, b, virtual_orbitals);
                        let jb = orbital_pair_index(j, b, virtual_orbitals);
                        let direct = ovov_integrals[(ia, jb)];
                        let exchange = ovov_integrals[(ib, ja)];
                        let denominator = orbital_energies[i_orbital] + orbital_energies[j_orbital]
                            - orbital_energies[a_orbital]
                            - orbital_energies[b_orbital];
                        validate_denominator(denominator)?;

                        partial_energy += 0.5 * direct * (direct - exchange) / denominator;
                    }
                }
            }

            Ok(partial_energy)
        })
        .try_reduce(|| 0.0, |left, right| Ok(left + right))?;

    ensure_finite_value(correlation_energy, "MP2 correlation energy")?;
    Ok(correlation_energy)
}

#[cfg(any(test, feature = "bench"))]
fn opposite_spin_correlation_energy(
    ovov_integrals: &DMatrix<f64>,
    alpha_orbital_energies: &DVector<f64>,
    alpha_occupied_orbitals: usize,
    alpha_frozen_orbitals: usize,
    beta_orbital_energies: &DVector<f64>,
    beta_occupied_orbitals: usize,
    beta_frozen_orbitals: usize,
) -> Result<f64, Mp2Error> {
    let alpha_active_occupied_orbitals = alpha_occupied_orbitals - alpha_frozen_orbitals;
    let beta_active_occupied_orbitals = beta_occupied_orbitals - beta_frozen_orbitals;
    let alpha_virtual_orbitals = alpha_orbital_energies.len() - alpha_occupied_orbitals;
    let beta_virtual_orbitals = beta_orbital_energies.len() - beta_occupied_orbitals;

    let correlation_energy: f64 = (0..alpha_active_occupied_orbitals)
        .into_par_iter()
        .map(|i| -> Result<f64, Mp2Error> {
            let i_orbital = alpha_frozen_orbitals + i;
            let mut partial_energy = 0.0;

            for j in 0..beta_active_occupied_orbitals {
                let j_orbital = beta_frozen_orbitals + j;
                for a in 0..alpha_virtual_orbitals {
                    let a_orbital = alpha_occupied_orbitals + a;
                    let ia = orbital_pair_index(i, a, alpha_virtual_orbitals);
                    for b in 0..beta_virtual_orbitals {
                        let b_orbital = beta_occupied_orbitals + b;
                        let jb = orbital_pair_index(j, b, beta_virtual_orbitals);
                        let direct = ovov_integrals[(ia, jb)];
                        let denominator = alpha_orbital_energies[i_orbital]
                            + beta_orbital_energies[j_orbital]
                            - alpha_orbital_energies[a_orbital]
                            - beta_orbital_energies[b_orbital];
                        validate_denominator(denominator)?;

                        partial_energy += direct * direct / denominator;
                    }
                }
            }

            Ok(partial_energy)
        })
        .try_reduce(|| 0.0, |left, right| Ok(left + right))?;

    ensure_finite_value(correlation_energy, "MP2 correlation energy")?;
    Ok(correlation_energy)
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Mp2SpinInput<'a> {
    pub(crate) mo_coefficients: &'a DMatrix<f64>,
    pub(crate) orbital_energies: &'a DVector<f64>,
    pub(crate) occupied_orbitals: usize,
    pub(crate) frozen_orbitals: usize,
}

#[cfg(any(test, feature = "bench"))]
fn pair_transform_coefficient(
    mo_coefficients: &DMatrix<f64>,
    mu: usize,
    nu: usize,
    p: usize,
    q: usize,
) -> f64 {
    let direct = mo_coefficients[(mu, p)] * mo_coefficients[(nu, q)];
    if mu == nu {
        direct
    } else {
        direct + mo_coefficients[(nu, p)] * mo_coefficients[(mu, q)]
    }
}

#[cfg(any(test, feature = "bench"))]
fn orbital_pair_index(left: usize, right: usize, right_count: usize) -> usize {
    left * right_count + right
}

#[cfg(any(test, feature = "bench"))]
fn basis_function_pair_count(basis_functions: usize) -> usize {
    basis_functions * (basis_functions + 1) / 2
}

#[allow(
    dead_code,
    reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
)]
fn mo_two_electron_integral(
    two_electron_integrals: &CompactEri,
    mo_coefficients: &DMatrix<f64>,
    p: usize,
    q: usize,
    r: usize,
    s: usize,
) -> f64 {
    let basis_functions = mo_coefficients.nrows();
    let mut value = 0.0;

    for mu in 0..basis_functions {
        let c_mu_p = mo_coefficients[(mu, p)];
        for nu in 0..basis_functions {
            let c_nu_q = mo_coefficients[(nu, q)];
            let left = c_mu_p * c_nu_q;
            for lambda in 0..basis_functions {
                let c_lambda_r = mo_coefficients[(lambda, r)];
                for sigma in 0..basis_functions {
                    value += left
                        * c_lambda_r
                        * mo_coefficients[(sigma, s)]
                        * two_electron_integrals[(mu, nu, lambda, sigma)];
                }
            }
        }
    }

    value
}

#[cfg(feature = "bench")]
#[non_exhaustive]
pub struct Mp2BenchResult {
    pub dense_elapsed: std::time::Duration,
    pub blocked_elapsed: std::time::Duration,
    pub dense_energy: f64,
    pub blocked_energy: f64,
    pub memory: Mp2MemoryPlan,
}

#[cfg(feature = "bench")]
pub struct Mp2BenchInput {
    coefficients: DMatrix<f64>,
    energies: DVector<f64>,
    eri: CompactEri,
    occupied_orbitals: usize,
}

#[cfg(feature = "bench")]
impl Mp2BenchInput {
    /// Creates deterministic synthetic input for comparing MP2 implementations.
    ///
    /// # Panics
    /// Panics if the synthetic ERI storage cannot be constructed.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        reason = "Synthetic benchmark inputs intentionally map integer indices to floating-point values"
    )]
    pub fn synthetic(n: usize, occupied_orbitals: usize) -> Self {
        let coefficients =
            DMatrix::from_fn(n, n, |i, j| ((i * n + j) as f64 + 0.3).sin() / n as f64);
        let energies = DVector::from_fn(n, |i, _| {
            if i < occupied_orbitals {
                -1.0 - (occupied_orbitals - i) as f64 / n as f64
            } else {
                0.5 + i as f64 / n as f64
            }
        });
        let eri = CompactEri::from_ordered_values_iter(
            n,
            (0..CompactEri::storage_len(n)).map(|k| (k as f64 * 0.7).cos() / 3.0),
        )
        .expect("synthetic ERI storage");

        Self {
            coefficients,
            energies,
            eri,
            occupied_orbitals,
        }
    }

    /// Calculates the dense MP2 energy using the synthetic input.
    #[must_use]
    pub fn dense_energy(&self) -> f64 {
        let input = self.as_input();
        let dense = build_ovov_integrals(&input);
        let virtual_orbitals = self.energies.len() - self.occupied_orbitals;
        (0..self.occupied_orbitals)
            .into_par_iter()
            .map(|i| {
                let mut total = 0.0;
                for j in 0..self.occupied_orbitals {
                    for a in 0..virtual_orbitals {
                        for b in 0..virtual_orbitals {
                            let g = dense[(i * virtual_orbitals + a, j * virtual_orbitals + b)];
                            let x = dense[(i * virtual_orbitals + b, j * virtual_orbitals + a)];
                            total += g * (2.0 * g - x)
                                / (self.energies[i] + self.energies[j]
                                    - self.energies[self.occupied_orbitals + a]
                                    - self.energies[self.occupied_orbitals + b]);
                        }
                    }
                }
                total
            })
            .sum()
    }

    /// Calculates the blocked MP2 energy and returns the selected memory plan.
    ///
    /// # Errors
    ///
    /// Returns an error if the memory budget or numerical result is invalid.
    ///
    /// # Panics
    ///
    /// Panics if the blocked MP2 observer does not report a memory plan for valid nonempty sectors.
    pub fn blocked_energy(&self, budget: u64) -> Result<(f64, Mp2MemoryPlan), Mp2Error> {
        let mut memory = None;
        let energy = correlation_energy_with_memory(&self.as_input(), budget, &mut |plan| {
            memory = Some(plan);
        })?;
        Ok((
            energy,
            memory.expect("the blocked MP2 observer reports a memory plan for nonempty sectors"),
        ))
    }

    /// Returns the estimated temporary workspace for the requested RHF block size.
    ///
    /// # Errors
    ///
    /// Returns an error if computing the workspace size overflows.
    pub fn workspace_for_block_size(&self, block_size: usize) -> Result<u64, Mp2Error> {
        blocked::rhf_workspace_for_block(
            self.coefficients.nrows(),
            self.occupied_orbitals,
            block_size,
        )
    }

    fn as_input(&self) -> Mp2Input<'_> {
        Mp2Input {
            mo_coefficients: &self.coefficients,
            orbital_energies: &self.energies,
            occupied_orbitals: self.occupied_orbitals,
            frozen_orbitals: 0,
            two_electron_integrals: &self.eri,
        }
    }
}

/// Synthetic, deterministic inputs; timing excludes input/ERI construction and SCF.
#[cfg(feature = "bench")]
///
/// # Errors
///
/// Returns an error if the orbital dimensions, memory budget, denominators, or numerical result are
/// invalid.
///
/// # Panics
///
/// Panics if no memory plan is emitted, including when there are no occupied or virtual orbitals.
#[allow(
    clippy::cast_precision_loss,
    reason = "Synthetic benchmark inputs intentionally map integer indices to floating-point values"
)]
pub fn benchmark_mp2(n: usize, occupied: usize, budget: u64) -> Result<Mp2BenchResult, Mp2Error> {
    use std::time::Instant;
    let input = Mp2BenchInput::synthetic(n, occupied);
    let begin = Instant::now();
    let (blocked_energy, memory) = input.blocked_energy(budget)?;
    let blocked_elapsed = begin.elapsed();
    let begin = Instant::now();
    let dense_energy = input.dense_energy();
    Ok(Mp2BenchResult {
        dense_elapsed: begin.elapsed(),
        blocked_elapsed,
        dense_energy,
        blocked_energy,
        memory,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{molecules::Molecule, test_utils};
    use approx::assert_abs_diff_eq;

    #[cfg_attr(target_family = "wasm", ignore = "Requires native threads or panic unwinding")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    #[allow(
        clippy::cast_precision_loss,
        reason = "Fixture dimensions and quadrature orders are small enough to be represented exactly in f64"
    )]
    fn test_ao_pair_matrix_matches_previous_builder_bitwise() {
        for threads in [1, 4] {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap();
            for basis_functions in [0, 1, 2, 5] {
                let pair_count = basis_function_pair_count(basis_functions);
                let mut eri =
                    CompactEri::try_zeroed(basis_functions, crate::config::MemoryLimit::Auto)
                        .unwrap();
                let mut expected = DMatrix::zeros(pair_count, pair_count);
                // Previous builder: read the lower triangle and mirror each value.
                for left in 0..pair_count {
                    let (mu, nu) = PairIndex(left).indices();
                    for right in 0..=left {
                        let (lambda, sigma) = PairIndex(right).indices();
                        let value = (left as f64 - 2.0 * right as f64) / 7.0;
                        eri.try_set(
                            (mu, nu, lambda, sigma),
                            value,
                            crate::config::MemoryLimit::Auto,
                        )
                        .unwrap();
                        expected[(left, right)] = value;
                        expected[(right, left)] = value;
                    }
                }
                let actual = pool.install(|| build_ao_pair_matrix(&eri, basis_functions));
                assert_matrix_bits_equal(&actual, &expected);
            }
        }
    }

    #[cfg_attr(target_family = "wasm", ignore = "Requires native threads or panic unwinding")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    #[allow(
        clippy::cast_precision_loss,
        reason = "Fixture dimensions and quadrature orders are small enough to be represented exactly in f64"
    )]
    fn test_orbital_pair_transform_matches_previous_builder_bitwise() {
        for threads in [1, 4] {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap();
            // Square/rank-reduced coefficients, frozen orbitals and empty sectors.
            for (rows, cols) in [(0, 0), (1, 1), (5, 5), (6, 4)] {
                let coefficients =
                    DMatrix::from_fn(rows, cols, |row, col| (row as f64 - 2.0 * col as f64) / 7.0);
                for occupied_end in 0..=cols {
                    for occupied_start in 0..=occupied_end {
                        let virtuals = cols - occupied_end;
                        let ao_pairs = basis_function_pair_count(rows);
                        let pairs = (occupied_end - occupied_start) * virtuals;
                        let mut expected = DMatrix::zeros(ao_pairs, pairs);
                        // Preserve the previous builder's column and AO-pair order.
                        for column in 0..pairs {
                            let i = occupied_start + column / virtuals;
                            let a = occupied_end + column % virtuals;
                            for pair in 0..ao_pairs {
                                let (mu, nu) = PairIndex(pair).indices();
                                expected[(pair, column)] =
                                    pair_transform_coefficient(&coefficients, mu, nu, i, a);
                            }
                        }
                        let actual = pool.install(|| {
                            build_orbital_pair_transform(
                                &coefficients,
                                occupied_start,
                                occupied_end,
                            )
                        });
                        assert_matrix_bits_equal(&actual, &expected);
                    }
                }
            }
        }
    }

    fn assert_matrix_bits_equal(actual: &DMatrix<f64>, expected: &DMatrix<f64>) {
        assert_eq!(actual.shape(), expected.shape());
        for (actual, expected) in actual.iter().zip(expected.iter()) {
            assert_eq!(actual.to_bits(), expected.to_bits());
        }
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_denominator_guard_boundary_and_non_finite_values() {
        for denominator in [0.0, 1e-15, -1e-15, 1e-12, -1e-12] {
            assert!(matches!(
                validate_denominator(denominator),
                Err(Mp2Error::NearZeroDenominator { .. })
            ));
        }
        for denominator in [2e-12, -2e-12, -1.0] {
            assert!(validate_denominator(denominator).is_ok());
        }
        for denominator in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(matches!(
                validate_denominator(denominator),
                Err(Mp2Error::Numerical(_))
            ));
        }
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_rhf_and_opposite_spin_reject_near_zero_denominators() {
        let coefficients = DMatrix::identity(2, 2);
        let integrals = DMatrix::from_element(1, 1, 1.0);
        let mut eri = CompactEri::try_zeroed(2, crate::config::MemoryLimit::Auto).unwrap();
        eri.try_set((0, 1, 0, 1), 1.0, crate::config::MemoryLimit::Auto)
            .unwrap();
        for gap in [0.0, 1e-15, -1e-15] {
            let energies = DVector::from_vec(vec![0.0, gap]);
            let input = Mp2Input {
                mo_coefficients: &coefficients,
                orbital_energies: &energies,
                occupied_orbitals: 1,
                frozen_orbitals: 0,
                two_electron_integrals: &eri,
            };
            for result in [
                correlation_energy(&input),
                opposite_spin_correlation_energy(&integrals, &energies, 1, 0, &energies, 1, 0),
            ] {
                assert!(matches!(result, Err(Mp2Error::NearZeroDenominator { .. })));
            }
        }
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    #[allow(
        clippy::float_cmp,
        reason = "Skipped same-spin contributions must produce exactly zero"
    )]
    fn test_same_spin_skips_identically_zero_contributions() {
        // Exercise i == j and a == b separately, including a frozen orbital.
        for (occupied, virtuals, frozen) in [(1, 2, 0), (2, 1, 0), (2, 2, 1)] {
            let pairs = (occupied - frozen) * virtuals;
            let integrals = DMatrix::from_element(pairs, pairs, 1.0);
            for gap in [0.0, 1e-15, -1e-15] {
                let mut energies = DVector::zeros(occupied + virtuals);
                for a in occupied..energies.len() {
                    energies[a] = gap;
                }
                assert_eq!(
                    same_spin_correlation_energy(&integrals, &energies, occupied, frozen).unwrap(),
                    0.0
                );
            }
        }
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_same_spin_rejects_near_zero_denominator_for_distinct_orbitals() {
        let mut integrals = DMatrix::zeros(4, 4);
        integrals[(0, 3)] = 1.0;
        integrals[(3, 0)] = 1.0;
        for gap in [0.0, 1e-15, -1e-15] {
            let energies = DVector::from_vec(vec![0.0, 0.0, gap, gap]);
            assert!(matches!(
                same_spin_correlation_energy(&integrals, &energies, 2, 0),
                Err(Mp2Error::NearZeroDenominator { .. })
            ));
        }
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_closed_shell_mp2_distinguishes_iajb_from_ijab() {
        let mo_coefficients = DMatrix::identity(2, 2);
        let orbital_energies = DVector::from_vec(vec![-1.0, 1.0]);
        let mut eri = CompactEri::try_zeroed(2, crate::config::MemoryLimit::Auto).unwrap();
        eri.try_set((0, 1, 0, 1), 1.0, crate::config::MemoryLimit::Auto)
            .unwrap();

        let input = Mp2Input {
            mo_coefficients: &mo_coefficients,
            orbital_energies: &orbital_energies,
            occupied_orbitals: 1,
            frozen_orbitals: 0,
            two_electron_integrals: &eri,
        };

        let correlation_energy = correlation_energy(&input).unwrap();
        let denominator = 2.0 * orbital_energies[0] - 2.0 * orbital_energies[1];
        let expected = 1.0 / denominator;

        assert_abs_diff_eq!(correlation_energy, expected, epsilon = 1e-12);
        assert!(correlation_energy < 0.0);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_closed_shell_mp2_is_zero_without_virtual_coupling() {
        let mo_coefficients = DMatrix::identity(2, 2);
        let orbital_energies = DVector::from_vec(vec![-1.0, 0.5]);
        let eri = CompactEri::try_zeroed(2, crate::config::MemoryLimit::Auto).unwrap();

        let input = Mp2Input {
            mo_coefficients: &mo_coefficients,
            orbital_energies: &orbital_energies,
            occupied_orbitals: 1,
            frozen_orbitals: 0,
            two_electron_integrals: &eri,
        };

        let correlation_energy = correlation_energy(&input).unwrap();
        assert_abs_diff_eq!(correlation_energy, 0.0, epsilon = 1e-12);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_closed_shell_mp2_accepts_rank_reduced_coefficients() {
        let mo_coefficients = DMatrix::from_row_slice(
            3,
            2,
            &[
                1.0, 0.0, //
                0.0, 1.0, //
                0.0, 0.0,
            ],
        );
        let orbital_energies = DVector::from_vec(vec![-1.0, 0.5]);
        let eri = CompactEri::try_zeroed(3, crate::config::MemoryLimit::Auto).unwrap();
        let input = Mp2Input {
            mo_coefficients: &mo_coefficients,
            orbital_energies: &orbital_energies,
            occupied_orbitals: 1,
            frozen_orbitals: 0,
            two_electron_integrals: &eri,
        };

        let correlation_energy = correlation_energy(&input).unwrap();

        assert_abs_diff_eq!(correlation_energy, 0.0, epsilon = 1e-12);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_uhf_unrestricted_mp2_allows_empty_beta_sector() {
        let mo_coefficients = DMatrix::identity(2, 2);
        let alpha_orbital_energies = DVector::from_vec(vec![-1.0, 0.5]);
        let beta_orbital_energies = DVector::from_vec(vec![0.25, 0.75]);
        let eri = CompactEri::try_zeroed(2, crate::config::MemoryLimit::Auto).unwrap();

        let alpha = Mp2SpinInput {
            mo_coefficients: &mo_coefficients,
            orbital_energies: &alpha_orbital_energies,
            occupied_orbitals: 1,
            frozen_orbitals: 0,
        };
        let beta = Mp2SpinInput {
            mo_coefficients: &mo_coefficients,
            orbital_energies: &beta_orbital_energies,
            occupied_orbitals: 0,
            frozen_orbitals: 0,
        };

        let correlation_energy = uhf_correlation_energy(alpha, beta, &eri).unwrap();
        assert_abs_diff_eq!(correlation_energy, 0.0, epsilon = 1e-12);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_uhf_mp2_accepts_rank_reduced_coefficients() {
        let mo_coefficients = DMatrix::from_row_slice(
            3,
            2,
            &[
                1.0, 0.0, //
                0.0, 1.0, //
                0.0, 0.0,
            ],
        );
        let alpha_orbital_energies = DVector::from_vec(vec![-1.0, 0.5]);
        let beta_orbital_energies = DVector::from_vec(vec![0.25, 0.75]);
        let eri = CompactEri::try_zeroed(3, crate::config::MemoryLimit::Auto).unwrap();
        let alpha = Mp2SpinInput {
            mo_coefficients: &mo_coefficients,
            orbital_energies: &alpha_orbital_energies,
            occupied_orbitals: 1,
            frozen_orbitals: 0,
        };
        let beta = Mp2SpinInput {
            mo_coefficients: &mo_coefficients,
            orbital_energies: &beta_orbital_energies,
            occupied_orbitals: 0,
            frozen_orbitals: 0,
        };

        let correlation_energy = uhf_correlation_energy(alpha, beta, &eri).unwrap();

        assert_abs_diff_eq!(correlation_energy, 0.0, epsilon = 1e-12);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_uhf_unrestricted_mp2_allows_spin_sector_without_virtuals() {
        let mo_coefficients = DMatrix::identity(2, 2);
        let alpha_orbital_energies = DVector::from_vec(vec![-1.0, -0.5]);
        let beta_orbital_energies = DVector::from_vec(vec![-0.75, 0.25]);
        let eri = CompactEri::try_zeroed(2, crate::config::MemoryLimit::Auto).unwrap();

        let alpha = Mp2SpinInput {
            mo_coefficients: &mo_coefficients,
            orbital_energies: &alpha_orbital_energies,
            occupied_orbitals: 2,
            frozen_orbitals: 0,
        };
        let beta = Mp2SpinInput {
            mo_coefficients: &mo_coefficients,
            orbital_energies: &beta_orbital_energies,
            occupied_orbitals: 1,
            frozen_orbitals: 0,
        };

        let correlation_energy = uhf_correlation_energy(alpha, beta, &eri).unwrap();
        assert_abs_diff_eq!(correlation_energy, 0.0, epsilon = 1e-12);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_uhf_unrestricted_mp2_allows_fully_frozen_spin_sector() {
        let mo_coefficients = DMatrix::identity(3, 3);
        let alpha_orbital_energies = DVector::from_vec(vec![-1.0, -0.5, 0.5]);
        let beta_orbital_energies = DVector::from_vec(vec![-0.75, 0.25, 0.75]);
        let eri = CompactEri::try_zeroed(3, crate::config::MemoryLimit::Auto).unwrap();

        let alpha = Mp2SpinInput {
            mo_coefficients: &mo_coefficients,
            orbital_energies: &alpha_orbital_energies,
            occupied_orbitals: 2,
            frozen_orbitals: 1,
        };
        let beta = Mp2SpinInput {
            mo_coefficients: &mo_coefficients,
            orbital_energies: &beta_orbital_energies,
            occupied_orbitals: 1,
            frozen_orbitals: 1,
        };

        let correlation_energy = uhf_correlation_energy(alpha, beta, &eri).unwrap();
        assert_abs_diff_eq!(correlation_energy, 0.0, epsilon = 1e-12);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_rhf_closed_shell_mp2_h2_sto3g_matches_pyscf_reference() {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let molecule = Molecule::try_new(
            geometry,
            crate::molecules::Units::Bohr,
            0,
            std::num::NonZeroU8::MIN,
        )
        .unwrap();
        let basis = test_utils::load_sto3g_basis(molecule.geometry());
        let mut scf = test_utils::new_one_electron_scf(&molecule, &basis, 100, 1e-12);

        let scf_result = scf.run().unwrap();
        assert_abs_diff_eq!(
            scf_result.summary().electronic_energy,
            -1.831_863_646_477_507,
            epsilon = 1e-10
        );

        let mp2_result = rhf_closed_shell(&scf, 0).unwrap();
        assert_abs_diff_eq!(
            mp2_result.correlation_energy,
            -0.013_138_073_589_533,
            epsilon = 1e-11
        );
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_rhf_mp2_runs_in_rank_reduced_sto3g_space() {
        use crate::basis::gaussian::basis::Basis;
        use crate::hf::density_guess::core_hamiltonian::CoreHamiltonian;

        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let source_basis = test_utils::load_sto3g_basis(&geometry);
        let basis = Basis::new(vec![
            source_basis.shells[0].clone(),
            source_basis.shells[0].clone(),
            source_basis.shells[1].clone(),
        ]);
        let molecule = Molecule::try_new(
            geometry,
            crate::molecules::Units::Bohr,
            0,
            std::num::NonZeroU8::MIN,
        )
        .unwrap();
        let mut scf = ScfCalculation::new(
            &molecule,
            &basis,
            100,
            1e-12,
            1e-8,
            CoreHamiltonian::default(),
        )
        .unwrap();

        let scf_result = scf.run().unwrap();
        let mp2_result = rhf_closed_shell(&scf, 0).unwrap();

        assert!(matches!(
            scf_result,
            crate::hf::scf_result::ScfOutcome::Converged(_)
        ));
        assert_eq!(scf_result.summary().orthogonalization.basis_dimension, 3);
        assert_eq!(scf_result.summary().orthogonalization.effective_rank, 2);
        assert_eq!(
            scf_result.summary().orthogonalization.discarded_directions,
            1
        );
        assert_eq!(scf.mo_coefficients.shape(), (3, 2));
        assert_abs_diff_eq!(
            scf_result.summary().electronic_energy,
            -1.831_863_646_477_507,
            epsilon = 1e-10
        );
        assert_abs_diff_eq!(
            mp2_result.correlation_energy,
            -0.013_138_073_589_533,
            epsilon = 1e-11
        );
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_uhf_unrestricted_mp2_oh_sto3g_matches_pyscf_reference() {
        use crate::hf::density_guess::core_hamiltonian::CoreHamiltonian;

        let geometry = test_utils::load_sample_geometry_in_bohr("samples/oh/oh.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let molecule = Molecule::try_new(
            geometry,
            crate::molecules::Units::Bohr,
            0,
            std::num::NonZeroU8::new(2).unwrap(),
        )
        .unwrap();
        let mut uhf = crate::hf::uhf::UhfCalculation::new(
            &molecule,
            &basis,
            2000,
            1e-8,
            1e-8,
            CoreHamiltonian::default(),
        )
        .unwrap();
        uhf.enable_diis(6).unwrap();

        let result = uhf.run().unwrap();
        assert!(matches!(
            result,
            crate::hf::scf_result::ScfOutcome::Converged(_)
        ));
        assert_abs_diff_eq!(
            result.summary().electronic_energy,
            -78.727_017_326_066_2,
            epsilon = 5e-7
        );

        let mp2_result = uhf_unrestricted(&uhf, 0).unwrap();
        // PySCF 2.11 UMP2/STO-3G reference for the same OH geometry and spin.
        assert_abs_diff_eq!(
            mp2_result.correlation_energy,
            -0.015_810_842_704_457_904,
            epsilon = 5e-9
        );
        assert_abs_diff_eq!(
            mp2_result.electronic_energy,
            -78.742_828_168_770_67,
            epsilon = 5e-8
        );
    }
}
