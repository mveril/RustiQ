use serde::{de, Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

/// Portable, data-only metadata attached to one calculation.
///
/// The object can contain nested objects, heterogeneous arrays, strings,
/// booleans, signed 64-bit integers, and finite floating-point values.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(transparent)]
pub struct Metadata(Map<String, Value>);

impl Metadata {
    /// Build metadata from a JSON object after checking the portable value set.
    ///
    /// # Errors
    /// Returns an error if the value is not an object or contains unsupported data.
    pub fn from_value(value: Value) -> Result<Self, String> {
        if !value.is_object() {
            return Err("metadata must be a dictionary".into());
        }
        let mut nodes = 0;
        validate(&value, 0, &mut nodes)?;
        match value {
            Value::Object(object) => Ok(Self(object)),
            _ => unreachable!("checked above"),
        }
    }

    #[must_use]
    pub fn as_map(&self) -> &Map<String, Value> {
        &self.0
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<'de> Deserialize<'de> for Metadata {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Self::from_value(value).map_err(de::Error::custom)
    }
}

fn validate(value: &Value, depth: usize, nodes: &mut usize) -> Result<(), String> {
    *nodes += 1;
    if depth > 64 || *nodes > 10_000 {
        return Err("metadata exceeds the supported nesting or item limit".into());
    }
    match value {
        Value::Null => Err("metadata does not support null values".into()),
        Value::Number(number) => {
            if number
                .as_u64()
                .is_some_and(|integer| integer > i64::MAX as u64)
            {
                return Err("metadata integers must fit in signed 64-bit range".into());
            }
            if number.as_i64().is_none() && number.as_u64().is_none() {
                let number = number.as_f64().ok_or_else(|| {
                    "metadata number cannot be represented as binary64".to_owned()
                })?;
                if !number.is_finite() {
                    return Err("metadata numbers must be finite".into());
                }
            }
            Ok(())
        }
        Value::Array(values) => values
            .iter()
            .try_for_each(|value| validate(value, depth + 1, nodes)),
        Value::Object(fields) => fields
            .values()
            .try_for_each(|value| validate(value, depth + 1, nodes)),
        Value::Bool(_) | Value::String(_) => Ok(()),
    }
}
