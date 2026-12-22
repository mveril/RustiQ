use crate::{
    basis::{Basis, BasisFile, DensityFittingBasis},
    config::{
        DensityFittingConfig, HfConfig, IntegralConfig, IntegralRepresentation, IntegralStrategy,
        Located, MoleculeConfig, Mp2Config,
    },
    molecules::{Geometry, Units},
    persistence::EriCache,
};
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use std::time::Instant;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
use web_time::Instant;

#[cfg(feature = "input")]
use rustiq_input::config::{CalculationConfig, ConversionError};

use super::{
    CalculationError, CalculationEvent, CalculationExecution, CalculationExecutionError,
    CalculationRequest, CalculationResult, ExecutionContext, PreparedCalculation,
};

/// Configure a calculation from explicitly loaded inputs.
///
/// Setters return `&mut Self`; `with_*` variants consume and return the builder.
/// Preparation validates the molecular state and HF/MP2 combination, converts
/// coordinates to Bohr, and builds the basis at those coordinates. Neither the
/// input geometry nor the basis file is modified. Defaults describe a neutral
/// singlet in Bohr with automatic HF selection and no MP2.
///
/// ```no_run
/// use rustiq_core::{
///     basis::BasisFile,
///     calculation::{CalculationBuilder, CalculationExecution},
///     config::{HfConfig, MoleculeConfig, Mp2Config},
///     molecules::{Geometry, Units},
/// };
/// # fn example(geometry: &Geometry, basis_file: &BasisFile) -> Result<(), Box<dyn std::error::Error>> {
/// let mut molecule = MoleculeConfig::default();
/// molecule.units = Units::Angstrom;
/// let mut hf = HfConfig::default();
/// hf.diis.enabled = true;
/// let calculation = CalculationBuilder::new(geometry, basis_file)
///     .with_molecule_config(molecule)
///     .with_hf(hf)
///     .with_mp2(Mp2Config::default());
/// let prepared = calculation.prepare()?;
/// let result = prepared.execute()?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct CalculationBuilder<'a> {
    geometry: &'a Geometry,
    basis_file: &'a BasisFile,
    auxiliary_basis_file: Option<&'a BasisFile>,
    basis_label: Option<String>,
    molecule_config: MoleculeConfig,
    hf: HfConfig,
    integrals: IntegralConfig,
    mp2: Option<Mp2Config>,
    eri_cache: Option<EriCache>,
}

impl<'a> CalculationBuilder<'a> {
    #[must_use]
    pub fn new(geometry: &'a Geometry, basis_file: &'a BasisFile) -> Self {
        Self {
            geometry,
            basis_file,
            auxiliary_basis_file: None,
            basis_label: None,
            molecule_config: MoleculeConfig::default(),
            hf: HfConfig::default(),
            integrals: IntegralConfig::default(),
            mp2: None,
            eri_cache: None,
        }
    }

    #[must_use]
    pub fn get_geometry(&self) -> &Geometry {
        self.geometry
    }
    #[must_use]
    pub fn get_basis_file(&self) -> &BasisFile {
        self.basis_file
    }

    /// Set a portable requested basis label; the loaded basis remains authoritative.
    pub fn basis_label(&mut self, label: impl Into<String>) -> &mut Self {
        self.basis_label = Some(label.into());
        self
    }

    #[must_use]
    pub fn with_basis_label(mut self, label: impl Into<String>) -> Self {
        self.basis_label(label);
        self
    }
    #[must_use]
    pub fn get_molecule_config(&self) -> &MoleculeConfig {
        &self.molecule_config
    }
    #[must_use]
    pub fn get_hf(&self) -> &HfConfig {
        &self.hf
    }
    #[must_use]
    pub fn get_integrals(&self) -> &IntegralConfig {
        &self.integrals
    }

    #[must_use]
    pub fn get_mp2(&self) -> Option<&Mp2Config> {
        self.mp2.as_ref()
    }
    #[must_use]
    pub fn get_eri_cache(&self) -> Option<&EriCache> {
        self.eri_cache.as_ref()
    }

    pub fn molecule_config(&mut self, config: MoleculeConfig) -> &mut Self {
        self.molecule_config = config;
        self
    }

    #[must_use]
    pub fn with_molecule_config(mut self, config: MoleculeConfig) -> Self {
        self.molecule_config(config);
        self
    }

