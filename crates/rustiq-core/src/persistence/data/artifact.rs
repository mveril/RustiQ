use super::{rustiq_data::RustiQData, ArtifactRef};
use crate::persistence::ArtifactError;

pub(crate) mod private {
    pub trait Sealed {}
}

/// A known scientific artifact. Only RustiQ's declared artifact markers implement this trait.
pub trait Artifact: private::Sealed {
    type Value;

    /// Stable logical artifact name, independent of its storage path.
    const NAME: &'static str;

    #[doc(hidden)]
    fn is_present(data: &RustiQData) -> bool;
    #[doc(hidden)]
    fn is_compatible(
        data: &RustiQData,
        calculation: &crate::calculation::PreparedCalculation,
    ) -> bool;

    #[doc(hidden)]
    fn get(data: &RustiQData) -> Result<Option<Self::Value>, ArtifactError>;
    #[doc(hidden)]
    fn get_for_calculation(
        data: &RustiQData,
        _calculation: &crate::calculation::PreparedCalculation,
    ) -> Result<Option<Self::Value>, ArtifactError> {
        Self::get(data)
    }
    #[doc(hidden)]
    fn check(data: &RustiQData) -> Result<(), ArtifactError>;
    #[doc(hidden)]
    fn borrow(value: &Self::Value) -> ArtifactRef<'_>;
}
