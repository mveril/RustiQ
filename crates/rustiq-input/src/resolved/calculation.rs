use super::{
    ResolvedBasisConfig, ResolvedCacheConfig, ResolvedIntegralConfig, ResolvedMethodConfig,
    ResolvedMoleculeConfig,
};
use crate::ParsedInput;
use miette::{IntoDiagnostic, Report};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    str::FromStr,
};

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

impl FromStr for ResolvedCalculationConfig {
    type Err = Report;

    /// Parse one calculation from trusted TOML or Nickel. See [`ParsedInput`]
    /// for the format selection and import policy.
    fn from_str(source: &str) -> Result<Self, Self::Err> {
        ParsedInput::from_str(source)?.try_into().into_diagnostic()
    }
}
