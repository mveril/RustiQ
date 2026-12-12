use crate::{
    nickel::{self, ConfigurationErrorKind},
    output::{export_nickel_batch, render_nickel, Defaults, RenderError},
    parse_nickel,
    parser::configuration_report,
    config::CalculationConfig,
    BatchError, Editable, Validated,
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
/// use rustiq_input::Input;
/// let mut input: Input = "[basis]\n/// name = 'sto-3g'".parse().unwrap();
/// input[0].molecule.charge = 1;
/// ```
///
/// ```compile_fail
/// use rustiq_input::Input;
/// let _: Input = serde_json::from_str("{}").unwrap();
/// ```
///
/// ```compile_fail
/// use rustiq_input::Input;
/// fn reorder(input: &mut Input) {
///     input.reverse();
/// }
/// ```
///
/// ```compile_fail
/// use rustiq_input::{Input, config::CalculationConfig};
/// fn append(input: &mut Input, record: CalculationConfig) {
///     input.push(record);
/// }
/// ```
///
/// ```compile_fail
/// use rustiq_input::Input;
/// fn remove(input: &mut Input) {
///     let _ = input.remove(0);
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(bound(serialize = ""))]
pub struct Input<S = Validated> {
    calculations: Vec<CalculationConfig<S>>,
}

impl<S> Input<S> {
    /// Construct a nonempty collection of calculations.
    ///
    /// # Errors
    ///
    /// Returns an error if the collection is empty.
    pub fn new(calculations: Vec<CalculationConfig<S>>) -> Result<Self, BatchError> {
        calculations.try_into()
    }

    /// Return the only calculation in this input.
    ///
    /// # Errors
    /// Returns an error if the batch contains more than one calculation.
    pub fn single_calculation(&self) -> Result<&CalculationConfig<S>, BatchError> {
        match &**self {
            [calculation] => Ok(calculation),
            calculations => Err(BatchError::UnsupportedBatch {
                count: calculations.len(),
            }),
        }
    }
}

