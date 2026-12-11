use super::{
    ResolvedBasisConfig, ResolvedCacheConfig, ResolvedIntegralConfig, ResolvedMethodConfig,
    ResolvedMoleculeConfig,
};
use crate::{
    output::{export_nickel_batch, export_toml_record, Defaults, RenderError},
    parsed_input::{resolve_data, validate_records},
    Editable, ParsedInput, Validated,
};
use miette::{IntoDiagnostic, Report};
use serde::{Deserialize, Serialize};
use std::{
    marker::PhantomData,
    ops::{Deref, DerefMut},
    path::{Path, PathBuf},
    str::FromStr,
};

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CalculationConfigData {
    pub molecule: ResolvedMoleculeConfig,
    pub basis: ResolvedBasisConfig,
    pub method: ResolvedMethodConfig,
    pub integrals: ResolvedIntegralConfig,
    pub cache: ResolvedCacheConfig,
}

/// A resolved calculation whose state controls access to editable data.
///
/// Validated records can only be obtained through the frontend contracts.
///
/// ```compile_fail
/// use rustiq_input::resolved::ResolvedCalculationConfig;
/// let mut record = ResolvedCalculationConfig::new("sto-3g").unwrap();
/// record.method.hf.convergence_threshold = -1.0;
/// ```
///
/// ```compile_fail
/// use rustiq_input::resolved::ResolvedCalculationConfig;
/// let _: ResolvedCalculationConfig = serde_json::from_str("{}").unwrap();
/// ```
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(transparent, bound(serialize = ""))]
pub struct ResolvedCalculationConfig<S = Validated> {
    data: CalculationConfigData,
    #[serde(skip)]
    state: PhantomData<S>,
}

impl<S> Deref for ResolvedCalculationConfig<S> {
    type Target = CalculationConfigData;

    fn deref(&self) -> &Self::Target {
        &self.data
    }
}

impl DerefMut for ResolvedCalculationConfig<Editable> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.data
    }
}

impl<S> AsRef<CalculationConfigData> for ResolvedCalculationConfig<S> {
    fn as_ref(&self) -> &CalculationConfigData {
        self
    }
}

impl AsMut<CalculationConfigData> for ResolvedCalculationConfig<Editable> {
    fn as_mut(&mut self) -> &mut CalculationConfigData {
        self
    }
}

impl From<CalculationConfigData> for ResolvedCalculationConfig<Editable> {
    fn from(data: CalculationConfigData) -> Self {
        Self {
            data,
            state: PhantomData,
        }
    }
}

impl<'de> Deserialize<'de> for ResolvedCalculationConfig<Editable> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        CalculationConfigData::deserialize(deserializer).map(Self::from)
    }
}

impl ResolvedCalculationConfig<Validated> {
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

    /// Serialize this calculation as TOML, including default settings.
    ///
    /// # Errors
    ///
    /// Returns an error if the configuration cannot be represented losslessly.
    pub fn to_toml(&self) -> Result<String, RenderError> {
        self.to_toml_with_defaults(Defaults::Include)
    }

    /// Serialize this calculation as TOML with the given default inclusion policy.
    ///
    /// # Errors
    ///
    /// Returns an error if the configuration cannot be represented losslessly.
    pub fn to_toml_with_defaults(&self, defaults: Defaults) -> Result<String, RenderError> {
        export_toml_record(self, defaults)
    }

    /// Serialize this calculation as a single-element Nickel array.
    ///
    /// # Errors
    ///
    /// Returns an error if the configuration cannot be represented losslessly.
    pub fn to_nickel(&self) -> Result<String, RenderError> {
        self.to_nickel_with_defaults(Defaults::Include)
    }

    /// Serialize a single-element Nickel array with the given default policy.
    ///
    /// # Errors
    ///
    /// Returns an error if the configuration cannot be represented losslessly.
    pub fn to_nickel_with_defaults(&self, defaults: Defaults) -> Result<String, RenderError> {
        export_nickel_batch(std::slice::from_ref(self), defaults)
    }

    /// Drop the validation guarantee to edit the record.
    #[must_use]
    pub fn into_editable(self) -> ResolvedCalculationConfig<Editable> {
        self.data.into()
    }
}

impl ResolvedCalculationConfig<Editable> {
    /// Construct an editable calculation using the frontend's Nickel defaults.
    ///
    /// # Errors
    ///
    /// Returns diagnostics if the basis name violates the frontend contract.
    pub fn with_defaults(basis_name: impl Into<String>) -> miette::Result<Self> {
        ResolvedCalculationConfig::new(basis_name)
            .map(ResolvedCalculationConfig::into_editable)
    }

    /// Validate this record without consuming the editable data.
    ///
    /// This does not load resources or check scientific compatibility.
    ///
    /// # Errors
    /// Returns diagnostics if the record violates the contracts or cannot be represented.
    pub fn validate(&self) -> miette::Result<ResolvedCalculationConfig<Validated>> {
        validate_records(std::slice::from_ref(self))?
            .try_into()
            .into_diagnostic()
    }

    pub(crate) fn assume_validated(self) -> ResolvedCalculationConfig<Validated> {
        ResolvedCalculationConfig {
            data: self.data,
            state: PhantomData,
        }
    }
}

impl<S> ResolvedCalculationConfig<S> {
    #[must_use]
    pub fn resource_path(&self, input: Option<&Path>) -> PathBuf {
        let base = input
            .and_then(Path::parent)
            .unwrap_or_else(|| Path::new("."));
        base.join(&self.molecule.geometry)
    }
}

impl FromStr for ResolvedCalculationConfig<Validated> {
    type Err = Report;

    /// Parse one calculation from trusted TOML or Nickel. See [`ParsedInput`]
    /// for the format selection and import policy.
    fn from_str(source: &str) -> Result<Self, Self::Err> {
        ParsedInput::from_str(source)?.try_into().into_diagnostic()
    }
}
