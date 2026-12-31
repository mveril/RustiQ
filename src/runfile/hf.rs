use std::num::NonZeroUsize;

use serde::{Deserialize, Serialize};

use crate::runfile::validated::{DiisSize, NonNegativeFiniteF64, PositiveFiniteF64};
use rustiq_core::molecules::Molecule;

mod density_guess_config;
mod guess_perturbation_config;
mod random_guess_config;

pub use density_guess_config::DensityGuessConfig;
pub use guess_perturbation_config::GuessPerturbationConfig;
pub use random_guess_config::RandomGuessConfig;

#[derive(Debug, serde::Serialize)]
pub struct HfConfig {
    pub method: HfMethod,
    pub max_iterations: NonZeroUsize,
    #[serde(serialize_with = "crate::runfile::validated::positive_finite_f64::serialize")]
    pub convergence_threshold: PositiveFiniteF64,
    pub guess: DensityGuessConfig,
    pub diis: DiisConfig,
    pub orthogonalization: OrthogonalizationConfig,
}

impl Default for HfConfig {
    fn default() -> Self {
        Self {
            method: HfMethod::default(),
            max_iterations: default_max_iter(),
            convergence_threshold: default_conv_threshold(),
            guess: DensityGuessConfig::default(),
            diis: DiisConfig::default(),
            orthogonalization: OrthogonalizationConfig::default(),
        }
    }
}

#[derive(Debug, serde::Serialize)]
pub struct DiisConfig {
    pub enabled: bool,
    #[serde(serialize_with = "crate::runfile::validated::diis_size::serialize")]
    pub max_history: DiisSize,
}

impl Default for DiisConfig {
    fn default() -> Self {
        Self {
            enabled: default_diis_enabled(),
            max_history: default_diis_size(),
        }
    }
}

#[derive(Debug, serde::Serialize)]
pub struct OrthogonalizationConfig {
    #[serde(serialize_with = "crate::runfile::validated::non_negative_finite_f64::serialize")]
    pub linear_dependency_threshold: NonNegativeFiniteF64,
}

impl Default for OrthogonalizationConfig {
    fn default() -> Self {
        Self {
            linear_dependency_threshold: default_linear_dependency_threshold(),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum HfMethod {
    #[default]
    Auto,
    Rhf,
    Uhf,
}

pub use rustiq_core::config::{HfMethodResolutionError, ResolvedHfMethod};

impl HfMethod {
    pub fn resolve(
        &self,
        molecule: &Molecule,
    ) -> Result<ResolvedHfMethod, HfMethodResolutionError> {
        rustiq_core::config::HfMethod::from(self).resolve(molecule)
    }
}

fn default_conv_threshold() -> PositiveFiniteF64 {
    PositiveFiniteF64::try_new(1e-8).expect("default convergence threshold is positive and finite")
}

fn default_linear_dependency_threshold() -> NonNegativeFiniteF64 {
    NonNegativeFiniteF64::try_new(1e-8)
        .expect("default linear dependency threshold is non-negative and finite")
}

fn default_max_iter() -> NonZeroUsize {
    NonZeroUsize::new(100).expect("default max iterations is non-zero")
}

const fn default_diis_enabled() -> bool {
    true
}

fn default_diis_size() -> DiisSize {
    DiisSize::try_new(6).expect("default DIIS history size is at least 2")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse_hf(source: &str) -> miette::Result<HfConfig> {
        let source = source
            .replace("[diis]", "[method.hf.diis]")
            .replace("[orthogonalization]", "[method.hf.orthogonalization]");
        super::super::parse_section("method.hf", &source).map(|runfile| runfile.method.hf.unwrap())
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "Configuration and portable round trips must preserve literal values and identical execution results exactly"
    )]
    fn hf_defaults_enable_diis_with_six_history_entries() {
        let config: HfConfig = parse_hf("").unwrap();

        assert_eq!(config.method, HfMethod::Auto);
        assert_eq!(config.max_iterations.get(), 100);
        assert_eq!(config.convergence_threshold.into_inner(), 1e-8);
        assert!(config.diis.enabled);
        assert_eq!(config.diis.max_history.into_inner(), 6);
        assert_eq!(
            config
                .orthogonalization
                .linear_dependency_threshold
                .into_inner(),
            1e-8
        );
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "Configuration and portable round trips must preserve literal values and identical execution results exactly"
    )]
    fn nested_diis_and_orthogonalization_deserialize() {
        let config: HfConfig = parse_hf(
            r"
            [diis]
            enabled = true
            max_history = 8

            [orthogonalization]
            linear_dependency_threshold = 1e-7
            ",
        )
        .unwrap();

        assert!(config.diis.enabled);
        assert_eq!(config.diis.max_history.into_inner(), 8);
        assert_eq!(
            config
                .orthogonalization
                .linear_dependency_threshold
                .into_inner(),
            1e-7
        );
    }

    #[test]
    fn diis_can_be_explicitly_disabled() {
        let config = parse_hf("[diis]\nenabled = false").unwrap();
        assert!(!config.diis.enabled);
        assert_eq!(config.diis.max_history.into_inner(), 6);
    }

    #[test]
    fn invalid_diis_history_is_rejected_at_parse_time() {
        assert!(parse_hf("[diis]\nenabled = true\nmax_history = 1").is_err());
    }
}