    /// Configure the mandatory HF stage.
    pub fn hf(&mut self, config: HfConfig) -> &mut Self {
        self.hf = config;
        self
    }

    #[must_use]
    pub fn with_hf(mut self, config: HfConfig) -> Self {
        self.hf(config);
        self
    }

    /// Replace the integral settings and clear any previously attached auxiliary file.
    ///
    /// For density fitting, attach the matching file with [`Self::density_fitting`]
    /// after setting the general options.
    pub fn integrals(&mut self, config: IntegralConfig) -> &mut Self {
        self.integrals = config;
        self.auxiliary_basis_file = None;
        self
    }

    #[must_use]
    pub fn with_integrals(mut self, config: IntegralConfig) -> Self {
        self.integrals(config);
        self
    }

    /// Select density fitting with a previously validated auxiliary basis.
    ///
    /// The auxiliary identifier comes from the file rather than a second
    /// name supplied by the caller.
    ///
    /// The integral strategy and memory settings are unchanged. Replacing the
    /// integral settings with [`Self::integrals`] clears the attached file.
    pub fn density_fitting(
        &mut self,
        auxiliary: impl Into<Located<DensityFittingBasis<'a>>>,
    ) -> &mut Self {
        let Located { value, span } = auxiliary.into();
        let config = DensityFittingConfig::new(value.id().as_str());
        self.integrals.representation = Located {
            value: IntegralRepresentation::DensityFitting(config),
            span,
        };
        self.auxiliary_basis_file = Some(value.file());
        self
    }

    /// Consuming counterpart to [`Self::density_fitting`].
    ///
    /// There is no standalone auxiliary-basis setter:
    ///
    /// ```compile_fail,E0599
    /// use rustiq_core::{basis::BasisFile, calculation::CalculationBuilder};
    /// fn attach<'a>(builder: &mut CalculationBuilder<'a>, file: &'a BasisFile) {
    ///     builder.auxiliary_basis_file(file);
    /// }
    /// ```
    #[must_use]
    pub fn with_density_fitting(
        mut self,
        auxiliary: impl Into<Located<DensityFittingBasis<'a>>>,
    ) -> Self {
        self.density_fitting(auxiliary);
        self
    }

    /// Return to conventional integrals and detach the auxiliary basis.
    ///
    /// The integral strategy, memory limit, and screening threshold are unchanged.
    /// This does not affect a previously prepared calculation.
    pub fn clear_density_fitting(&mut self) -> &mut Self {
        self.integrals.representation = IntegralRepresentation::Conventional.into();
        self.auxiliary_basis_file = None;
        self
    }

    /// Configure MP2, or pass `None` to disable it.
    pub fn mp2(&mut self, config: impl Into<Option<Mp2Config>>) -> &mut Self {
        self.mp2 = config.into();
        self
    }

    /// Disable MP2 by clearing its configuration.
    pub fn clear_mp2(&mut self) -> &mut Self {
        self.mp2 = None;
        self
    }

    #[must_use]
    pub fn with_mp2(mut self, config: impl Into<Option<Mp2Config>>) -> Self {
        self.mp2(config);
        self
    }

    /// Use an explicitly located cache for deterministic AO ERIs.
    pub fn eri_cache(&mut self, cache: impl Into<Option<EriCache>>) -> &mut Self {
        self.eri_cache = cache.into();
        self
    }

    #[must_use]
    pub fn with_eri_cache(mut self, cache: impl Into<Option<EriCache>>) -> Self {
        self.eri_cache(cache);
        self
    }
}

