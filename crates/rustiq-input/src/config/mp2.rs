use crate::MemoryLimit;
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Mp2Config {
    pub frozen_orbitals: usize,
    pub memory_limit: MemoryLimit,
}
