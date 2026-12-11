use crate::{
    nickel::{self, ConfigurationErrorKind},
    output::{render_nickel, render_toml_fragment, Defaults, RenderError, RunfileData},
    parse_nickel, parse_toml,
    parser::configuration_report,
    resolved::{ResolutionError, ResolvedCalculationConfig},
    Editable, Validated,
};
use miette::{miette, Diagnostic, IntoDiagnostic, Report};
use serde::{de::Error as _, Deserialize, Deserializer, Serialize};
use std::{
    ops::{Deref, DerefMut},
    slice::{Iter, IterMut},
    str::FromStr,
    vec::IntoIter,
};

/// A nonempty collection of calculations parsed from a runfile or assembled in Rust.
///
/// Validated inputs are read-only; editable inputs expose mutable slices and
/// collection operations that preserve the nonempty batch invariant.
///
/// ```compile_fail
/// use rustiq_input::ParsedInput;
/// let mut input: ParsedInput = "[basis]\n/// name = 'sto-3g'".parse().unwrap();
/// input[0].molecule.charge = 1;
/// ```
///
/// ```compile_fail
/// use rustiq_input::ParsedInput;
/// let _: ParsedInput = serde_json::from_str("{}").unwrap();
/// ```
///
/// ```compile_fail
/// use rustiq_input::ParsedInput;
/// fn reorder(input: &mut ParsedInput) {
///     input.reverse();
/// }
/// ```
///
/// ```compile_fail
/// use rustiq_input::{ParsedInput, resolved::ResolvedCalculationConfig};
/// fn append(input: &mut ParsedInput, record: ResolvedCalculationConfig) {
///     input.push(record);
/// }
/// ```
///
/// ```compile_fail
/// use rustiq_input::ParsedInput;
/// fn remove(input: &mut ParsedInput) {
///     let _ = input.remove(0);
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(bound(serialize = ""))]
pub struct ParsedInput<S = Validated> {
    calculations: Vec<ResolvedCalculationConfig<S>>,
}

impl<S> ParsedInput<S> {
    /// Construct a nonempty collection of calculations.
    ///
    /// # Errors
    ///
    /// Returns an error if the collection is empty.
    pub fn new(calculations: Vec<ResolvedCalculationConfig<S>>) -> Result<Self, ResolutionError> {
        calculations.try_into()
    }

    /// Return the only calculation in this input.
    ///
    /// # Errors
    /// Returns an error if the batch contains more than one calculation.
    pub fn single_calculation(&self) -> Result<&ResolvedCalculationConfig<S>, ResolutionError> {
        match &**self {
            [calculation] => Ok(calculation),
            calculations => Err(ResolutionError::UnsupportedBatch {
                count: calculations.len(),
            }),
        }
    }
}

impl ParsedInput<Editable> {
    /// Append a calculation to the end of the batch.
    pub fn push(&mut self, calculation: ResolvedCalculationConfig<Editable>) {
        self.calculations.push(calculation);
    }

    /// Insert a calculation at an index, shifting later calculations to the right.
    ///
    /// An index equal to the batch length appends the calculation.
    ///
    /// # Errors
    ///
    /// Returns an error if the index exceeds the batch length.
    pub fn insert(
        &mut self,
        index: usize,
        calculation: ResolvedCalculationConfig<Editable>,
    ) -> Result<(), ResolutionError> {
        if index > self.len() {
            return Err(ResolutionError::IndexOutOfBounds {
                index,
                len: self.len(),
            });
        }
        self.calculations.insert(index, calculation);
        Ok(())
    }

    /// Remove and return a calculation, preserving the order of the remaining ones.
    ///
    /// # Errors
    ///
    /// Returns an error if the index is out of bounds or removal would leave
    /// the batch empty. On error the batch is unchanged.
    pub fn remove(
        &mut self,
        index: usize,
    ) -> Result<ResolvedCalculationConfig<Editable>, ResolutionError> {
        self.check_removal(index)?;
        Ok(self.calculations.remove(index))
    }

    /// Remove and return a calculation by replacing it with the last one.
    ///
    /// Unlike [`Self::remove`], this does not preserve the order of the remaining
    /// calculations and takes constant time.
    ///
    /// # Errors
    ///
    /// Returns an error if the index is out of bounds or removal would leave
    /// the batch empty. On error the batch is unchanged.
    pub fn swap_remove(
        &mut self,
        index: usize,
    ) -> Result<ResolvedCalculationConfig<Editable>, ResolutionError> {
        self.check_removal(index)?;
        Ok(self.calculations.swap_remove(index))
    }

    /// Remove and return the last calculation, or return `None` if only one
    /// calculation remains.
    pub fn pop(&mut self) -> Option<ResolvedCalculationConfig<Editable>> {
        if self.len() > 1 {
            self.calculations.pop()
        } else {
            None
        }
    }

    fn check_removal(&self, index: usize) -> Result<(), ResolutionError> {
        let len = self.len();
        if index >= len {
            return Err(ResolutionError::IndexOutOfBounds { index, len });
        }
        if len == 1 {
            return Err(ResolutionError::EmptyInput);
        }
        Ok(())
    }

