use super::{ResolvedHfConfig, ResolvedMp2Config};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedMethodConfig {
    pub hf: ResolvedHfConfig,
    pub mp2: Option<ResolvedMp2Config>,
}
