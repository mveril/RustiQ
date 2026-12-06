//! Editable frontend records, independent of input syntax and source locations.
//!
//! Parsers apply the Nickel contracts. Direct construction and Serde access
//! are for editing or transport. Use the runfile exporters to validate edited
//! records against the contracts before sharing them.
use serde::{Deserialize, Serialize};
use std::{num::NonZeroU8, path::PathBuf};

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedCalculationConfig {
    pub molecule: ResolvedMoleculeConfig,
    pub basis: ResolvedBasisConfig,
    pub method: ResolvedMethodConfig,
    pub integrals: ResolvedIntegralConfig,
    pub cache: ResolvedCacheConfig,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedMoleculeConfig {
    #[serde(deserialize_with = "deserialize_geometry_path")]
    pub geometry: PathBuf,
    pub charge: i32,
    pub multiplicity: NonZeroU8,
    pub units: Units,
}

fn deserialize_geometry_path<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<PathBuf, D::Error> {
    let path = String::deserialize(deserializer)?;
    validate_geometry_path(&path).map_err(serde::de::Error::custom)?;
    Ok(PathBuf::from(path))
}

/// Check that a geometry path is nonempty.
///
/// # Errors
///
/// Returns an error if the input cannot be represented or violates the contract.
pub fn validate_geometry_path(path: &str) -> Result<(), &'static str> {
    if path.is_empty() {
        return Err("molecule.geometry must be a non-empty file path");
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
pub enum Units {
    Angstrom,
    Bohr,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedBasisConfig {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedMethodConfig {
    pub hf: ResolvedHfConfig,
    pub mp2: Option<ResolvedMp2Config>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedHfConfig {
    pub method: HfMethod,
    pub max_iterations: std::num::NonZeroUsize,
    #[serde(serialize_with = "serialize_finite")]
    pub convergence_threshold: f64,
    pub guess: Guess,
    pub diis: ResolvedDiisConfig,
    pub orthogonalization: ResolvedOrthogonalizationConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
pub enum HfMethod {
    Auto,
    Rhf,
    Uhf,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
// Serde does not support deny_unknown_fields alongside flatten. Nickel checks
// the closed guess records before they cross this boundary.
#[serde(tag = "type")]
pub enum Guess {
    CoreHamiltonian {
        perturbation: Option<Distribution>,
    },
    OneElectron {
        perturbation: Option<Distribution>,
    },
    Random {
        #[serde(flatten)]
        distribution: Distribution,
    },
    Zero,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "distribution", deny_unknown_fields)]
pub enum Distribution {
    Normal {
        #[serde(serialize_with = "serialize_finite")]
        mean: f64,
        #[serde(serialize_with = "serialize_finite")]
        std_dev: f64,
        seed: Option<u64>,
    },
    Uniform {
        #[serde(serialize_with = "serialize_finite")]
        min: f64,
        #[serde(serialize_with = "serialize_finite")]
        max: f64,
        seed: Option<u64>,
    },
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedDiisConfig {
    pub enabled: bool,
    pub max_history: usize,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedOrthogonalizationConfig {
    #[serde(serialize_with = "serialize_finite")]
    pub linear_dependency_threshold: f64,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedMp2Config {
    pub frozen_orbitals: usize,
    pub memory_limit: crate::MemoryLimit,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedIntegralConfig {
    #[serde(serialize_with = "serialize_finite")]
    pub schwarz_threshold: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedCacheConfig {
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedInput {
    calculations: Vec<ResolvedCalculationConfig>,
}

#[derive(Debug, thiserror::Error)]
pub enum ResolutionError {
    #[error("at least one calculation is required")]
    EmptyInput,
    #[error("expected one calculation, found {count}")]
    UnsupportedBatch { count: usize },
    #[error("invalid configuration value at {field}: {message}")]
    InvalidValue {
        field: &'static str,
        message: String,
    },
}

impl ResolvedInput {
    /// Construct a nonempty collection of calculations.
    ///
    /// # Errors
    ///
    /// Returns an error if the input cannot be represented or violates the contract.
    pub fn new(calculations: Vec<ResolvedCalculationConfig>) -> Result<Self, ResolutionError> {
        if calculations.is_empty() {
            return Err(ResolutionError::EmptyInput);
        }
        Ok(Self { calculations })
    }

    #[must_use]
    pub fn calculations(&self) -> &[ResolvedCalculationConfig] {
        &self.calculations
    }

    /// Edit calculation records while preserving the nonempty batch.
    /// Changes are checked when exported.
    pub fn calculations_mut(&mut self) -> &mut [ResolvedCalculationConfig] {
        &mut self.calculations
    }

    /// Serialize a single calculation as TOML.
    ///
    /// # Errors
    ///
    /// Returns an error for a batch or a value that cannot be serialized.
    pub fn to_toml(
        &self,
        defaults: crate::output::Defaults,
    ) -> Result<String, crate::output::RenderError> {
        let calculation = self
            .single_calculation()
            .map_err(|error| crate::output::RenderError(error.to_string()))?;
        let output = crate::output::TomlOutput::new(calculation, defaults).render()?;
        let restored = crate::parse_toml("<export.toml>", &output)
            .map_err(|error| crate::output::RenderError(error.to_string()))?;
        self.check_round_trip(&restored)?;
        Ok(output)
    }

    /// Serialize calculations as a Nickel array, preserving their order.
    ///
    /// # Errors
    ///
    /// Returns an error if a value cannot be serialized.
    pub fn to_nickel(&self) -> Result<String, crate::output::RenderError> {
        self.to_nickel_with_defaults(crate::output::Defaults::Include)
    }

    /// Serialize a Nickel batch with the given default inclusion policy.
    ///
    /// # Errors
    ///
    /// Returns an error if the exported data does not resolve to the original values.
    pub fn to_nickel_with_defaults(
        &self,
        defaults: crate::output::Defaults,
    ) -> Result<String, crate::output::RenderError> {
        let data = self
            .calculations()
            .iter()
            .map(|record| crate::output::TomlOutput::new(record, defaults).data())
            .collect::<Result<Vec<_>, _>>()?;
        let json = serde_json::to_string(&data)
            .map_err(|error| crate::output::RenderError(error.to_string()))?;
        let output = crate::nickel::export_nickel(&json);
        let restored = crate::parse_nickel("<export.ncl>", &output)
            .map_err(|error| crate::output::RenderError(error.to_string()))?;
        self.check_round_trip(&restored)?;
        Ok(output)
    }

    fn check_round_trip(&self, restored: &Self) -> Result<(), crate::output::RenderError> {
        if self != restored {
            return Err(crate::output::RenderError(
                "the exported input does not preserve the original configuration".into(),
            ));
        }
        Ok(())
    }

    /// Return the only calculation in this input.
    ///
    /// # Errors
    ///
    /// Returns an error if the input cannot be represented or violates the contract.
    pub fn single_calculation(&self) -> Result<&ResolvedCalculationConfig, ResolutionError> {
        match self.calculations() {
            [calculation] => Ok(calculation),
            calculations => Err(ResolutionError::UnsupportedBatch {
                count: calculations.len(),
            }),
        }
    }
}

// Keep the invariant even when the embedded evaluator crosses the Serde boundary.
impl<'de> serde::Deserialize<'de> for ResolvedInput {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Transport {
            calculations: Vec<ResolvedCalculationConfig>,
        }
        let transport = Transport::deserialize(deserializer)?;
        Self::new(transport.calculations).map_err(serde::de::Error::custom)
    }
}

impl IntoIterator for ResolvedInput {
    type Item = ResolvedCalculationConfig;
    type IntoIter = std::vec::IntoIter<ResolvedCalculationConfig>;

    fn into_iter(self) -> Self::IntoIter {
        self.calculations.into_iter()
    }
}

impl ResolvedCalculationConfig {
    #[must_use]
    pub fn resource_path(&self, input: Option<&std::path::Path>) -> PathBuf {
        let base = input
            .and_then(std::path::Path::parent)
            .unwrap_or_else(|| std::path::Path::new("."));
        base.join(&self.molecule.geometry)
    }
}

#[derive(Deserialize)]
pub(super) struct PostScfConfig {
    pub(crate) method: ResolvedPostScfMethods,
}

#[derive(Deserialize)]
pub(crate) struct ResolvedPostScfMethods {
    pub(crate) mp2: Option<ResolvedMp2Config>,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "Serde serializer callbacks receive references"
)]
fn serialize_finite<S: serde::Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    if !value.is_finite() {
        return Err(serde::ser::Error::custom(
            "configuration numbers must be finite",
        ));
    }
    serializer.serialize_f64(*value)
}
