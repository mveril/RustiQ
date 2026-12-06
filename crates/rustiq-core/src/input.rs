//! Convert resolved input records into scientific configuration.
use crate as rustiq_core;
use rustiq_input::resolved::{
    Distribution, Guess, HfMethod, ResolutionError, ResolvedHfConfig, ResolvedIntegralConfig,
    ResolvedMoleculeConfig, ResolvedMp2Config, Units,
};
pub use rustiq_input::{parse_nickel, parse_nickel_file, parse_toml, parse_toml_file};

fn drift(field: &'static str, error: impl std::fmt::Display) -> ResolutionError {
    ResolutionError::ContractDrift {
        field,
        message: error.to_string(),
    }
}

impl From<&ResolvedMoleculeConfig> for crate::config::MoleculeConfig {
    fn from(value: &ResolvedMoleculeConfig) -> Self {
        use rustiq_core::molecules::Units as CoreUnits;
        rustiq_core::config::MoleculeConfig {
            units: match value.units {
                Units::Bohr => CoreUnits::Bohr,
                Units::Angstrom => CoreUnits::Angstrom,
            },
            charge: value.charge.into(),
            multiplicity: value.multiplicity.into(),
        }
    }
}

impl TryFrom<&ResolvedIntegralConfig> for crate::config::IntegralConfig {
    type Error = ResolutionError;

    fn try_from(value: &ResolvedIntegralConfig) -> Result<Self, Self::Error> {
        let mut config = rustiq_core::config::IntegralConfig::default();
        config.schwarz_threshold = if value.schwarz_threshold == 0.0 {
            None
        } else {
            Some(
                rustiq_core::config::PositiveFiniteF64::try_new(value.schwarz_threshold)
                    .map_err(|e| drift("integrals.schwarz_threshold", e))?,
            )
        }
        .into();
        Ok(config)
    }
}

impl TryFrom<&ResolvedHfConfig> for crate::config::HfConfig {
    type Error = ResolutionError;

    fn try_from(hf: &ResolvedHfConfig) -> Result<Self, Self::Error> {
        use rustiq_core::config::{
            self as core, DiisSize, NonNegativeFiniteF64, PositiveFiniteF64,
        };
        let perturbation = |value: &Option<Distribution>| -> Result<_, ResolutionError> {
            value
                .as_ref()
                .map(|value| {
                    let mut config = core::GuessPerturbationConfig::default();
                    config.random = crate::config::RandomConfig::try_from(value)?;
                    Ok(config)
                })
                .transpose()
        };
        let guess = match &hf.guess {
            Guess::CoreHamiltonian {
                perturbation: value,
            } => core::DensityGuessConfig::CoreHamiltonian {
                perturbation: perturbation(value)?,
            },
            Guess::OneElectron {
                perturbation: value,
            } => core::DensityGuessConfig::OneElectron {
                perturbation: perturbation(value)?,
            },
            Guess::Random { distribution } => core::DensityGuessConfig::Random {
                config: core::RandomGuessConfig {
                    random: crate::config::RandomConfig::try_from(distribution)?,
                },
            },
            Guess::Zero => core::DensityGuessConfig::Zero,
        };
        let mut config = core::HfConfig {
            method: match hf.method {
                HfMethod::Auto => core::HfMethod::Auto,
                HfMethod::Rhf => core::HfMethod::Rhf,
                HfMethod::Uhf => core::HfMethod::Uhf,
            }
            .into(),
            max_iterations: hf.max_iterations,
            convergence_threshold: PositiveFiniteF64::try_new(hf.convergence_threshold)
                .map_err(|e| drift("hf.convergence_threshold", e))?,
            guess: guess.into(),
            ..Default::default()
        };

        let mut diis = core::DiisConfig::default();
        diis.enabled = hf.diis.enabled;
        diis.max_history = DiisSize::try_new(hf.diis.max_history)
            .map_err(|e| drift("diis.max_history", e))?
            .into();
        config.diis = diis;

        let mut orthogonalization = core::OrthogonalizationConfig::default();
        orthogonalization.linear_dependency_threshold =
            NonNegativeFiniteF64::try_new(hf.orthogonalization.linear_dependency_threshold)
                .map_err(|e| drift("orthogonalization.linear_dependency_threshold", e))?
                .into();
        config.orthogonalization = orthogonalization;
        Ok(config)
    }
}

impl From<&ResolvedMp2Config> for crate::config::Mp2Config {
    fn from(value: &ResolvedMp2Config) -> Self {
        let mut config = Self::default();
        config.frozen_orbitals.value = value.frozen_orbitals;
        config.memory_limit.value = value.memory_limit.into();
        config
    }
}

impl TryFrom<&Distribution> for crate::config::RandomConfig {
    type Error = ResolutionError;

    fn try_from(
        value: &Distribution,
    ) -> Result<rustiq_core::config::RandomConfig, ResolutionError> {
        use rustiq_core::config::{
            self as core, DistributionConfig, NormalDistributionConfig, UniformDistributionConfig,
        };
        let (distribution, seed) = match *value {
            Distribution::Normal {
                mean,
                std_dev,
                seed,
            } => {
                if !mean.is_finite() || !std_dev.is_finite() || std_dev <= 0.0 {
                    return Err(drift("guess.distribution", "invalid normal parameters"));
                }
                (
                    DistributionConfig::Normal {
                        config: NormalDistributionConfig {
                            mean,
                            std_dev: rustiq_core::config::PositiveFiniteF64::try_new(std_dev)
                                .map_err(|e| drift("guess.std_dev", e))?,
                        },
                    },
                    seed,
                )
            }
            Distribution::Uniform { min, max, seed } => {
                if !min.is_finite() || !max.is_finite() || max <= min || !(max - min).is_finite() {
                    return Err(drift("guess.distribution", "invalid uniform bounds"));
                }
                (
                    DistributionConfig::Uniform {
                        config: UniformDistributionConfig { min, max },
                    },
                    seed,
                )
            }
        };
        let mut config = core::RandomConfig::new(distribution);
        config.seed = seed;
        Ok(config)
    }
}
impl TryFrom<&crate::config::Mp2Config> for ResolvedMp2Config {
    type Error = ResolutionError;

    fn try_from(value: &crate::config::Mp2Config) -> Result<Self, Self::Error> {
        Ok(Self {
            frozen_orbitals: value.frozen_orbitals.value,
            memory_limit: match value.memory_limit.value {
                crate::config::MemoryLimit::Auto => rustiq_input::MemoryLimit::Auto,
                crate::config::MemoryLimit::Fixed(size) => rustiq_input::MemoryLimit::Fixed(size),
            },
        })
    }
}

impl From<&crate::config::IntegralConfig> for ResolvedIntegralConfig {
    fn from(value: &crate::config::IntegralConfig) -> Self {
        Self {
            schwarz_threshold: value
                .schwarz_threshold
                .value
                .map_or(0.0, crate::config::PositiveFiniteF64::into_inner),
        }
    }
}