impl CalculationBuilder<'_> {
    /// Prepare reusable scientific inputs without executing HF or MP2.
    ///
    /// # Errors
    ///
    /// Returns an error if the molecule, HF method, basis, or scientific setup is invalid.
    pub fn prepare(&self) -> Result<PreparedCalculation, CalculationError> {
        self.prepare_with_context(ExecutionContext::default())
    }

    /// Prepares reusable scientific inputs while reporting setup events.
    ///
    /// # Errors
    ///
    /// Returns an error if the molecule, HF method, basis, or scientific setup is invalid.
    #[deprecated(
        since = "0.1.0-beta.3",
        note = "Use prepare_with_context with an ExecutionContext instead. \
                Scheduled for removal in 0.1.0-beta.4."
    )]
    pub fn prepare_with_events(
        &self,
        events: impl FnMut(CalculationEvent<'_>),
    ) -> Result<PreparedCalculation, CalculationError> {
        self.prepare_with_context(ExecutionContext::builder().with_event(events).build())
    }

    /// Prepares scientific inputs, checking for cancellation around basis construction.
    ///
    /// # Errors
    /// Returns an error if preparation fails or cancellation is acknowledged.
    pub fn prepare_with_context(
        &self,
        mut context: ExecutionContext<'_, impl FnMut(CalculationEvent<'_>)>,
    ) -> Result<PreparedCalculation, CalculationError> {
        let (token, events) = context.split();
        token.check()?;
        let auxiliary_basis_file = match (
            &self.integrals.representation.value,
            self.auxiliary_basis_file,
        ) {
            (IntegralRepresentation::Conventional, None) => None,
            (IntegralRepresentation::Conventional, Some(_)) => {
                return Err(CalculationError::UnexpectedAuxiliaryBasis);
            }
            (IntegralRepresentation::DensityFitting(config), file) => {
                if self.integrals.strategy.value == IntegralStrategy::Direct {
                    return Err(CalculationError::UnsupportedIntegralStrategy {
                        span: self.integrals.strategy.span,
                    });
                }
                if config.auxiliary_basis.trim().is_empty() {
                    return Err(CalculationError::InvalidAuxiliaryBasisName);
                }
                Some(file.ok_or(CalculationError::MissingAuxiliaryBasis)?)
            }
        };
        let request = self.normalized_request();
        let mut requested_geometry = self.geometry.clone();
        requested_geometry.comment.clear();
        let mut molecule = self.molecule_config.build(requested_geometry.clone())?;
        molecule.convert_to(Units::Bohr);
        let method = self.hf.resolve_method(&molecule)?;
        let mut execution_hf = self.hf.clone();
        resolve_random_seeds(&mut execution_hf);
        let hf = (execution_hf, method);
        events(CalculationEvent::BasisStarted);
        token.check()?;
        let start = Instant::now();
        let basis = Basis::try_load(self.basis_file, &molecule)?;
        events(CalculationEvent::BasisReady {
            basis: &basis,
            elapsed: start.elapsed(),
        });
        token.check()?;
        let auxiliary_basis = auxiliary_basis_file
            .map(|file| Basis::try_load(file, &molecule).map(Into::into))
            .transpose()?;
        Ok(PreparedCalculation {
            auxiliary_basis,
            request,
            molecule,
            basis: basis.into(),
            basis_name: self.basis_file.name().to_owned(),
            hf,
            integrals: self.integrals.clone(),
            mp2: self.mp2,
            eri_cache: self.eri_cache.clone(),
            source: super::artifact_reuse::CalculationSource::Configuration,
        })
    }

    fn normalized_request(&self) -> CalculationRequest {
        let mut geometry = self.geometry.clone();
        geometry.comment.clear();
        CalculationRequest {
            geometry,
            molecule: MoleculeConfig {
                units: self.molecule_config.units,
                charge: self.molecule_config.charge.value.into(),
                multiplicity: self.molecule_config.multiplicity.value.into(),
            },
            basis_name: self
                .basis_label
                .clone()
                .unwrap_or_else(|| self.basis_file.name().to_owned()),
            hf: normalized_hf_config(&self.hf),
            integrals: normalized_integral_config(&self.integrals),
            mp2: self.mp2.map(|config| Mp2Config {
                frozen_orbitals: config.frozen_orbitals.value.into(),
                memory_limit: config.memory_limit.value.into(),
            }),
        }
    }
}

pub(super) fn normalized_integral_config(config: &IntegralConfig) -> IntegralConfig {
    IntegralConfig {
        representation: config.representation.value.clone().into(),
        strategy: config.strategy.value.into(),
        schwarz_threshold: config.schwarz_threshold.value.into(),
        memory_limit: config.memory_limit.value.into(),
    }
}

fn resolve_random_seeds(config: &mut HfConfig) {
    let guess = &mut config.guess.value;
    match guess {
        crate::config::DensityGuessConfig::Random { config } => {
            resolve_seed(&mut config.random.seed);
        }
        crate::config::DensityGuessConfig::CoreHamiltonian { perturbation }
        | crate::config::DensityGuessConfig::OneElectron { perturbation } => {
            if let Some(perturbation) = perturbation {
                resolve_seed(&mut perturbation.random.seed);
            }
        }
        crate::config::DensityGuessConfig::Zero => {}
    }
}

