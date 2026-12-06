use super::{
    ResolvedBasisConfig, ResolvedCacheConfig, ResolvedIntegralConfig, ResolvedMethodConfig,
    ResolvedMoleculeConfig,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedCalculationConfig {
    pub molecule: ResolvedMoleculeConfig,
    pub basis: ResolvedBasisConfig,
    pub method: ResolvedMethodConfig,
    pub integrals: ResolvedIntegralConfig,
    pub cache: ResolvedCacheConfig,
}

impl ResolvedCalculationConfig {
    #[must_use]
    pub fn resource_path(&self, input: Option<&Path>) -> PathBuf {
        let base = input
            .and_then(Path::parent)
            .unwrap_or_else(|| Path::new("."));
        base.join(&self.molecule.geometry)
    }
}
