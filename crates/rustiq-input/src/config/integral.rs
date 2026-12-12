use super::serialize_finite;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct IntegralConfig {
    #[serde(serialize_with = "serialize_finite")]
    pub schwarz_threshold: f64,
    #[serde(default, deserialize_with = "deserialize_memory_limit")]
    pub memory_limit: crate::MemoryLimit,
}

fn deserialize_memory_limit<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<crate::MemoryLimit, D::Error> {
    let text = String::deserialize(deserializer)?;
    text.parse()
        .map_err(|error: String| serde::de::Error::custom(format!("AO ERI memory limit: {error}")))
}
