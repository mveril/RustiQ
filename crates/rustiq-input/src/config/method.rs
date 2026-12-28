use super::{HfConfig, Mp2Config};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MethodConfig {
    pub hf: HfConfig,
    pub mp2: Option<Mp2Config>,
}
