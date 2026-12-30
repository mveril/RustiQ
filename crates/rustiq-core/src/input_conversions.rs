//! Convert resolved input records into scientific configuration.
use crate as rustiq_core;
use rustiq_input::config::{
    ConversionError, DiisConfig as InputDiisConfig, Distribution, Guess, HfConfig as InputHfConfig,
    HfMethod, IntegralConfig as InputIntegralConfig, MoleculeConfig as InputMoleculeConfig,
    Mp2Config as InputMp2Config, OrthogonalizationConfig as InputOrthogonalizationConfig, Units,
};

fn invalid(field: &'static str, error: impl std::fmt::Display) -> ConversionError {
    ConversionError::InvalidValue {
        field,
        message: error.to_string(),
    }
}

impl From<Units> for crate::molecules::Units {
    fn from(units: Units) -> Self {
        match units {
            Units::Bohr => Self::Bohr,
            Units::Angstrom => Self::Angstrom,
        }
    }
}

impl From<crate::molecules::Units> for Units {
    fn from(units: crate::molecules::Units) -> Self {
        match units {
            crate::molecules::Units::Bohr => Self::Bohr,
            crate::molecules::Units::Angstrom => Self::Angstrom,
        }
    }
}

impl From<&InputMoleculeConfig> for crate::config::MoleculeConfig {
    fn from(value: &InputMoleculeConfig) -> Self {
        Self {
            units: value.units.into(),
            charge: value.charge.into(),
            multiplicity: value.multiplicity.into(),
        }
    }
}

impl TryFrom<&InputIntegralConfig> for crate::config::IntegralConfig {
    type Error = ConversionError;

    fn try_from(value: &InputIntegralConfig) -> Result<Self, Self::Error> {
        use rustiq_input::config::{
            IntegralRepresentation as InputRepresentation, IntegralStrategy as InputStrategy,
        };

        let mut config = rustiq_core::config::IntegralConfig::default();
        config.representation = match (value.representation, &value.auxiliary_basis) {
            (InputRepresentation::DensityFitting, Some(name)) if !name.trim().is_empty() => {
                crate::config::IntegralRepresentation::DensityFitting(
                    crate::config::DensityFittingConfig::new(name.clone()),
                )
            }
            (InputRepresentation::DensityFitting, _) => {
                return Err(invalid(
                    "integrals.auxiliary_basis",
                    "density fitting requires an auxiliary basis name",
                ));
            }
            (_, Some(_)) => {
                return Err(invalid(
                    "integrals.auxiliary_basis",
                    "requires the density-fitting integral representation",
                ));
            }
            (InputRepresentation::Conventional, None) => {
                crate::config::IntegralRepresentation::Conventional
            }
        }
        .into();
        if value.representation == InputRepresentation::DensityFitting
            && value.strategy == InputStrategy::Direct
        {
            return Err(invalid(
                "integrals.strategy",
                "direct density fitting is unsupported",
            ));
        }
        config.strategy = match value.strategy {
            InputStrategy::Auto => crate::config::IntegralStrategy::Auto,
            InputStrategy::Stored => crate::config::IntegralStrategy::Stored,
            InputStrategy::Direct => crate::config::IntegralStrategy::Direct,
        }
        .into();
        config.schwarz_threshold = if value.schwarz_threshold == 0.0 {
            None
        } else {
            Some(
                rustiq_core::config::PositiveFiniteF64::try_new(value.schwarz_threshold)
                    .map_err(|e| invalid("integrals.schwarz_threshold", e))?,
            )
        }
        .into();
        value
            .memory_limit
            .validate()
            .map_err(|error| invalid("integrals.memory_limit", error))?;
        config.memory_limit = import_memory_limit(value.memory_limit).into();
        Ok(config)
    }
}

impl TryFrom<&InputHfConfig> for crate::config::HfConfig {
    type Error = ConversionError;

    fn try_from(hf: &InputHfConfig) -> Result<Self, Self::Error> {
        use crate::config::{self as core, PositiveFiniteF64};
        Ok(core::HfConfig {
            method: core::HfMethod::from(hf.method).into(),
            max_iterations: hf.max_iterations,
            convergence_threshold: PositiveFiniteF64::try_new(hf.convergence_threshold)
                .map_err(|error| invalid("hf.convergence_threshold", error))?,
            guess: core::DensityGuessConfig::try_from(&hf.guess)?.into(),
            diis: (&hf.diis).try_into()?,
            orthogonalization: (&hf.orthogonalization).try_into()?,
        })
    }
}

impl From<HfMethod> for crate::config::HfMethod {
    fn from(method: HfMethod) -> Self {
        match method {
            HfMethod::Auto => Self::Auto,
            HfMethod::Rhf => Self::Rhf,
            HfMethod::Uhf => Self::Uhf,
            HfMethod::Rohf => Self::Rohf,
        }
    }
}

