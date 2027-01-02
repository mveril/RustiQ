//! Scientific configuration independent of source formats and environment defaults.
//!
//! Import configuration types, random distributions, and validated scalar values
//! directly from this module. [`Located`] attaches optional frontend source
//! positions without requiring a source file for direct Rust calculations.
//!
//! Extensible option structs are non-exhaustive. Start from [`Default`] and
//! change the public fields you need; future options must default to behavior
//! compatible with existing configurations. This applies to both core defaults
//! and the defaults supplied by an input frontend.
//!
//! ```
//! use rustiq_core::config::{HfConfig, HfMethod, Mp2Config};
//! let mut hf = HfConfig::default();
//! hf.method = HfMethod::Uhf.into();
//! let mut mp2 = Mp2Config::default();
//! mp2.frozen_orbitals = 1.into();
//! ```
//!
//! Struct literals, including update syntax, cannot construct these options
//! outside this crate:
//!
//! ```compile_fail
//! use rustiq_core::config::Mp2Config;
//! let mp2 = Mp2Config { frozen_orbitals: 1.into(), ..Default::default() };
//! ```
pub(crate) mod hf;
mod integrals;
mod molecule;
pub(crate) mod random_config;
pub(crate) mod validated;
pub use crate::resources::MemoryDiscoveryError;
use bytesize::ByteSize;
pub use molecule::{MoleculeConfig, MoleculeConfigError};
pub use random_config::{
    distribution_config::{NormalDistributionConfig, UniformDistributionConfig},
    DistributionConfig, DistributionCreationError, RandomConfig,
};
pub use validated::MemoryPercentage;
pub use validated::{
    DiisSize, DiisSizeError, NonNegativeFiniteF64, NonNegativeFiniteF64Error, PositiveFiniteF64,
    PositiveFiniteF64Error,
};

/// A value with an optional byte range in a source owned by its frontend.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Located<T> {
    pub value: T,
    pub span: Option<miette::SourceSpan>,
}

impl<T> From<T> for Located<T> {
    fn from(value: T) -> Self {
        Self { value, span: None }
    }
}

impl<T> Located<T> {
    /// Extract the value, discarding its optional source location.
    pub fn into_inner(self) -> T {
        self.value
    }
}
pub use hf::{
    resolve_hf_method, DensityGuessConfig, DiisConfig, GuessPerturbationConfig, HfConfig,
    HfConfigError, HfMethod, HfMethodConversionError, HfMethodResolutionError,
    OrthogonalizationConfig, RandomGuessConfig, ResolvedHfMethod, RestrictedMethod,
    UnrestrictedMethod,
};
pub use integrals::{
    DensityFittingConfig, IntegralConfig, IntegralRepresentation, IntegralStrategy,
    ResolvedIntegralBackend, ResolvedIntegralStrategy, DEFAULT_ERI_SCHWARZ_THRESHOLD,
};

/// MP2 options shared by restricted and unrestricted calculations.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct Mp2Config {
    pub frozen_orbitals: Located<usize>,
    /// Additional MP2 matrix workspace budget; excludes existing HF data.
    pub memory_limit: Located<MemoryLimit>,
}

/// Resource-planning budget for an individual calculation stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum MemoryLimit {
    /// Half the currently available memory, with a 512 MiB discovery fallback.
    #[default]
    Auto,
    /// An exact byte budget.
    Fixed(ByteSize),
    /// A percentage of currently available memory, rounded down to whole bytes.
    Percentage(MemoryPercentage),
}

impl MemoryLimit {
    /// Resolve a resource budget before allocating its buffers.
    ///
    /// Available memory is constrained by both the system and detected cgroup.
    /// The resolved budget applies to one resource and does not reserve memory.
    ///
    /// # Errors
    /// Returns an error if an explicit percentage requires memory discovery
    /// and available memory could not be determined.
    pub fn resolve(self) -> Result<ByteSize, MemoryDiscoveryError> {
        crate::resources::resolve_memory_limit(self)
    }
}

impl Default for Mp2Config {
    fn default() -> Self {
        Self {
            frozen_orbitals: 0.into(),
            memory_limit: MemoryLimit::default().into(),
        }
    }
}

#[cfg(test)]
mod memory_tests {
    use super::*;

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn mp2_memory_defaults_to_auto() {
        assert_eq!(Mp2Config::default().memory_limit.value, MemoryLimit::Auto);
    }
}