fn resolve_seed(seed: &mut Option<u64>) {
    if seed.is_none() {
        *seed = Some(rand::random());
    }
}

pub(super) fn normalized_hf_config(config: &HfConfig) -> HfConfig {
    HfConfig {
        method: config.method.value.into(),
        max_iterations: config.max_iterations,
        convergence_threshold: config.convergence_threshold,
        guess: config.guess.value.into(),
        diis: crate::config::DiisConfig {
            enabled: config.diis.enabled,
            max_history: config.diis.max_history.value.into(),
        },
        orthogonalization: crate::config::OrthogonalizationConfig {
            linear_dependency_threshold: config
                .orthogonalization
                .linear_dependency_threshold
                .value
                .into(),
        },
    }
}

impl CalculationExecution for CalculationBuilder<'_> {
    fn execute_with_context(
        &self,
        mut context: ExecutionContext<'_, impl FnMut(CalculationEvent<'_>)>,
    ) -> Result<CalculationResult, CalculationExecutionError> {
        let progress = context.reports_progress();
        let (token, events) = context.split();
        self.prepare_with_context(
            ExecutionContext::builder()
                .with_token(token)
                .with_event(&mut *events)
                .build(),
        )?
        .execute_with_context(
            ExecutionContext::builder()
                .with_token(token)
                .with_event(events)
                .with_progress(progress)
                .build(),
        )
    }
}

#[cfg(feature = "input")]
impl CalculationBuilder<'_> {
    /// Apply a validated runfile record to an existing builder.
    ///
    /// Available with the `input` feature. Use [`Self::with_input`] to apply
    /// a record while consuming the builder instead.
    ///
    /// The requested basis label and scientific options replace the builder's
    /// current settings, including clearing MP2 when it is absent. The caller
    /// remains responsible for supplying the matching geometry and basis and
    /// choosing a cache policy. The existing cache is not changed. Applying the
    /// record clears any previously attached auxiliary file. If the record
    /// requests density fitting, attach its auxiliary basis using
    /// [`Self::density_fitting`] after this call.
    ///
    /// This accepts only validated frontend records and does not re-evaluate
    /// Nickel. Use [`Self::prepare`] to check compatibility with loaded resources.
    ///
    /// ```compile_fail
    /// use rustiq_core::{calculation::CalculationBuilder, input::{
    ///     config::CalculationConfig, Editable,
    /// }};
    /// fn apply(builder: &mut CalculationBuilder<'_>, draft: &CalculationConfig<Editable>) {
    ///     builder.input(draft).unwrap();
    /// }
    /// ```
    ///
    /// # Errors
    /// Returns a conversion error without modifying the builder if an option
    /// cannot be represented by the scientific core.
    pub fn input(&mut self, config: &CalculationConfig) -> Result<&mut Self, ConversionError> {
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

    /// Apply a validated runfile record and return the configured builder.
    ///
    /// Available with the `input` feature. This is the consuming counterpart
    /// of [`Self::input`], suitable for chaining builder methods.
    ///
    /// The caller loads the geometry and basis independently of the runfile.
    /// The record supplies scientific options, but does not choose the
    /// builder's cache policy or trigger execution.
    ///
    /// ```no_run
    /// use rustiq_core::{
    ///     basis::BasisFile,
    ///     calculation::CalculationBuilder,
    ///     input::Input,
    ///     molecules::Geometry,
    /// };
    ///
    /// fn prepare(
    ///     source: &str,
    ///     geometry: &Geometry,
    ///     basis: &BasisFile,
    /// ) -> Result<(), Box<dyn std::error::Error>> {
    ///     let input: Input = source.parse()?;
    ///     let prepared = CalculationBuilder::new(geometry, basis)
    ///         .with_input(input.single_calculation()?)?
    ///         .prepare()?;
    ///     // Use the prepared calculation or execute it later.
    ///     let _ = prepared;
    ///     Ok(())
    /// }
    /// ```
    ///
    /// # Errors
    /// Returns an error if the scientific options cannot be converted.
    /// See [`Self::input`] for resource ownership and validation semantics.
    pub fn with_input(mut self, config: &CalculationConfig) -> Result<Self, ConversionError> {
        self.input(config)?;
        Ok(self)
    }
}