impl From<crate::config::HfMethod> for HfMethod {
    fn from(method: crate::config::HfMethod) -> Self {
        use crate::config::HfMethod as CoreMethod;
        match method {
            CoreMethod::Auto => Self::Auto,
            CoreMethod::Rhf => Self::Rhf,
            CoreMethod::Uhf => Self::Uhf,
            CoreMethod::Rohf => Self::Rohf,
        }
    }
}

impl TryFrom<&InputDiisConfig> for crate::config::DiisConfig {
    type Error = ConversionError;

    fn try_from(value: &InputDiisConfig) -> Result<Self, Self::Error> {
        Ok(Self {
            enabled: value.enabled,
            max_history: crate::config::DiisSize::try_new(value.max_history)
                .map_err(|error| invalid("diis.max_history", error))?
                .into(),
        })
    }
}

impl From<&crate::config::DiisConfig> for InputDiisConfig {
    fn from(value: &crate::config::DiisConfig) -> Self {
        Self {
            enabled: value.enabled,
            max_history: value.max_history.value.into_inner(),
        }
    }
}

impl TryFrom<&InputOrthogonalizationConfig> for crate::config::OrthogonalizationConfig {
    type Error = ConversionError;

    fn try_from(value: &InputOrthogonalizationConfig) -> Result<Self, Self::Error> {
        Ok(Self {
            linear_dependency_threshold: crate::config::NonNegativeFiniteF64::try_new(
                value.linear_dependency_threshold,
            )
            .map_err(|error| invalid("orthogonalization.linear_dependency_threshold", error))?
            .into(),
        })
    }
}

impl From<&crate::config::OrthogonalizationConfig> for InputOrthogonalizationConfig {
    fn from(value: &crate::config::OrthogonalizationConfig) -> Self {
        Self {
            linear_dependency_threshold: value.linear_dependency_threshold.value.into_inner(),
        }
    }
}

impl TryFrom<&Guess> for crate::config::DensityGuessConfig {
    type Error = ConversionError;

    fn try_from(guess: &Guess) -> Result<Self, Self::Error> {
        use crate::config::{GuessPerturbationConfig, RandomGuessConfig};
        let perturbation = |value: Option<&Distribution>| -> Result<_, ConversionError> {
            value
                .map(|value| {
                    Ok(GuessPerturbationConfig {
                        random: value.try_into()?,
                    })
                })
                .transpose()
        };
        Ok(match guess {
            Guess::CoreHamiltonian {
                perturbation: value,
            } => Self::CoreHamiltonian {
                perturbation: perturbation(value.as_ref())?,
            },
            Guess::OneElectron {
                perturbation: value,
            } => Self::OneElectron {
                perturbation: perturbation(value.as_ref())?,
            },
            Guess::Random { distribution } => Self::Random {
                config: RandomGuessConfig {
                    random: distribution.try_into()?,
                },
            },
            Guess::Zero => Self::Zero,
        })
    }
}

impl TryFrom<crate::config::DensityGuessConfig> for Guess {
    type Error = ConversionError;

    fn try_from(guess: crate::config::DensityGuessConfig) -> Result<Self, Self::Error> {
        use crate::config::DensityGuessConfig as CoreGuess;
        let perturbation = |value: Option<crate::config::GuessPerturbationConfig>| {
            value
                .map(|value| Distribution::try_from(&value.random))
                .transpose()
        };
        Ok(match guess {
            CoreGuess::CoreHamiltonian {
                perturbation: value,
            } => Self::CoreHamiltonian {
                perturbation: perturbation(value)?,
            },
            CoreGuess::OneElectron {
                perturbation: value,
            } => Self::OneElectron {
                perturbation: perturbation(value)?,
            },
            CoreGuess::Random { config } => Self::Random {
                distribution: (&config.random).try_into()?,
            },
            CoreGuess::Zero => Self::Zero,
        })
    }
}

impl TryFrom<&crate::config::RandomConfig> for Distribution {
    type Error = ConversionError;

    fn try_from(value: &crate::config::RandomConfig) -> Result<Self, Self::Error> {
        use crate::config::DistributionConfig;
        match value.distribution {
            DistributionConfig::Normal { config } if config.mean.is_finite() => Ok(Self::Normal {
                mean: config.mean,
                std_dev: config.std_dev.into_inner(),
                seed: value.seed,
            }),
            DistributionConfig::Uniform { config }
                if config.min.is_finite()
                    && config.max > config.min
                    && (config.max - config.min).is_finite() =>
            {
                Ok(Self::Uniform {
                    min: config.min,
                    max: config.max,
                    seed: value.seed,
                })
            }
            _ => Err(invalid(
                "guess.distribution",
                "invalid distribution parameters",
            )),
        }
    }
}

impl TryFrom<&crate::config::HfConfig> for InputHfConfig {
    type Error = ConversionError;

    fn try_from(value: &crate::config::HfConfig) -> Result<Self, Self::Error> {
        Ok(Self {
            method: value.method.value.into(),
            max_iterations: value.max_iterations,
            convergence_threshold: value.convergence_threshold.into_inner(),
            guess: value.guess.value.try_into()?,
            diis: (&value.diis).into(),
            orthogonalization: (&value.orthogonalization).into(),
        })
    }
}