    /// Validate every record against the frontend contracts, retaining the
    /// editable input even if validation fails. No resources are loaded.
    ///
    /// # Errors
    /// Returns diagnostics if a record violates the contracts or cannot be represented.
    pub fn validate(&self) -> miette::Result<ParsedInput<Validated>> {
        validate_records(self)
    }

    // Only the embedded evaluator may use this after applying the contracts.
    pub(crate) fn assume_validated(self) -> ParsedInput<Validated> {
        ParsedInput {
            calculations: self
                .calculations
                .into_iter()
                .map(ResolvedCalculationConfig::assume_validated)
                .collect(),
        }
    }
}

impl ParsedInput<Validated> {
    /// Drop the validation guarantee to edit or reorder records.
    #[must_use]
    pub fn into_editable(self) -> ParsedInput<Editable> {
        ParsedInput {
            calculations: self
                .calculations
                .into_iter()
                .map(ResolvedCalculationConfig::into_editable)
                .collect(),
        }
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
        let output = render_toml_fragment(&RunfileData::new(defaults)?.record(calculation)?)?;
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
        let data = RunfileData::new(defaults)?.batch(self)?;
        let output = render_nickel(&data)?;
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
}

// Resolve generated data literals, never interpolated user-provided Nickel code.
pub(crate) fn resolve_data(data: &(impl Serialize + ?Sized)) -> miette::Result<ParsedInput> {
    let value = serde_json::to_value(data).into_diagnostic()?;
    let source = render_nickel(&value).into_diagnostic()?;
    parse_nickel("<configuration.ncl>", &source)
}

pub(crate) fn validate_records(
    records: &[ResolvedCalculationConfig<Editable>],
) -> miette::Result<ParsedInput<Validated>> {
    let restored = resolve_data(records)?;
    if restored.len() != records.len()
        || !restored
            .iter()
            .zip(records)
            .all(|(left, right)| left.as_ref() == right.as_ref())
    {
        return Err(miette!(
            "the resolved input does not preserve the original configuration"
        ));
    }
    Ok(restored)
}

// Keep the invariant even when the embedded evaluator crosses the Serde boundary.
impl<'de> Deserialize<'de> for ParsedInput<Editable> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Transport {
            calculations: Vec<ResolvedCalculationConfig<Editable>>,
        }
        let transport = Transport::deserialize(deserializer)?;
        Self::new(transport.calculations).map_err(D::Error::custom)
    }
}

impl<S> From<ResolvedCalculationConfig<S>> for ParsedInput<S> {
    fn from(calculation: ResolvedCalculationConfig<S>) -> Self {
        Self {
            calculations: vec![calculation],
        }
    }
}

impl<S> TryFrom<Vec<ResolvedCalculationConfig<S>>> for ParsedInput<S> {
    type Error = ResolutionError;

    fn try_from(calculations: Vec<ResolvedCalculationConfig<S>>) -> Result<Self, Self::Error> {
        if calculations.is_empty() {
            return Err(ResolutionError::EmptyInput);
        }
        Ok(Self { calculations })
    }
}

impl<S> From<ParsedInput<S>> for Vec<ResolvedCalculationConfig<S>> {
    fn from(input: ParsedInput<S>) -> Self {
        input.calculations
    }
}

impl<S> TryFrom<ParsedInput<S>> for ResolvedCalculationConfig<S> {
    type Error = ResolutionError;

    fn try_from(input: ParsedInput<S>) -> Result<Self, Self::Error> {
        let [calculation] = <[Self; 1]>::try_from(input.calculations).map_err(|calculations| {
            ResolutionError::UnsupportedBatch {
                count: calculations.len(),
            }
        })?;
        Ok(calculation)
    }
}

impl<S> Deref for ParsedInput<S> {
    type Target = [ResolvedCalculationConfig<S>];

    fn deref(&self) -> &Self::Target {
        &self.calculations
    }
}

impl DerefMut for ParsedInput<Editable> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.calculations
    }
}

impl<S> AsRef<[ResolvedCalculationConfig<S>]> for ParsedInput<S> {
    fn as_ref(&self) -> &[ResolvedCalculationConfig<S>] {
        self
    }
}

impl AsMut<[ResolvedCalculationConfig<Editable>]> for ParsedInput<Editable> {
    fn as_mut(&mut self) -> &mut [ResolvedCalculationConfig<Editable>] {
        self
    }
}

impl<'a, S> IntoIterator for &'a ParsedInput<S> {
    type Item = &'a ResolvedCalculationConfig<S>;
    type IntoIter = Iter<'a, ResolvedCalculationConfig<S>>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a> IntoIterator for &'a mut ParsedInput<Editable> {
    type Item = &'a mut ResolvedCalculationConfig<Editable>;
    type IntoIter = IterMut<'a, ResolvedCalculationConfig<Editable>>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl<S> IntoIterator for ParsedInput<S> {
    type Item = ResolvedCalculationConfig<S>;
    type IntoIter = IntoIter<ResolvedCalculationConfig<S>>;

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

impl FromStr for ParsedInput<Validated> {
    type Err = Report;

    /// Parse unnamed TOML or Nickel. Nickel is tried only if TOML has a syntax
    /// error. If both formats accept the syntax, TOML takes precedence. Nickel imports can read files, so only parse trusted sources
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
