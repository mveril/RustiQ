//! Convert resolved input records into scientific configuration.
use crate as rustiq_core;
pub use frontend::{parse_nickel, parse_nickel_file, parse_toml, parse_toml_file};
/// Runfile parsing, editable records, and checked serialization.
pub use rustiq_input as frontend;
use rustiq_input::resolved::{
    Distribution, Guess, HfMethod, ResolutionError, ResolvedCalculationConfig, ResolvedDiisConfig,
    ResolvedHfConfig, ResolvedIntegralConfig, ResolvedMoleculeConfig, ResolvedMp2Config,
    ResolvedOrthogonalizationConfig, Units,
};

fn invalid(field: &'static str, error: impl std::fmt::Display) -> ResolutionError {
    ResolutionError::InvalidValue {
        field,
        message: error.to_string(),
    }
}

impl crate::calculation::CalculationBuilder<'_> {
    /// Apply a frontend record to an existing builder.
    ///
    /// The requested basis label and scientific options replace the builder's
    /// current settings, including clearing MP2 when it is absent. The caller
    /// remains responsible for supplying the matching geometry and basis and
    /// choosing a cache policy. The existing cache is not changed.
    ///
    /// This accepts only validated frontend records and does not re-evaluate
    /// Nickel. Use [`Self::prepare`] to check compatibility with loaded resources.
    ///
    /// ```compile_fail
    /// use rustiq_core::{calculation::CalculationBuilder, input::frontend::{
    ///     resolved::ResolvedCalculationConfig, Editable,
    /// }};
    /// fn apply(builder: &mut CalculationBuilder<'_>, draft: &ResolvedCalculationConfig<Editable>) {
    ///     builder.input(draft).unwrap();
    /// }
    /// ```
    ///
    /// # Errors
    /// Returns a conversion error without modifying the builder if an option
    /// cannot be represented by the scientific core.
    pub fn input(
        &mut self,
        config: &ResolvedCalculationConfig,
    ) -> Result<&mut Self, ResolutionError> {
        let molecule = crate::config::MoleculeConfig::from(&config.molecule);
        let hf = crate::config::HfConfig::try_from(&config.method.hf)?;
        let integrals = crate::config::IntegralConfig::try_from(&config.integrals)?;
        let mp2 = config
            .method
            .mp2
            .as_ref()
            .map(crate::config::Mp2Config::try_from)
            .transpose()?;

        self.basis_label(&config.basis.name);
        self.molecule_config(molecule);
        self.hf(hf);
        self.integrals(integrals);
        self.mp2(mp2);
        Ok(self)
    }

    /// Apply a frontend record and return the configured builder.
    ///
    /// # Errors
    /// Returns an error if the scientific options cannot be converted.
    /// See [`Self::input`] for resource ownership and validation semantics.
    pub fn with_input(
        mut self,
        config: &ResolvedCalculationConfig,
    ) -> Result<Self, ResolutionError> {
        self.input(config)?;
        Ok(self)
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

impl From<&ResolvedMoleculeConfig> for crate::config::MoleculeConfig {
    fn from(value: &ResolvedMoleculeConfig) -> Self {
        Self {
            units: value.units.into(),
            charge: value.charge.into(),
            multiplicity: value.multiplicity.into(),
        }
    }
}

/// Convert the scientific molecular settings using an application-supplied geometry path.
///
/// # Errors
///
/// Returns an error if the path is empty or cannot be represented in a runfile.
pub fn molecule_record(
    config: &crate::config::MoleculeConfig,
    geometry: std::path::PathBuf,
) -> Result<ResolvedMoleculeConfig, ResolutionError> {
    let path = geometry
        .to_str()
        .ok_or_else(|| invalid("molecule.geometry", "expected a UTF-8 path"))?;
    rustiq_input::resolved::validate_geometry_path(path)
        .map_err(|error| invalid("molecule.geometry", error))?;
    Ok(ResolvedMoleculeConfig {
        geometry,
        units: config.units.into(),
        charge: config.charge.value,
        multiplicity: config.multiplicity.value,
    })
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
                    .map_err(|e| invalid("integrals.schwarz_threshold", e))?,
            )
        }
        .into();
        Ok(config)
    }
}