impl TryFrom<rustiq_input::MemoryLimit> for crate::config::MemoryLimit {
    type Error = ConversionError;

    fn try_from(limit: rustiq_input::MemoryLimit) -> Result<Self, Self::Error> {
        limit
            .validate()
            .map_err(|error| invalid("mp2.memory_limit", error))?;
        Ok(import_memory_limit(limit))
    }
}

fn import_memory_limit(limit: rustiq_input::MemoryLimit) -> crate::config::MemoryLimit {
    use crate::config::{MemoryLimit, MemoryPercentage};
    match limit {
        rustiq_input::MemoryLimit::Auto => MemoryLimit::Auto,
        rustiq_input::MemoryLimit::Fixed(size) => MemoryLimit::Fixed(size),
        rustiq_input::MemoryLimit::Percentage(percentage) => MemoryLimit::Percentage(
            MemoryPercentage::new(percentage.get()).expect("validated input percentage"),
        ),
    }
}

fn export_memory_limit(limit: crate::config::MemoryLimit) -> rustiq_input::MemoryLimit {
    use rustiq_input::{MemoryLimit, MemoryPercentage};
    match limit {
        crate::config::MemoryLimit::Auto => MemoryLimit::Auto,
        crate::config::MemoryLimit::Fixed(size) => MemoryLimit::Fixed(size),
        crate::config::MemoryLimit::Percentage(percentage) => MemoryLimit::Percentage(
            MemoryPercentage::new(percentage.get()).expect("validated core percentage"),
        ),
    }
}

impl TryFrom<crate::config::MemoryLimit> for rustiq_input::MemoryLimit {
    type Error = ConversionError;

    fn try_from(limit: crate::config::MemoryLimit) -> Result<Self, Self::Error> {
        let limit = export_memory_limit(limit);
        limit
            .validate()
            .map_err(|error| invalid("mp2.memory_limit", error))?;
        Ok(limit)
    }
}

impl TryFrom<&InputMp2Config> for crate::config::Mp2Config {
    type Error = ConversionError;

    fn try_from(value: &InputMp2Config) -> Result<Self, Self::Error> {
        Ok(Self {
            frozen_orbitals: value.frozen_orbitals.into(),
            memory_limit: crate::config::MemoryLimit::try_from(value.memory_limit)?.into(),
        })
    }
}

impl TryFrom<&Distribution> for crate::config::RandomConfig {
    type Error = ConversionError;

    fn try_from(
        value: &Distribution,
    ) -> Result<rustiq_core::config::RandomConfig, ConversionError> {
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
                    return Err(invalid("guess.distribution", "invalid normal parameters"));
                }
                (
                    DistributionConfig::Normal {
                        config: NormalDistributionConfig {
                            mean,
                            std_dev: rustiq_core::config::PositiveFiniteF64::try_new(std_dev)
                                .map_err(|e| invalid("guess.std_dev", e))?,
                        },
                    },
                    seed,
                )
            }
            Distribution::Uniform { min, max, seed } => {
                if !min.is_finite() || !max.is_finite() || max <= min || !(max - min).is_finite() {
                    return Err(invalid("guess.distribution", "invalid uniform bounds"));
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
impl TryFrom<&crate::config::Mp2Config> for InputMp2Config {
    type Error = ConversionError;

    fn try_from(value: &crate::config::Mp2Config) -> Result<Self, Self::Error> {
        Ok(Self {
            frozen_orbitals: value.frozen_orbitals.value,
            memory_limit: value.memory_limit.value.try_into()?,
        })
    }
}

impl From<&crate::config::IntegralConfig> for InputIntegralConfig {
    fn from(value: &crate::config::IntegralConfig) -> Self {
        Self {
            strategy: match value.strategy.value {
                crate::config::IntegralStrategy::Auto => {
                    rustiq_input::config::IntegralStrategy::Auto
                }
                crate::config::IntegralStrategy::Stored => {
                    rustiq_input::config::IntegralStrategy::Stored
                }
                crate::config::IntegralStrategy::Direct => {
                    rustiq_input::config::IntegralStrategy::Direct
                }
            },
            representation: match value.representation.value {
                crate::config::IntegralRepresentation::Conventional => {
                    rustiq_input::config::IntegralRepresentation::Conventional
                }
                crate::config::IntegralRepresentation::DensityFitting(_) => {
                    rustiq_input::config::IntegralRepresentation::DensityFitting
                }
            },
            auxiliary_basis: match &value.representation.value {
                crate::config::IntegralRepresentation::DensityFitting(config) => {
                    Some(config.auxiliary_basis.clone())
                }
                _ => None,
            },
            schwarz_threshold: value
                .schwarz_threshold
                .value
                .map_or(0.0, crate::config::PositiveFiniteF64::into_inner),
            memory_limit: export_memory_limit(value.memory_limit.value),
        }
    }
}
