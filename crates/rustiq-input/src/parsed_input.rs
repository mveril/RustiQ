use crate::{
    nickel::{self, export_nickel, ConfigurationErrorKind},
    output::{Defaults, RenderError, TomlOutput},
    parse_nickel, parse_toml,
    parser::configuration_report,
    resolved::{ResolutionError, ResolvedCalculationConfig},
};
use miette::{Diagnostic, Report};
use serde::{de::Error as _, Deserialize, Deserializer, Serialize};
use std::{
    ops::{Deref, DerefMut},
    slice::{Iter, IterMut},
    str::FromStr,
    vec::IntoIter,
};

/// A nonempty collection of calculations parsed from a runfile or assembled in Rust.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ParsedInput {
    calculations: Vec<ResolvedCalculationConfig>,
}

impl ParsedInput {
    /// Construct a nonempty collection of calculations.
    ///
    /// # Errors
    ///
    /// Returns an error if the collection is empty.
    pub fn new(calculations: Vec<ResolvedCalculationConfig>) -> Result<Self, ResolutionError> {
        calculations.try_into()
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

    /// Iterate over the calculations in input order.
    pub fn iter(&self) -> Iter<'_, ResolvedCalculationConfig> {
        self.calculations.iter()
    }

    /// Edit calculations in input order without changing the batch length.
    pub fn iter_mut(&mut self) -> IterMut<'_, ResolvedCalculationConfig> {
        self.calculations.iter_mut()
    }

    /// Serialize a single calculation as TOML.
    ///
    /// # Errors
    ///
    /// Returns an error for a batch or a value that cannot be serialized.
    pub fn to_toml(&self, defaults: Defaults) -> Result<String, RenderError> {
        let calculation = self
            .single_calculation()
            .map_err(|error| RenderError(error.to_string()))?;
        let output = TomlOutput::new(calculation, defaults).render()?;
        let restored =
            parse_toml("<export.toml>", &output).map_err(|error| RenderError(error.to_string()))?;
        self.check_round_trip(&restored)?;
        Ok(output)
    }

    /// Serialize calculations as a Nickel array, preserving their order.
    ///
    /// # Errors
    ///
    /// Returns an error if a value cannot be serialized.
    pub fn to_nickel(&self) -> Result<String, RenderError> {
        self.to_nickel_with_defaults(Defaults::Include)
    }

    /// Serialize a Nickel batch with the given default inclusion policy.
    ///
    /// # Errors
    ///
    /// Returns an error if the exported data does not resolve to the original values.
    pub fn to_nickel_with_defaults(&self, defaults: Defaults) -> Result<String, RenderError> {
        let data = self
            .calculations()
            .iter()
            .map(|record| TomlOutput::new(record, defaults).data())
            .collect::<Result<Vec<_>, _>>()?;
        let json = serde_json::to_string(&data).map_err(|error| RenderError(error.to_string()))?;
        let output = export_nickel(&json);
        let restored = parse_nickel("<export.ncl>", &output)
            .map_err(|error| RenderError(error.to_string()))?;
        self.check_round_trip(&restored)?;
        Ok(output)
    }

    fn check_round_trip(&self, restored: &Self) -> Result<(), RenderError> {
        if self != restored {
            return Err(RenderError(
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
impl<'de> Deserialize<'de> for ParsedInput {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Transport {
            calculations: Vec<ResolvedCalculationConfig>,
        }
        let transport = Transport::deserialize(deserializer)?;
        Self::new(transport.calculations).map_err(D::Error::custom)
    }
}

impl From<ResolvedCalculationConfig> for ParsedInput {
    fn from(calculation: ResolvedCalculationConfig) -> Self {
        Self {
            calculations: vec![calculation],
        }
    }
}

impl TryFrom<Vec<ResolvedCalculationConfig>> for ParsedInput {
    type Error = ResolutionError;

    fn try_from(calculations: Vec<ResolvedCalculationConfig>) -> Result<Self, Self::Error> {
        if calculations.is_empty() {
            return Err(ResolutionError::EmptyInput);
        }
        Ok(Self { calculations })
    }
}

impl From<ParsedInput> for Vec<ResolvedCalculationConfig> {
    fn from(input: ParsedInput) -> Self {
        input.calculations
    }
}

impl TryFrom<ParsedInput> for ResolvedCalculationConfig {
    type Error = ResolutionError;

    fn try_from(input: ParsedInput) -> Result<Self, Self::Error> {
        let [calculation] = <[Self; 1]>::try_from(input.calculations).map_err(|calculations| {
            ResolutionError::UnsupportedBatch {
                count: calculations.len(),
            }
        })?;
        Ok(calculation)
    }
}

impl Deref for ParsedInput {
    type Target = [ResolvedCalculationConfig];

    fn deref(&self) -> &Self::Target {
        self.calculations()
    }
}

impl DerefMut for ParsedInput {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.calculations_mut()
    }
}

impl AsRef<[ResolvedCalculationConfig]> for ParsedInput {
    fn as_ref(&self) -> &[ResolvedCalculationConfig] {
        self.calculations()
    }
}

impl AsMut<[ResolvedCalculationConfig]> for ParsedInput {
    fn as_mut(&mut self) -> &mut [ResolvedCalculationConfig] {
        self.calculations_mut()
    }
}

impl<'a> IntoIterator for &'a ParsedInput {
    type Item = &'a ResolvedCalculationConfig;
    type IntoIter = Iter<'a, ResolvedCalculationConfig>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a> IntoIterator for &'a mut ParsedInput {
    type Item = &'a mut ResolvedCalculationConfig;
    type IntoIter = IterMut<'a, ResolvedCalculationConfig>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl IntoIterator for ParsedInput {
    type Item = ResolvedCalculationConfig;
    type IntoIter = IntoIter<ResolvedCalculationConfig>;

    fn into_iter(self) -> Self::IntoIter {
        self.calculations.into_iter()
    }
}

#[derive(Debug, thiserror::Error, Diagnostic)]
#[error("input could not be parsed as TOML or Nickel")]
struct UnrecognizedInput {
    #[related]
    attempts: Vec<Box<dyn Diagnostic + Send + Sync>>,
}

impl FromStr for ParsedInput {
    type Err = Report;

    /// Parse unnamed TOML or Nickel. Nickel is tried only if TOML has a syntax
    /// error. Nickel imports can read files, so only parse trusted sources
    /// through this trait. Use a named parser to specify a format or file origin.
    fn from_str(source: &str) -> Result<Self, Self::Err> {
        const TOML_NAME: &str = "<input.toml>";
        let (toml, locations) = nickel::parse_toml_with_locations(TOML_NAME, source);
        let errors = match toml {
            Ok(input) => return Ok(input),
            Err(errors) => errors,
        };
        let try_nickel = errors
            .iter()
            .any(|error| error.kind == ConfigurationErrorKind::TomlSyntax);
        let toml_error = || configuration_report(TOML_NAME, source, locations.as_ref(), errors);
        if !try_nickel {
            return Err(toml_error());
        }

        parse_nickel("<input.ncl>", source).map_err(|nickel_error| {
            UnrecognizedInput {
                attempts: vec![toml_error().into(), nickel_error.into()],
            }
            .into()
        })
    }
}
