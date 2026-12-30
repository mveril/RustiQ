use crate::config::ResolvedHfMethod;
use crate::scf::driver::ScfDriverError;
use nalgebra::DVector;
use thiserror::Error;

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum NumericalError {
    #[error("density fitting is unavailable in this build")]
    DensityFittingUnavailable,
    #[error("density fitting requires an auxiliary basis")]
    MissingAuxiliaryBasis,
    #[error("density fitting cannot use explicitly supplied AO ERIs")]
    DensityFittingWithSuppliedEri,
    #[error("direct density fitting is unsupported")]
    DirectDensityFittingUnsupported,
    #[cfg(feature = "density-fitting")]
    #[error("density fitting setup failed")]
    DensityFittingSetup(#[source] Box<super::density_fitting::DensityFittingError>),
    #[error("direct HF is unavailable in this build")]
    DirectUnavailable,
    #[error("direct HF cannot use explicitly supplied AO ERIs")]
    DirectWithSuppliedEri,
    #[error(
        "direct HF requires an estimated {required} bytes, exceeding the {budget}-byte budget"
    )]
    DirectMemoryBudget { required: u128, budget: u64 },
    #[error(transparent)]
    Cancelled(#[from] crate::cancellation::Cancelled),
    #[cfg(feature = "direct-scf")]
    #[error("experimental direct HF setup failed: {reason}")]
    DirectSetup { reason: String },
    #[error(transparent)]
    NuclearRepulsion(#[from] crate::molecules::NuclearRepulsionError),
    #[error("{matrix} matrix is not positive definite")]
    IndefiniteMatrix { matrix: &'static str },
    #[error("{values} contain a non-finite value")]
    NonFiniteValues { values: &'static str },
    #[error("{value} is not finite")]
    NonFiniteScalar { value: &'static str },
    #[error("{value} must be non-negative, got {norm}")]
    NegativeNorm { value: &'static str, norm: f64 },
    #[error(
        "effective overlap rank {effective_rank} is smaller than the {occupied_orbitals} occupied orbitals"
    )]
    InsufficientOverlapRank {
        effective_rank: usize,
        occupied_orbitals: usize,
    },
    #[error("linear dependency threshold {threshold} must be non-negative and finite")]
    InvalidLinearDependencyThreshold { threshold: f64 },
    #[error("final SCF canonicalization did not reproduce the converged density after {max_iterations} iterations")]
    FinalizationNotConverged { max_iterations: usize },
}

impl ScfDriverError<NumericalError> {
    /// Preserves the HF error and its source chain at the execution boundary.
    pub(super) fn into_hf_error(self, method: ResolvedHfMethod) -> NumericalError {
        let (energy, delta_energy, residual) = match method {
            ResolvedHfMethod::Rhf => (
                "SCF electronic energy",
                "SCF delta energy",
                "SCF residual norm",
            ),
            ResolvedHfMethod::Rohf => (
                "ROHF electronic energy",
                "ROHF delta energy",
                "ROHF residual norm",
            ),
            ResolvedHfMethod::Uhf => (
                "UHF electronic energy",
                "UHF delta energy",
                "UHF residual norm",
            ),
        };
        let norm_error = |value, norm: f64| {
            if norm.is_finite() {
                NumericalError::NegativeNorm { value, norm }
            } else {
                NumericalError::NonFiniteScalar { value }
            }
        };
        match self {
            Self::Cancelled(error) => NumericalError::Cancelled(error),
            Self::Initialization(error)
            | Self::Step(error)
            | Self::Canonicalization(error)
            | Self::DensityAcceptance(error) => error,
            Self::NonFiniteEnergy => NumericalError::NonFiniteScalar { value: energy },
            Self::NonFiniteEnergyChange => NumericalError::NonFiniteScalar {
                value: delta_energy,
            },
            Self::InvalidResidualNorm { value } => norm_error(residual, value),
            Self::InvalidDensityChange { value } => {
                norm_error("SCF canonical density change", value)
            }
            Self::FinalizationNotConverged { max_iterations } => {
                NumericalError::FinalizationNotConverged { max_iterations }
            }
        }
    }
}

pub(crate) fn ensure_finite_values(
    values: &DVector<f64>,
    label: &'static str,
) -> Result<(), NumericalError> {
    if values.iter().all(|value| value.is_finite()) {
        Ok(())
    } else {
        Err(NumericalError::NonFiniteValues { values: label })
    }
}

pub(crate) fn ensure_finite_value(value: f64, label: &'static str) -> Result<(), NumericalError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(NumericalError::NonFiniteScalar { value: label })
    }
}
