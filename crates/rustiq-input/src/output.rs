//! Formatting policies and low-level renderers for application-owned records.
//!
//! Use the export methods on [`crate::Input`] for checked
//! runfile serialization. The generic renderer does not validate its schema.

use crate::{
    config::CalculationConfig,
    nickel::{export_toml, parse_toml},
    parser::configuration_report,
    BatchError,
};
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Defaults {
    /// Retain explicit settings, including those equal to their defaults.
    Include,
    /// Omit fields whose values can be restored by the Nickel defaults.
    Omit,
}

/// Failure to render a configuration or verify a lossless export.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RenderError {
    /// A collection cannot be represented in the selected format.
    #[error(transparent)]
    Batch(#[from] BatchError),
    /// The configuration cannot be serialized as intermediate data.
    #[error(transparent)]
    Serialization(#[from] serde_json::Error),
    /// The generated TOML cannot be formatted.
    #[error(transparent)]
    Toml(#[from] toml_edit::TomlError),
    /// The Nickel literal could not be formatted.
    #[error(transparent)]
    Formatting(#[from] std::fmt::Error),
    /// The requested representation is not supported.
    #[error("{0}")]
    UnsupportedRepresentation(String),
    /// The embedded defaults could not be resolved.
    #[error("could not resolve export defaults: {0}")]
    Defaults(miette::Report),
    /// The generated document could not be parsed and validated.
    #[error("the generated configuration is invalid: {0}")]
    Validation(miette::Report),
    /// The generated document resolves to different values.
    #[error("the exported input does not preserve the original configuration")]
    RoundTripMismatch,
}

fn remove_null_fields(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(fields) => {
            fields.retain(|_, field| !field.is_null());
            fields.values_mut().for_each(remove_null_fields);
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(remove_null_fields),
        _ => {}
    }
}

/// Render a generic Serde value as a TOML fragment.
///
/// This low-level formatter omits null object fields and does not apply the
/// runfile contracts. Use [`crate::Input::to_toml`] for checked exports.
///
/// # Errors
///
/// Returns an error if the value cannot be serialized or represented as TOML.
pub fn render_unvalidated_toml_fragment(value: &impl Serialize) -> Result<String, RenderError> {
    let mut value = serde_json::to_value(value)?;
    remove_null_fields(&mut value);
    let json = serde_json::to_string(&value)?;
    format_floats(&export_toml(&json)?)
}

/// Normalize float representations in a TOML document.
///
/// # Errors
///
/// Returns an error if the input cannot be represented or violates the contract.
fn format_floats(toml: &str) -> Result<String, RenderError> {
    let mut document = toml.parse::<toml_edit::DocumentMut>()?;
    format_item(document.as_item_mut())?;
    Ok(document.to_string())
}

fn format_item(item: &mut toml_edit::Item) -> Result<(), RenderError> {
    match item {
        toml_edit::Item::Value(value) => format_value(value)?,
        toml_edit::Item::Table(table) => {
            for (_, item) in table.iter_mut() {
                format_item(item)?;
            }
        }
        toml_edit::Item::ArrayOfTables(tables) => {
            for table in tables.iter_mut() {
                for (_, item) in table.iter_mut() {
                    format_item(item)?;
                }
            }
        }
        toml_edit::Item::None => {}
    }
    Ok(())
}

fn format_value(value: &mut toml_edit::Value) -> Result<(), RenderError> {
    match value {
        toml_edit::Value::Float(float) if float.value().is_finite() => {
            // LowerExp without a precision produces a shortest round-trip representation.
            let scientific = format!("{:e}", float.value());
            if scientific.len() < float.display_repr().len() {
                let mut formatted = scientific.parse::<toml_edit::Value>()?;
                *formatted.decor_mut() = value.decor().clone();
                *value = formatted;
            }
        }
        toml_edit::Value::Array(array) => {
            for value in array.iter_mut() {
                format_value(value)?;
            }
        }
        toml_edit::Value::InlineTable(table) => {
            for (_, value) in table.iter_mut() {
                format_value(value)?;
            }
        }
        _ => {}
    }
    Ok(())
}

mod nickel_source;
pub(crate) use nickel_source::render as render_nickel;

pub(crate) struct RunfileData {
    defaults: Option<Value>,
}

impl RunfileData {
    pub(crate) fn new(policy: Defaults) -> Result<Self, RenderError> {
        let defaults = if policy == Defaults::Omit {
            const SOURCE: &str = "[basis]\nname = \"rustiq-default-probe\"\n[method.mp2]\n";
            let input = parse_toml(SOURCE).map_err(|errors| {
                RenderError::Defaults(configuration_report("<input.toml>", SOURCE, None, errors))
            })?;
            let record = input.single_calculation()?;
            Some(serde_json::to_value(record)?)
        } else {
            None
        };
        Ok(Self { defaults })
    }

    pub(crate) fn record(&self, value: &impl Serialize) -> Result<Value, RenderError> {
        let mut item = serde_json::to_value(value)?;
        if let Some(defaults) = &self.defaults {
            omit_defaults(&mut item, defaults);
        }
        // Runfile null fields represent absent options. The checked export
        // verifies that omission restores the same options on readback.
        remove_null_fields(&mut item);
        Ok(item)
    }

    pub(crate) fn batch(
        &self,
        records: &[crate::config::CalculationConfig],
    ) -> Result<Value, RenderError> {
        records
            .iter()
            .map(|record| self.record(record))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array)
    }
}

pub(crate) fn export_toml_record(
    record: &CalculationConfig,
    defaults: Defaults,
) -> Result<String, RenderError> {
    let output = render_unvalidated_toml_fragment(&RunfileData::new(defaults)?.record(record)?)?;
    let restored = crate::parse_toml("<export.toml>", &output).map_err(RenderError::Validation)?;
    check_round_trip(std::slice::from_ref(record), &restored)?;
    Ok(output)
}

pub(crate) fn export_nickel_batch(
    records: &[CalculationConfig],
    defaults: Defaults,
) -> Result<String, RenderError> {
    let data = RunfileData::new(defaults)?.batch(records)?;
    let output = render_nickel(&data)?;
    let restored = crate::parse_nickel("<export.ncl>", &output).map_err(RenderError::Validation)?;
    check_round_trip(records, &restored)?;
    Ok(output)
}

fn check_round_trip(
    original: &[CalculationConfig],
    restored: &[CalculationConfig],
) -> Result<(), RenderError> {
    if original != restored {
        return Err(RenderError::RoundTripMismatch);
    }
    Ok(())
}

fn omit_defaults(item: &mut Value, defaults: &Value) {
    let mut paths = Vec::new();
    collect_fields(item, &mut Vec::new(), &mut paths);
    for path in paths {
        // Preserve explicitly requested calculation sections in canonical output.
        if path == ["method"] || path == ["method", "hf"] || path == ["method", "mp2"] {
            continue;
        }
        // basis.name is required by the Nickel schema and has no default.
        if path == ["basis"] || path == ["basis", "name"] {
            continue;
        }
        let Some(default) = path.iter().try_fold(defaults, |value, key| value.get(key)) else {
            continue;
        };
        let Some(value) = path.iter().try_fold(&*item, |value, key| value.get(key)) else {
            continue;
        };
        if matches_default(value, default) {
            remove_field(item, &path);
        }
    }
}

/// Match frontend JSON to the resolved DTO; omitted optional fields correspond to null.
fn matches_default(value: &serde_json::Value, default: &serde_json::Value) -> bool {
    if value == default {
        return true;
    }
    let (Some(value), Some(default)) = (value.as_object(), default.as_object()) else {
        return false;
    };
    value.keys().chain(default.keys()).all(|key| {
        matches_default(
            value.get(key).unwrap_or(&serde_json::Value::Null),
            default.get(key).unwrap_or(&serde_json::Value::Null),
        )
    })
}

fn collect_fields(item: &serde_json::Value, path: &mut Vec<String>, paths: &mut Vec<Vec<String>>) {
    if let Some(table) = item.as_object() {
        for (key, value) in table {
            path.push(key.clone());
            paths.push(path.clone());
            collect_fields(value, path, paths);
            path.pop();
        }
    }
}
fn remove_field(item: &mut serde_json::Value, path: &[String]) -> bool {
    let Some((key, parents)) = path.split_last() else {
        return false;
    };
    parents
        .iter()
        .try_fold(item, |item, key| item.get_mut(key))
        .and_then(serde_json::Value::as_object_mut)
        .is_some_and(|table| table.remove(key).is_some())
}

#[cfg(test)]
mod tests {
    use super::{format_floats, render_unvalidated_toml_fragment};

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn toml_export_preserves_json_strings_and_integers() {
        let text = "quote \" slash \\ tab\t interpolation %{literal} snow 雪";
        let data = serde_json::json!({"value": text, "seed": i64::MAX});
        let rendered = render_unvalidated_toml_fragment(&data).unwrap();
        let parsed = rendered.parse::<toml_edit::DocumentMut>().unwrap();
        assert_eq!(parsed["value"].as_str(), Some(text));
        assert_eq!(parsed["seed"].as_integer(), Some(i64::MAX));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn scientific_notation_preserves_toml_layout_and_non_float_values() {
        let source = r#"# Keep decimal-looking text intact.
text = "0.00000001"
multiline = """
threshold = 0.00000001
"""
iterations = 1000000
zero = 0.0
negative_zero = -0.0
ordinary = 0.01
threshold = 0.00000001 # convergence
values = [0.000000000001, -0.00000001, { threshold = 0.000001 }]

[nested]
threshold = 0.000000000001

[[calculations]]
threshold = 0.00000001
"#;
        let expected = source
            .replace("threshold = 0.00000001 #", "threshold = 1e-8 #")
            .replace(
                "[0.000000000001, -0.00000001, { threshold = 0.000001 }]",
                "[1e-12, -1e-8, { threshold = 1e-6 }]",
            )
            .replace(
                "[nested]\nthreshold = 0.000000000001",
                "[nested]\nthreshold = 1e-12",
            )
            .replace(
                "[[calculations]]\nthreshold = 0.00000001",
                "[[calculations]]\nthreshold = 1e-8",
            );
        assert_eq!(format_floats(source).unwrap(), expected);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn scientific_notation_preserves_float_bits() {
        for number in [
            f64::MIN_POSITIVE,
            f64::from_bits(1),
            f64::MAX,
            1e-12,
            -1e-8,
            1.234_567_890_123_456_7e-12,
            1.234_567_890_123_456_7e20,
            0.01,
            0.0,
            -0.0,
        ] {
            let source = format!("number = {}\n", toml_edit::Value::from(number));
            let output = format_floats(&source).unwrap();
            let parsed = output.parse::<toml_edit::DocumentMut>().unwrap();
            assert_eq!(
                parsed["number"].as_float().unwrap().to_bits(),
                number.to_bits()
            );
        }
    }
}
