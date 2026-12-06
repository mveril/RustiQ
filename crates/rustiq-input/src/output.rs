//! Formatting policies and low-level renderers for application-owned records.
//!
//! Use the export methods on [`crate::resolved::ResolvedInput`] for checked
//! runfile serialization. The generic renderer does not validate its schema.

use serde::Serialize;
use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Defaults {
    /// Retain explicit settings, including those equal to their defaults.
    Include,
    /// Omit fields whose values can be restored by the Nickel defaults.
    Omit,
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct RenderError(pub String);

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

/// Serialize a runfile record as TOML.
///
/// # Errors
///
/// Returns an error if the input cannot be represented or violates the contract.
pub fn to_string(value: &impl Serialize) -> Result<String, RenderError> {
    let mut value = serde_json::to_value(value).map_err(|error| RenderError(error.to_string()))?;
    remove_null_fields(&mut value);
    let json = serde_json::to_string(&value).map_err(|error| RenderError(error.to_string()))?;
    format_floats(&super::nickel::export_toml(&json)?)
}

/// Normalize float representations in a TOML document.
///
/// # Errors
///
/// Returns an error if the input cannot be represented or violates the contract.
fn format_floats(toml: &str) -> Result<String, RenderError> {
    let mut document = toml
        .parse::<toml_edit::DocumentMut>()
        .map_err(|error| RenderError(error.to_string()))?;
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
                let mut formatted = scientific
                    .parse::<toml_edit::Value>()
                    .map_err(|error| RenderError(error.to_string()))?;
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

pub struct TomlOutput<'a, T> {
    value: &'a T,
    defaults: Defaults,
}
impl<'a, T: Serialize> TomlOutput<'a, T> {
    /// Select how defaults appear when rendering a calculation record.
    pub fn new(value: &'a T, defaults: Defaults) -> Self {
        Self { value, defaults }
    }

    /// Render the record as TOML.
    ///
    /// # Errors
    ///
    /// Returns an error if the input cannot be represented or violates the contract.
    pub fn render(&self) -> Result<String, RenderError> {
        to_string(&self.data()?)
    }

    /// Render the record as Nickel.
    ///
    /// # Errors
    ///
    /// Returns an error if the input cannot be represented or violates the contract.
    pub fn render_nickel(&self) -> Result<String, RenderError> {
        fn render(value: &serde_json::Value, depth: usize) -> String {
            match value {
                serde_json::Value::Object(fields) => {
                    let mut text = String::from("{\n");
                    for (key, value) in fields.iter().filter(|(_, value)| !value.is_null()) {
                        writeln!(
                            text,
                            "{}{} = {},",
                            "  ".repeat(depth + 1),
                            key,
                            render(value, depth + 1)
                        )
                        .expect("writing to a String cannot fail");
                    }
                    write!(text, "{}}}", "  ".repeat(depth))
                        .expect("writing to a String cannot fail");
                    text
                }
                serde_json::Value::String(value) => format!(
                    "\"{}\"",
                    value
                        .replace('\\', "\\\\")
                        .replace("%{", "\\%{")
                        .replace('\"', "\\\"")
                        .replace('\n', "\\n")
                        .replace('\r', "\\r")
                ),
                serde_json::Value::Array(items) => {
                    let items = items
                        .iter()
                        .map(|item| render(item, depth))
                        .collect::<Vec<_>>();
                    format!("[{}]", items.join(", "))
                }
                _ => value.to_string(),
            }
        }
        Ok(format!("{}\n", render(&self.data()?, 0)))
    }

    pub(crate) fn data(&self) -> Result<serde_json::Value, RenderError> {
        let mut item =
            serde_json::to_value(self.value).map_err(|error| RenderError(error.to_string()))?;
        if self.defaults == Defaults::Include {
            return Ok(item);
        }
        // Nickel supplies one resolved default tree for field comparisons.
        let defaults =
            super::nickel::resolve_toml("[basis]\nname = \"rustiq-default-probe\"\n[method.mp2]\n")
                .map_err(|errors| {
                    RenderError(
                        errors
                            .into_iter()
                            .map(|error| error.message)
                            .collect::<Vec<_>>()
                            .join("\n"),
                    )
                })?;
        let defaults =
            serde_json::to_value(defaults).map_err(|error| RenderError(error.to_string()))?;
        let defaults = defaults
            .pointer("/calculations/0")
            .expect("Nickel resolves a RunFile to one calculation");
        let mut paths = Vec::new();
        collect_fields(&item, &mut Vec::new(), &mut paths);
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
            let Some(value) = path.iter().try_fold(&item, |value, key| value.get(key)) else {
                continue;
            };
            if matches_default(value, default) {
                remove_field(&mut item, &path);
            }
        }
        Ok(item)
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
    use super::format_floats;

    #[test]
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

    #[test]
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
