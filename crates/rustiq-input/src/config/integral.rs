use super::serialize_finite;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedIntegralConfig {
    #[serde(serialize_with = "serialize_finite")]
    pub schwarz_threshold: f64,
}