impl TryFrom<&ResolvedHfConfig> for crate::config::HfConfig {
    type Error = ResolutionError;

    fn try_from(hf: &ResolvedHfConfig) -> Result<Self, Self::Error> {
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
        }
    }
}

impl TryFrom<&ResolvedDiisConfig> for crate::config::DiisConfig {
    type Error = ResolutionError;

    fn try_from(value: &ResolvedDiisConfig) -> Result<Self, Self::Error> {
        Ok(Self {
            enabled: value.enabled,
            max_history: crate::config::DiisSize::try_new(value.max_history)
                .map_err(|error| invalid("diis.max_history", error))?
                .into(),
        })
    }
}

impl From<&crate::config::DiisConfig> for ResolvedDiisConfig {
    fn from(value: &crate::config::DiisConfig) -> Self {
        Self {
            enabled: value.enabled,
            max_history: value.max_history.value.into_inner(),
        }
    }
}

impl TryFrom<&ResolvedOrthogonalizationConfig> for crate::config::OrthogonalizationConfig {
    type Error = ResolutionError;

    fn try_from(value: &ResolvedOrthogonalizationConfig) -> Result<Self, Self::Error> {
        Ok(Self {
            linear_dependency_threshold: crate::config::NonNegativeFiniteF64::try_new(
                value.linear_dependency_threshold,
            )
            .map_err(|error| invalid("orthogonalization.linear_dependency_threshold", error))?
            .into(),
        })
    }
}

impl From<&crate::config::OrthogonalizationConfig> for ResolvedOrthogonalizationConfig {
    fn from(value: &crate::config::OrthogonalizationConfig) -> Self {
        Self {
            linear_dependency_threshold: value.linear_dependency_threshold.value.into_inner(),
        }
    }
}

impl TryFrom<&Guess> for crate::config::DensityGuessConfig {
    type Error = ResolutionError;

    fn try_from(guess: &Guess) -> Result<Self, Self::Error> {
        use crate::config::{GuessPerturbationConfig, RandomGuessConfig};
        let perturbation = |value: Option<&Distribution>| -> Result<_, ResolutionError> {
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
    type Error = ResolutionError;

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
    type Error = ResolutionError;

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

impl TryFrom<&crate::config::HfConfig> for ResolvedHfConfig {
    type Error = ResolutionError;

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
    type Error = ResolutionError;

    fn try_from(limit: rustiq_input::MemoryLimit) -> Result<Self, Self::Error> {
        limit
            .validate()
            .map_err(|error| invalid("mp2.memory_limit", error))?;
        Ok(match limit {
            rustiq_input::MemoryLimit::Auto => Self::Auto,
            rustiq_input::MemoryLimit::Fixed(size) => Self::Fixed(size),
        })
    }
}

impl TryFrom<crate::config::MemoryLimit> for rustiq_input::MemoryLimit {
    type Error = ResolutionError;

    fn try_from(limit: crate::config::MemoryLimit) -> Result<Self, Self::Error> {
        let limit = match limit {
            crate::config::MemoryLimit::Auto => Self::Auto,
            crate::config::MemoryLimit::Fixed(size) => Self::Fixed(size),
        };
        limit
            .validate()
            .map_err(|error| invalid("mp2.memory_limit", error))?;
        Ok(limit)
    }
}

impl TryFrom<&ResolvedMp2Config> for crate::config::Mp2Config {
    type Error = ResolutionError;

    fn try_from(value: &ResolvedMp2Config) -> Result<Self, Self::Error> {
        Ok(Self {
            frozen_orbitals: value.frozen_orbitals.into(),
            memory_limit: crate::config::MemoryLimit::try_from(value.memory_limit)?.into(),
        })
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
impl TryFrom<&crate::config::Mp2Config> for ResolvedMp2Config {
    type Error = ResolutionError;

    fn try_from(value: &crate::config::Mp2Config) -> Result<Self, Self::Error> {
        Ok(Self {
            frozen_orbitals: value.frozen_orbitals.value,
            memory_limit: value.memory_limit.value.try_into()?,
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
