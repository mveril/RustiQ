use super::serialize_finite;
use serde::{Deserialize, Serialize};

/// Requested strategy for AO electron-repulsion integrals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IntegralStrategy {
    #[default]
    Auto,
    Stored,
    Direct,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct IntegralConfig {
    #[serde(default)]
    pub strategy: IntegralStrategy,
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
