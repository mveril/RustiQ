use crate::{eri::CompactEri, persistence::ArtifactError};

use super::{
    artifact::{private, Artifact},
    rustiq_data::{RustiQData, AO_ERI_ARTIFACT},
};

/// AO electron-repulsion integrals in compact storage order.
pub struct AoEriArtifact;

impl private::Sealed for AoEriArtifact {}

impl Artifact for AoEriArtifact {
    type Value = CompactEri;

    const NAME: &'static str = AO_ERI_ARTIFACT;

    fn is_present(data: &RustiQData) -> bool {
        data.manifest.artifacts.contains_key(AO_ERI_ARTIFACT)
    }

    fn is_compatible(
        data: &RustiQData,
        calculation: &crate::calculation::PreparedCalculation,
    ) -> bool {
        data.matches_eri_identity(calculation)
    }

    fn get(data: &RustiQData) -> Result<Option<CompactEri>, ArtifactError> {
        if !data.manifest.artifacts.contains_key(AO_ERI_ARTIFACT) {
            return Ok(None);
        }
        data.read_eri().map(Some)
    }

    fn get_for_calculation(
        data: &RustiQData,
        calculation: &crate::calculation::PreparedCalculation,
    ) -> Result<Option<CompactEri>, ArtifactError> {
        if !Self::is_present(data) {
            return Ok(None);
        }
        data.read_eri_with_memory_limit(calculation.integral_config().memory_limit.value)
            .map(Some)
    }

    fn check(data: &RustiQData) -> Result<(), ArtifactError> {
        data.check_eri()
    }

    fn borrow(value: &CompactEri) -> super::ArtifactRef<'_> {
        super::ArtifactRef::ao_eri(value)
    }
}
