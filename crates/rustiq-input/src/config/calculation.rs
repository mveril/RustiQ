use super::{BasisConfig, CacheConfig, IntegralConfig, MethodConfig, MoleculeConfig};
use crate::{
    input::{resolve_data, validate_records},
    output::{export_nickel_batch, export_toml_record, Defaults, RenderError},
    Editable, Input, Validated,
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
    pub molecule: MoleculeConfig,
    pub basis: BasisConfig,
    pub method: MethodConfig,
    pub integrals: IntegralConfig,
    pub cache: CacheConfig,
    #[serde(default)]
    pub metadata: super::metadata::Metadata,
}

/// A resolved calculation whose state controls access to editable data.
///
/// Validated records can only be obtained through the frontend contracts.
///
/// ```compile_fail
/// use rustiq_input::config::CalculationConfig;
/// let mut record = CalculationConfig::new("sto-3g").unwrap();
/// record.method.hf.convergence_threshold = -1.0;
/// ```
///
/// ```compile_fail
/// use rustiq_input::config::CalculationConfig;
/// let _: CalculationConfig = serde_json::from_str("{}").unwrap();
/// ```
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(transparent, bound(serialize = ""))]
pub struct CalculationConfig<S = Validated> {
    data: CalculationConfigData,
    #[serde(skip)]
    state: PhantomData<S>,
}

impl<S> Deref for CalculationConfig<S> {
    type Target = CalculationConfigData;

    fn deref(&self) -> &Self::Target {
        &self.data
    }
}

impl DerefMut for CalculationConfig<Editable> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.data
    }
}

impl<S> AsRef<CalculationConfigData> for CalculationConfig<S> {
    fn as_ref(&self) -> &CalculationConfigData {
        self
    }
}

impl AsMut<CalculationConfigData> for CalculationConfig<Editable> {
    fn as_mut(&mut self) -> &mut CalculationConfigData {
        self
    }
}

impl From<CalculationConfigData> for CalculationConfig<Editable> {
    fn from(data: CalculationConfigData) -> Self {
        Self {
            data,
            state: PhantomData,
        }
    }
}

impl<'de> Deserialize<'de> for CalculationConfig<Editable> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        CalculationConfigData::deserialize(deserializer).map(Self::from)
    }
}

impl CalculationConfig<Validated> {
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
    pub fn into_editable(self) -> CalculationConfig<Editable> {
        self.data.into()
    }
}

impl CalculationConfig<Editable> {
    /// Validate this record without consuming the editable data.
    ///
    /// This does not load external resources. Inline molecular states are checked
    /// against their known nuclear charges; other scientific compatibility is
    /// checked by the calculation engine.
    ///
    /// # Errors
    /// Returns diagnostics if the record violates the contracts or cannot be represented.
    pub fn validate(&self) -> miette::Result<CalculationConfig<Validated>> {
        validate_records(std::slice::from_ref(self))?
            .try_into()
            .into_diagnostic()
    }

    pub(crate) fn assume_validated(self) -> CalculationConfig<Validated> {
        CalculationConfig {
            data: self.data,
            state: PhantomData,
        }
    }
}

impl<S> CalculationConfig<S> {
    #[must_use]
    pub fn resource_path(&self, input: Option<&Path>) -> PathBuf {
        let base = input
            .and_then(Path::parent)
            .unwrap_or_else(|| Path::new("."));
        match self.molecule.geometry.path() {
            Some(path) => base.join(path),
            None => base.to_path_buf(),
        }
    }
}

impl FromStr for CalculationConfig<Validated> {
    type Err = Report;

    /// Parse one calculation from trusted TOML or Nickel. See [`Input`]
    /// for the format selection and import policy.
    fn from_str(source: &str) -> Result<Self, Self::Err> {
        Input::from_str(source)?.try_into().into_diagnostic()
    }
}
