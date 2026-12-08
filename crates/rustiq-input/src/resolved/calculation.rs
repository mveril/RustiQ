use super::{
    ResolvedBasisConfig, ResolvedCacheConfig, ResolvedIntegralConfig, ResolvedMethodConfig,
    ResolvedMoleculeConfig,
};
use crate::{
    parsed_input::{resolve_data, validate_records},
    ParsedInput,
};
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
    /// Construct a calculation with the frontend's Nickel defaults.
    ///
    /// The basis name is data, not a Nickel expression. No resources are loaded.
    ///
    /// # Errors
    /// Returns diagnostics if the basis name violates the frontend contract.
    pub fn new(basis_name: impl Into<String>) -> miette::Result<Self> {
        let basis_name: String = basis_name.into();
        let data = serde_json::json!({ "basis": { "name": basis_name } });
        resolve_data(&data)?.try_into().into_diagnostic()
    }

    /// Validate this editable record against the frontend contracts.
    ///
    /// This does not load resources or check scientific compatibility.
    ///
    /// # Errors
    /// Returns diagnostics if the record violates the contracts or cannot be represented.
    pub fn validate(&self) -> miette::Result<()> {
        validate_records(std::slice::from_ref(self))
    }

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