impl Input<Editable> {
    /// Append a calculation to the end of the batch.
    pub fn push(&mut self, calculation: CalculationConfig<Editable>) {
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
        calculation: CalculationConfig<Editable>,
    ) -> Result<(), BatchError> {
        if index > self.len() {
            return Err(BatchError::IndexOutOfBounds {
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
    ) -> Result<CalculationConfig<Editable>, BatchError> {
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
    ) -> Result<CalculationConfig<Editable>, BatchError> {
        self.check_removal(index)?;
        Ok(self.calculations.swap_remove(index))
    }

    /// Remove and return the last calculation, or return `None` if only one
    /// calculation remains.
    pub fn pop(&mut self) -> Option<CalculationConfig<Editable>> {
        if self.len() > 1 {
            self.calculations.pop()
        } else {
            None
        }
    }

    fn check_removal(&self, index: usize) -> Result<(), BatchError> {
        let len = self.len();
        if index >= len {
            return Err(BatchError::IndexOutOfBounds { index, len });
        }
        if len == 1 {
            return Err(BatchError::EmptyInput);
        }
        Ok(())
    }

    /// Validate every record against the frontend contracts, retaining the
    /// editable input even if validation fails. No resources are loaded.
    ///
    /// # Errors
    /// Returns diagnostics if a record violates the contracts or cannot be represented.
    pub fn validate(&self) -> miette::Result<Input<Validated>> {
        validate_records(self)
    }

    // Only the embedded evaluator may use this after applying the contracts.
    pub(crate) fn assume_validated(self) -> Input<Validated> {
        Input {
            calculations: self
                .calculations
                .into_iter()
                .map(CalculationConfig::assume_validated)
                .collect(),
        }
    }
}

impl Input<Validated> {
    /// Drop the validation guarantee to edit or reorder records.
    #[must_use]
    pub fn into_editable(self) -> Input<Editable> {
        Input {
            calculations: self
                .calculations
                .into_iter()
                .map(CalculationConfig::into_editable)
                .collect(),
        }
    }

    /// Serialize a single calculation as TOML, including default settings.
    ///
    /// # Errors
    ///
    /// Returns an error for a batch or a value that cannot be serialized.
    pub fn to_toml(&self) -> Result<String, RenderError> {
        self.to_toml_with_defaults(Defaults::Include)
    }

    /// Serialize a single calculation as TOML with the given default policy.
    ///
    /// # Errors
    ///
    /// Returns an error for a batch or a value that cannot be serialized.
    pub fn to_toml_with_defaults(&self, defaults: Defaults) -> Result<String, RenderError> {
        self.single_calculation()?.to_toml_with_defaults(defaults)
    }

    /// Serialize calculations as a Nickel array, preserving their order and defaults.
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
        export_nickel_batch(self, defaults)
    }
}

impl Extend<CalculationConfig<Editable>> for Input<Editable> {
    fn extend<T>(&mut self, iter: T)
    where
        T: IntoIterator<Item = CalculationConfig<Editable>>,
    {
        self.calculations.extend(iter);
    }
}

// Resolve generated data literals, never interpolated user-provided Nickel code.
pub(crate) fn resolve_data(data: &(impl Serialize + ?Sized)) -> miette::Result<Input> {
    let value = serde_json::to_value(data).into_diagnostic()?;
    let source = render_nickel(&value).into_diagnostic()?;
    parse_nickel("<configuration.ncl>", &source)
}

pub(crate) fn validate_records(
    records: &[CalculationConfig<Editable>],
) -> miette::Result<Input<Validated>> {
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
impl<'de> Deserialize<'de> for Input<Editable> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Transport {
            calculations: Vec<CalculationConfig<Editable>>,
        }
        let transport = Transport::deserialize(deserializer)?;
        Self::new(transport.calculations).map_err(D::Error::custom)
    }
}

impl<S> From<CalculationConfig<S>> for Input<S> {
    fn from(calculation: CalculationConfig<S>) -> Self {
        Self {
            calculations: vec![calculation],
        }
    }
}

impl<S> TryFrom<Vec<CalculationConfig<S>>> for Input<S> {
    type Error = BatchError;

    fn try_from(calculations: Vec<CalculationConfig<S>>) -> Result<Self, Self::Error> {
        if calculations.is_empty() {
            return Err(BatchError::EmptyInput);
        }
        Ok(Self { calculations })
    }
}

impl<S> From<Input<S>> for Vec<CalculationConfig<S>> {
    fn from(input: Input<S>) -> Self {
        input.calculations
    }
}

impl<S> TryFrom<Input<S>> for CalculationConfig<S> {
    type Error = BatchError;

    fn try_from(input: Input<S>) -> Result<Self, Self::Error> {
        let [calculation] = <[Self; 1]>::try_from(input.calculations).map_err(|calculations| {
            BatchError::UnsupportedBatch {
                count: calculations.len(),
            }
        })?;
        Ok(calculation)
    }
}

impl<S> Deref for Input<S> {
    type Target = [CalculationConfig<S>];

    fn deref(&self) -> &Self::Target {
        &self.calculations
    }
}

impl DerefMut for Input<Editable> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.calculations
    }
}

impl<S> AsRef<[CalculationConfig<S>]> for Input<S> {
    fn as_ref(&self) -> &[CalculationConfig<S>] {
        self
    }
}

impl AsMut<[CalculationConfig<Editable>]> for Input<Editable> {
    fn as_mut(&mut self) -> &mut [CalculationConfig<Editable>] {
        self
    }
}

impl<'a, S> IntoIterator for &'a Input<S> {
    type Item = &'a CalculationConfig<S>;
    type IntoIter = Iter<'a, CalculationConfig<S>>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a> IntoIterator for &'a mut Input<Editable> {
    type Item = &'a mut CalculationConfig<Editable>;
    type IntoIter = IterMut<'a, CalculationConfig<Editable>>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl<S> IntoIterator for Input<S> {
    type Item = CalculationConfig<S>;
    type IntoIter = IntoIter<CalculationConfig<S>>;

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

impl FromStr for Input<Validated> {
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
