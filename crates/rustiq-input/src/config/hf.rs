use super::{serialize_finite, Guess, ResolvedDiisConfig, ResolvedOrthogonalizationConfig};
use serde::{Deserialize, Serialize};
use std::num::NonZeroUsize;

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedHfConfig {
    pub method: HfMethod,
    pub max_iterations: NonZeroUsize,
    #[serde(serialize_with = "serialize_finite")]
    pub convergence_threshold: f64,
    pub guess: Guess,
    pub diis: ResolvedDiisConfig,
    pub orthogonalization: ResolvedOrthogonalizationConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
pub enum HfMethod {
    Auto,
    Rhf,
    Uhf,
}
