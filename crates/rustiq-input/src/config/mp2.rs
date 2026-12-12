use crate::MemoryLimit;
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedMp2Config {
    pub frozen_orbitals: usize,
    pub memory_limit: MemoryLimit,
}
