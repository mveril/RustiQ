use super::energy_details::ScfEnergyDetails;
use super::orthogonalization::OrthogonalizationInfo;
use crate::scf::driver::ScfTermination;
use std::time::Duration;

#[derive(Debug, Clone)]
#[non_exhaustive]
/// Metrics returned by a completed restricted or unrestricted SCF calculation.
///
/// RustiQ constructs these values. Downstream code should inspect their public
/// fields rather than create synthetic results.
///
/// ```compile_fail
/// use rustiq_core::calculation::{ScfResult, ScfIteration, ScfTimings, ScfSetupTimings};
/// let _ = ScfResult { ..unimplemented!() };
/// let _ = ScfIteration { ..unimplemented!() };
/// let _ = ScfTimings { ..unimplemented!() };
/// let _ = ScfSetupTimings { ..unimplemented!() };
/// ```
pub struct ScfResult {
    pub iterations: usize,
    pub electronic_energy: f64,
    pub nuclear_repulsion_energy: f64,
    pub total_energy: f64,
    pub delta_energy: f64,
    pub residual_norm: f64,
    pub spin: Option<SpinDiagnostics>,
    pub energy_details: ScfEnergyDetails,
    pub orthogonalization: OrthogonalizationInfo,
    pub timings: ScfTimings,
}

/// Spin expectation and contamination of an unrestricted HF determinant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpinDiagnostics {
    pub s_squared: f64,
    pub ideal_s_squared: f64,
    pub spin_contamination: f64,
}

#[derive(Debug, Clone)]
pub(crate) enum ScfOutcome {
    Converged(ScfResult),
    Unconverged(ScfResult),
}

impl ScfOutcome {
    pub(crate) fn summary(&self) -> &ScfResult {
        match self {
            Self::Converged(result) | Self::Unconverged(result) => result,
        }
    }

    pub(crate) fn from_termination(termination: ScfTermination, result: ScfResult) -> Self {
        match termination {
            ScfTermination::Converged => Self::Converged(result),
            ScfTermination::Unconverged => Self::Unconverged(result),
        }
    }
}

#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct ScfTimings {
    pub setup: ScfSetupTimings,
    pub iterations: Duration,
    pub final_energy_details: Duration,
    pub total: Duration,
}

#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct ScfSetupTimings {
    pub core_hamiltonian: Duration,
    pub overlap: Duration,
    pub orthogonalizer: Duration,
    pub electron_repulsion_integrals: Duration,
    pub density_guess: Duration,
    pub initial_orbitals: Duration,
    pub total: Duration,
}
