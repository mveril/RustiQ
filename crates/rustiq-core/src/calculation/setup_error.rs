use super::{DensityGuessError, EriError, NumericalError};
use crate::scf::hf::{setup::ScfSetupError, uhf::UhfSetupError};
use thiserror::Error;

/// Scientific setup error shared by RHF and UHF.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum HfSetupError {
    #[error(transparent)]
    DensityGuess(#[from] DensityGuessError),
    #[error(transparent)]
    Numerical(#[from] NumericalError),
    #[error(transparent)]
    ElectronRepulsion(#[from] EriError),
}

impl HfSetupError {
    pub(crate) fn input_label(&self) -> &'static str {
        match self {
            Self::ElectronRepulsion(EriError::MemoryDiscovery(_)) => "AO ERI memory limit",
            _ => "SCF configuration",
        }
    }
}

impl From<ScfSetupError<DensityGuessError>> for HfSetupError {
    fn from(error: ScfSetupError<DensityGuessError>) -> Self {
        match error {
            ScfSetupError::DensityGuess(e) => Self::DensityGuess(e),
            ScfSetupError::Numerical(e) => Self::Numerical(e),
            ScfSetupError::ElectronRepulsion(e) => Self::ElectronRepulsion(e),
        }
    }
}

impl From<UhfSetupError<DensityGuessError>> for HfSetupError {
    fn from(error: UhfSetupError<DensityGuessError>) -> Self {
        match error {
            UhfSetupError::Scf(e) => e.into(),
            UhfSetupError::ElectronRepulsion(e) => Self::ElectronRepulsion(e),
        }
    }
}
