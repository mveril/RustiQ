use super::{
    AnyHfSolution, CalculationError, CalculationEvent, CalculationExecution,
    CalculationExecutionError, CalculationResult, ExecutionContext, HfCalculation, HfOutcome,
    HfSetupError,
};
use crate::eri::{CompactEri, EriError};
use crate::hf::scf_result::ScfOutcome;
use crate::{
    basis::Basis,
    config::{
        validated::{DiisSize, NonNegativeFiniteF64, PositiveFiniteF64},
        DiisConfig, HfConfig, HfMethod, IntegralConfig, IntegralStrategy, MemoryLimit, Mp2Config,
        OrthogonalizationConfig, ResolvedHfMethod,
    },
    molecules::{Atom, Geometry, Molecule, Units},
    persistence::{AoEriArtifact, ArtifactError, EriCache, NpyError, PortableError, RustiQData},
};
use mendeleev::Element;
use std::{
    cell::RefCell,
    num::{NonZeroU8, NonZeroUsize},
};

use super::artifact_reuse::{ArtifactReuse, CalculationSource};
use super::CalculationRequest;

/// A validated molecule in Bohr and its basis, prepared from configuration or
/// restored from portable scientific data through the same execution interface.
///
/// Each execution starts fresh HF state and uses the same immutable inputs.
/// Available compatible typed artifacts are reused automatically when a source is attached.
/// This avoids self-referential SCF storage and allows reuse of the basis.
pub struct PreparedCalculation {
    pub(super) request: CalculationRequest,
    pub(super) molecule: Molecule,
    pub(super) basis: std::sync::Arc<Basis>,
    pub(super) basis_name: String,
    pub(super) hf: (HfConfig, ResolvedHfMethod),
    pub(super) integrals: IntegralConfig,
    pub(super) auxiliary_basis: Option<std::sync::Arc<Basis>>,
    pub(super) mp2: Option<Mp2Config>,
    pub(super) eri_cache: Option<EriCache>,
    pub(super) source: CalculationSource,
}

impl PreparedCalculation {
    pub(crate) fn from_portable_context(
        request: CalculationRequest,
        context: &crate::persistence::CalculationContext,
    ) -> Self {
        let atoms = context
            .atoms()
            .map(|(atomic_number, position)| {
                let element = &Element::list()[usize::try_from(atomic_number - 1)
                    .expect("validated portable context uses a positive atomic number")];
                Atom::new(
                    *element,
                    nalgebra::Point3::new(position[0], position[1], position[2]),
                )
            })
            .collect();
        let geometry = Geometry::new("Restored from RustiQ data".into(), atoms);
        let molecule = Molecule::try_new(
            geometry,
            Units::Bohr,
            context.charge(),
            NonZeroU8::new(context.multiplicity()).expect("validated multiplicity is nonzero"),
        )
        .expect("validated portable context has a valid molecular state");
        let (basis, auxiliary_basis) = match context.density_fitting_bases() {
            Some((basis, auxiliary)) => (basis, Some(auxiliary.into())),
            None => (Basis::from_calculation_context(context), None),
        };

        let diis_size = context
            .diis_size()
            .map(|size| DiisSize::try_new(size).expect("validated DIIS size is valid"));
        let hf = HfConfig {
            method: match context.hf_method() {
                ResolvedHfMethod::Rhf => HfMethod::Rhf,
                ResolvedHfMethod::Uhf => HfMethod::Uhf,
            }
            .into(),
            max_iterations: NonZeroUsize::new(context.max_iterations())
                .expect("validated iteration count is nonzero"),
            convergence_threshold: PositiveFiniteF64::try_new(context.convergence_threshold())
                .expect("validated convergence threshold is positive and finite"),
            guess: context.density_guess().into(),
            diis: DiisConfig {
                enabled: diis_size.is_some(),
                max_history: diis_size
                    .unwrap_or_else(|| DiisSize::try_new(6).expect("default DIIS size is valid"))
                    .into(),
            },
            orthogonalization: OrthogonalizationConfig {
                linear_dependency_threshold: NonNegativeFiniteF64::try_new(
                    context.linear_dependency_threshold(),
                )
                .expect("validated linear dependency threshold is finite and nonnegative")
                .into(),
            },
        };
        let integrals = IntegralConfig {
            representation: request.integrals().representation.clone(),
            strategy: request.integrals().strategy,
            memory_limit: request.integrals().memory_limit,
            schwarz_threshold: context
                .eri_schwarz_threshold()
                .map(|threshold| {
                    PositiveFiniteF64::try_new(threshold)
                        .expect("validated ERI threshold is positive and finite")
                })
                .into(),
        };

        Self {
            basis_name: request.basis_name().to_owned(),
            mp2: request.mp2().copied(),
            request,
            molecule,
            basis: basis.into(),
            hf: (hf, context.hf_method()),
            integrals,
            auxiliary_basis,
            eri_cache: None,
            source: CalculationSource::Configuration,
        }
    }

    /// Supplies a read-only source of reusable typed scientific artifacts.
    /// Normal execution checks compatibility per artifact, then uses the enabled
    /// local cache or computes missing/incompatible values. Corrupt required
    /// payloads are errors. Execution does not stage newly computed values; repeated
    /// calls use the explicitly enabled ERI cache or recompute missing values.
    ///
    /// # Errors
    ///
    /// Currently always returns `Ok`. Artifact validation errors are reported during execution.
    pub fn with_reuse_data(mut self, data: RustiQData) -> Result<Self, PortableError> {
        self.source = CalculationSource::Portable(Box::new(ArtifactReuse::new(data)));
        Ok(self)
    }

    /// Overrides the integral memory budget without changing the scientific inputs.
    ///
    /// Useful when replaying a portable request on a machine with different resources.
    /// The new policy applies to subsequent computation and artifact loading.
    #[must_use]
    pub fn with_eri_memory_limit(mut self, limit: crate::config::MemoryLimit) -> Self {
        self.integrals.memory_limit = limit.into();
        self.request.integrals.memory_limit = limit.into();
        self
    }

    /// Returns the normalized inputs as requested before scientific resolution.
    #[must_use]
    pub fn request(&self) -> &CalculationRequest {
        &self.request
    }

    #[must_use]
    pub fn get_molecule(&self) -> &Molecule {
        &self.molecule
    }

    pub(crate) fn shared_basis(&self) -> std::sync::Arc<Basis> {
        self.basis.clone()
    }

    #[must_use]
    pub fn get_basis(&self) -> &Basis {
        &self.basis
    }

    pub(crate) fn get_auxiliary_basis(&self) -> Option<&Basis> {
        self.auxiliary_basis.as_deref()
    }

    #[must_use]
    pub fn hf_method(&self) -> ResolvedHfMethod {
        self.hf.1
    }

    /// Human-readable label of the loaded basis; this is not its scientific identity.
    /// The resolved basis contents exposed by `get_basis()` are authoritative. Replaying
    /// canonical TOML that uses this label assumes a compatible basis store.
    #[must_use]
    pub fn basis_name(&self) -> &str {
        &self.basis_name
    }

    /// Resolved HF presentation options with an explicit method and no frontend source spans.
    /// Random seeds resolved during preparation are retained here.
    #[must_use]
    pub fn hf_config(&self) -> HfConfig {
        let mut config = super::builder::normalized_hf_config(&self.hf.0);
        config.method.value = match self.hf.1 {
            ResolvedHfMethod::Rhf => crate::config::HfMethod::Rhf,
            ResolvedHfMethod::Uhf => crate::config::HfMethod::Uhf,
        };
        config
    }

    #[must_use]
    pub fn integral_config(&self) -> IntegralConfig {
        super::builder::normalized_integral_config(&self.integrals)
    }

    /// MP2 options without frontend source spans; automatic memory resolves at execution.
    #[must_use]
    pub fn mp2_config(&self) -> Option<&Mp2Config> {
        self.request.mp2()
    }
}

impl PreparedCalculation {
    /// Run only HF, retaining orbitals and integrals for subsequent MP2.
    ///
    /// # Errors
    ///
    /// Returns an error if HF setup fails or a non-finite numerical value is encountered.
    pub fn run_hf(&self) -> Result<HfOutcome, CalculationExecutionError> {
        self.run_hf_with_context(ExecutionContext::default())
    }

    /// Runs HF while reporting setup, iteration, and completion events.
    ///
    /// # Errors
    ///
    /// Returns an error if HF setup fails or a non-finite numerical value is encountered.
    #[deprecated(
        since = "0.1.0-beta.3",
        note = "Use run_hf_with_context with an ExecutionContext instead. \
                Scheduled for removal in 0.1.0-beta.4."
    )]
    pub fn run_hf_with_events(
        &self,
        events: impl FnMut(CalculationEvent<'_>),
    ) -> Result<HfOutcome, CalculationExecutionError> {
        self.run_hf_with_context(ExecutionContext::builder().with_event(events).build())
    }

    /// Runs HF with progress notifications and a cooperative cancellation flag.
    ///
    /// # Errors
    /// Returns an error when setup or execution fails or cancellation is acknowledged.
    pub fn run_hf_with_context(
        &self,
        mut context: ExecutionContext<'_, impl FnMut(CalculationEvent<'_>)>,
    ) -> Result<HfOutcome, CalculationExecutionError> {
        let progress = context.reports_progress();
        let (token, events) = context.split();
        self.run_hf_from_eri(None, &self.integrals, events, token, progress)
    }

    /// Runs HF with an owned AO ERI, bypassing integral computation and the ERI cache.
    ///
    /// # Errors
    ///
    /// Returns an error if the supplied ERI is incompatible or HF preparation or execution fails.
    pub fn run_hf_with_eri(&self, eri: CompactEri) -> Result<HfOutcome, CalculationExecutionError> {
        self.run_hf_with_eri_and_context(eri, ExecutionContext::default())
    }

    /// Runs HF with supplied AO ERIs and runtime controls.
    ///
    /// # Errors
    /// Returns an error for incompatible ERIs, execution failure, or cancellation.
    pub fn run_hf_with_eri_and_context(
        &self,
        eri: CompactEri,
        mut context: ExecutionContext<'_, impl FnMut(CalculationEvent<'_>)>,
    ) -> Result<HfOutcome, CalculationExecutionError> {
        let progress = context.reports_progress();
        let (token, events) = context.split();
        self.run_hf_from_eri(Some(eri), &self.integrals, events, token, progress)
    }

    fn run_hf_from_eri(
        &self,
        eri: Option<CompactEri>,
        integrals: &IntegralConfig,
        events: impl FnMut(CalculationEvent<'_>),
        token: crate::cancellation::CancellationToken<'_>,
        progress: bool,
    ) -> Result<HfOutcome, CalculationExecutionError> {
        token.check().map_err(CalculationError::from)?;
        let events = RefCell::new(events);
        let (config, method) = &self.hf;
        events.borrow_mut()(CalculationEvent::HfStarted {
            method: *method,
            config,
        });
        token.check().map_err(CalculationError::from)?;
        let mut integrals = integrals.clone();
        let eri = match (eri, &self.source) {
            (Some(eri), _) => Some(eri),
            (None, CalculationSource::Portable(reuse)) if integrals.allows_stored_ao_eri() => {
                let budget = integrals.memory_limit.value.resolve().map_err(|error| {
                    CalculationError::HfSetup {
                        method: *method,
                        error: HfSetupError::ElectronRepulsion(error.into()),
                        span: integrals.memory_limit.span,
                    }
                })?;
                let fixed_limit = MemoryLimit::Fixed(budget);
                integrals.memory_limit.value = fixed_limit;
                match reuse.resolve::<AoEriArtifact>(self, |data| {
                    data.read_eri_with_memory_limit(fixed_limit).map(Some)
                }) {
                    Ok((eri, decision)) => {
                        events.borrow_mut()(CalculationEvent::ArtifactReuse(decision));
                        eri
                    }
                    Err(ArtifactError::Npy(NpyError::EriMemoryLimit(
                        EriError::MemoryBudgetExceeded { .. },
                    ))) if cfg!(feature = "direct-scf")
                        && integrals.strategy.value == IntegralStrategy::Auto =>
                    {
                        // The compatible archived ERIs do not fit. Use the same
                        // resolved budget for direct admission instead of loading
                        // them or retrying the stored path.
                        integrals.strategy.value = IntegralStrategy::Direct;
                        None
                    }
                    Err(error) => return Err(CalculationError::from(error).into()),
                }
            }
            (None, _) => None,
        };
        token.check().map_err(CalculationError::from)?;
        let mut report_eri =
            |progress| events.borrow_mut()(CalculationEvent::EriProgress(progress));
        #[cfg(feature = "bench")]
        let setup = crate::bench_stage::Stage::new("hf_setup");
        let mut calculation = HfCalculation::new_with_progress_and_cache(
            &self.molecule,
            &self.basis,
            self.auxiliary_basis.as_deref(),
            config,
            &integrals,
            if eri.is_some() {
                None
            } else {
                self.eri_cache.as_ref()
            },
            eri,
            |step| events.borrow_mut()(CalculationEvent::ScfSetup(step)),
            |event| events.borrow_mut()(CalculationEvent::EriCache(event)),
            progress.then_some(&mut report_eri as &mut dyn FnMut(_)),
            token,
        )?;
        token.check().map_err(CalculationError::from)?;
        #[cfg(feature = "bench")]
        drop(setup);
        #[cfg(feature = "bench")]
        let scf = crate::bench_stage::Stage::new("hf_scf");
        let outcome = calculation.run_with_iterations_cancellable(
            |iteration| {
                events.borrow_mut()(CalculationEvent::ScfIteration(iteration));
            },
            token,
        )?;
        token.check().map_err(CalculationError::from)?;
        #[cfg(feature = "bench")]
        drop(scf);
        // Scientific execution remains available even for inputs outside portable V1.
        // Artifact conversion explicitly rejects a solution with no portable identity.
        let identity = crate::persistence::calculation::Snapshot::from_calculation(self)
            .ok()
            .and_then(|snapshot| snapshot.hf_identity().ok());
        let hf = match outcome {
            ScfOutcome::Converged(scf) => HfOutcome::Converged(AnyHfSolution::from_state(
                scf,
                calculation.state,
                (identity, self.basis.clone()),
            )),
            ScfOutcome::Unconverged(scf) => HfOutcome::Unconverged(AnyHfSolution::from_state(
                scf,
                calculation.state,
                (identity, self.basis.clone()),
            )),
        };
        token.check().map_err(CalculationError::from)?;
        events.borrow_mut()(CalculationEvent::HfCompleted(&hf));
        Ok(hf)
    }
}

impl PreparedCalculation {
    /// Executes HF and optional MP2 using the supplied AO ERI without copying it.
    ///
    /// # Errors
    ///
    /// Returns an error if supplied ERIs are incompatible or HF/MP2 execution fails.
    pub fn execute_with_eri(
        &self,
        eri: CompactEri,
    ) -> Result<CalculationResult, CalculationExecutionError> {
        self.execute_with_eri_and_context(eri, ExecutionContext::default())
    }

    /// Executes HF and optional MP2 with supplied AO ERIs and runtime controls.
    ///
    /// # Errors
    /// Returns an error for incompatible ERIs, execution failure, or cancellation.
    pub fn execute_with_eri_and_context(
        &self,
        eri: CompactEri,
        mut context: ExecutionContext<'_, impl FnMut(CalculationEvent<'_>)>,
    ) -> Result<CalculationResult, CalculationExecutionError> {
        let progress = context.reports_progress();
        let (token, events) = context.split();
        self.execute_from_eri(Some(eri), events, token, progress)
    }

    fn execute_from_eri(
        &self,
        eri: Option<CompactEri>,
        mut events: impl FnMut(CalculationEvent<'_>),
        token: crate::cancellation::CancellationToken<'_>,
        progress: bool,
    ) -> Result<CalculationResult, CalculationExecutionError> {
        let hf = self.run_hf_from_eri(eri, &self.integrals, &mut events, token, progress)?;
        let mp2 = self
            .mp2
            .as_ref()
            .map(|config| {
                token
                    .check()
                    .map_err(|error| hf.clone().execution_error(error.into()))?;
                let converged = hf.as_converged().ok_or_else(|| {
                    hf.clone()
                        .execution_error(CalculationError::HfNotConverged {
                            iterations: hf.summary().scf.iterations,
                        })
                })?;
                let context = ExecutionContext::builder()
                    .with_token(token)
                    .with_event(&mut events)
                    .build();
                match converged {
                    AnyHfSolution::Restricted(hf) => hf.mp2_with_context(*config, context),
                    AnyHfSolution::Unrestricted(hf) => hf.mp2_with_context(*config, context),
                }
            })
            .transpose()?;
        // The last stage's completion event commits its result. Cancellation
        // requested by that callback applies only to subsequent work.
        let result = CalculationResult { hf, mp2 };
        events(CalculationEvent::CalculationCompleted(&result));
        Ok(result)
    }
}

impl CalculationExecution for PreparedCalculation {
    fn execute_with_context(
        &self,
        mut context: ExecutionContext<'_, impl FnMut(CalculationEvent<'_>)>,
    ) -> Result<CalculationResult, CalculationExecutionError> {
        let progress = context.reports_progress();
        let (token, events) = context.split();
        self.execute_from_eri(None, events, token, progress)
    }
}

#[cfg(test)]
mod percentage_budget_tests {
    use super::*;
    use crate::{
        calculation::CalculationBuilder,
        config::{MemoryDiscoveryError, MemoryPercentage},
        mp2::Mp2Error,
        resources::{TestMemory, TEST_AVAILABLE_MEMORY},
        test_utils::{load_minimal_basis_file, load_sample_geometry_in_bohr},
    };

    #[cfg(feature = "experimental-stored-integral")]
    #[cfg_attr(
        target_family = "wasm",
        ignore = "Preparation uses native resources or timing (#332)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn percentage_budget_admits_direct_but_not_stored_workspace() {
        let geometry = load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let basis = load_minimal_basis_file();
        let percentage = MemoryLimit::Percentage(MemoryPercentage::new(50).unwrap());
        let prepare = |strategy: IntegralStrategy| {
            CalculationBuilder::new(&geometry, &basis)
                .with_integrals(IntegralConfig {
                    strategy: strategy.into(),
                    memory_limit: percentage.into(),
                    ..IntegralConfig::default()
                })
                .prepare()
                .unwrap()
        };
        let stored = prepare(IntegralStrategy::Stored);
        let payload = CompactEri::checked_storage_len(stored.basis.nbasis()).unwrap() as u64
            * std::mem::size_of::<f64>() as u64;
        let Err(EriError::StoredBackendMemoryBudgetExceeded { required, .. }) =
            crate::eri::StoredEriPlan::admit(&stored.basis, payload)
        else {
            panic!("the packed payload alone must not admit experimental Stored");
        };
        // One byte short of Stored's minimum, but enough for Direct's workspace.
        let budget = u64::try_from(required).unwrap() - 1;
        assert!(budget >= payload);
        let auto = prepare(IntegralStrategy::Auto);
        let available = budget.checked_mul(2).unwrap();
        let (stored_result, auto_result) = TEST_AVAILABLE_MEMORY.with(|memory| {
            let previous = memory.replace(TestMemory::Available(available));
            let results = (stored.run_hf(), auto.run_hf());
            memory.set(previous);
            results
        });

        let assert_workspace_error = |result: Result<HfOutcome, CalculationExecutionError>| {
            let Err(error) = result else {
                panic!("Stored must reject a budget below its workspace requirement");
            };
            assert!(matches!(
                error.cause(),
                CalculationError::HfSetup {
                    error: HfSetupError::ElectronRepulsion(
                        EriError::StoredBackendMemoryBudgetExceeded {
                            required: actual_required,
                            payload: actual_payload,
                            limit,
                        },
                    ),
                    ..
                } if *actual_required == required && *actual_payload == payload && *limit == budget
            ));
        };
        assert_workspace_error(stored_result);

        #[cfg(feature = "direct-scf")]
        {
            let hf = auto_result.unwrap().into_converged().unwrap();
            assert!(hf.ao_eri().is_none());
        }
        #[cfg(not(feature = "direct-scf"))]
        assert_workspace_error(auto_result);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Preparation uses native resources or timing (#332)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn percentage_budgets_are_used_by_hf_and_mp2() {
        let geometry = load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let basis = load_minimal_basis_file();
        let percentage = MemoryLimit::Percentage(MemoryPercentage::new(50).unwrap());
        let prepared = CalculationBuilder::new(&geometry, &basis)
            .with_integrals(IntegralConfig {
                strategy: IntegralStrategy::Stored.into(),
                memory_limit: percentage.into(),
                ..IntegralConfig::default()
            })
            .prepare()
            .unwrap();

        TEST_AVAILABLE_MEMORY.set(TestMemory::Unavailable);
        let Err(error) = prepared.run_hf() else {
            panic!("HF must report failed percentage discovery");
        };
        assert!(matches!(
            error.cause(),
            CalculationError::HfSetup {
                error: HfSetupError::ElectronRepulsion(EriError::MemoryDiscovery(
                    MemoryDiscoveryError { percentage: 50 }
                )),
                ..
            }
        ));

        let required = CompactEri::checked_storage_len(prepared.basis.nbasis()).unwrap() as u64
            * std::mem::size_of::<f64>() as u64;
        TEST_AVAILABLE_MEMORY.set(TestMemory::Available(required * 2 - 1));
        let Err(error) = prepared.run_hf() else {
            panic!("HF must enforce the resolved byte budget");
        };
        assert!(matches!(
            error.cause(),
            CalculationError::HfSetup {
                error: HfSetupError::ElectronRepulsion(EriError::MemoryBudgetExceeded { limit, .. }),
                ..
            } if *limit == required - 1
        ));

        TEST_AVAILABLE_MEMORY.set(TestMemory::Available(8 * 1024 * 1024 * 1024));
        let hf = prepared.run_hf().unwrap().into_converged().unwrap();
        let hf = hf.as_restricted().unwrap();
        let mp2 = Mp2Config {
            memory_limit: percentage.into(),
            ..Mp2Config::default()
        };
        TEST_AVAILABLE_MEMORY.set(TestMemory::Unavailable);
        let error = hf.mp2(mp2).unwrap_err();
        assert!(matches!(
            error.cause(),
            CalculationError::Mp2 {
                error: Mp2Error::MemoryDiscovery(MemoryDiscoveryError { percentage: 50 }),
                ..
            }
        ));
        assert!(error.hf().is_some());

        TEST_AVAILABLE_MEMORY.set(TestMemory::Available(2));
        let error = hf.mp2(mp2).unwrap_err();
        let CalculationError::Mp2 {
            error:
                Mp2Error::InsufficientMemory {
                    required,
                    budget: 1,
                },
            ..
        } = error.cause()
        else {
            panic!("MP2 must enforce the resolved byte budget: {error}");
        };
        TEST_AVAILABLE_MEMORY.set(TestMemory::Available(required * 2));
        assert!(hf.mp2(mp2).is_ok());
        TEST_AVAILABLE_MEMORY.set(TestMemory::System);
    }
}

#[cfg(all(test, feature = "direct-scf"))]
mod tests {
    use super::*;
    use crate::{
        basis::BasisFile, calculation::CalculationBuilder, hf::numerical_error::NumericalError,
    };

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Preparation uses native resources or timing (#332)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn auto_with_mp2_checks_direct_hf_budget() {
        let geometry = Geometry::from_source("h2.xyz", "2\nH2\nH 0 0 0\nH 1.4 0 0\n").unwrap();
        let basis = BasisFile::from_reader(
            &include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/data/sto-3g.json"
            ))[..],
        )
        .unwrap();
        let prepared = CalculationBuilder::new(&geometry, &basis)
            .with_integrals(IntegralConfig {
                strategy: IntegralStrategy::Auto.into(),
                memory_limit: MemoryLimit::Fixed(bytesize::ByteSize::b(1)).into(),
                ..IntegralConfig::default()
            })
            .with_mp2(Mp2Config::default())
            .prepare()
            .unwrap();
        let Err(error) = prepared.execute() else {
            panic!("The budget must be insufficient for direct HF");
        };
        assert!(matches!(
            error.cause(),
            CalculationError::HfSetup {
                error: HfSetupError::Numerical(NumericalError::DirectMemoryBudget {
                    budget: 1,
                    ..
                }),
                ..
            }
        ));
        assert!(error.hf().is_none());
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Preparation uses native resources or timing (#332)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn auto_checks_portable_eri_payload_before_backend_admission() {
        let geometry = Geometry::from_source("h2.xyz", "2\nH2\nH 0 0 0\nH 1.4 0 0\n").unwrap();
        let basis = BasisFile::from_reader(
            &include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/data/sto-3g.json"
            ))[..],
        )
        .unwrap();
        let prepared = CalculationBuilder::new(&geometry, &basis)
            .prepare()
            .unwrap();
        let eri = CompactEri::try_zeroed(2, MemoryLimit::Fixed(bytesize::ByteSize::b(48))).unwrap();
        let mut data = RustiQData::from_calculation(&prepared).unwrap();
        data.set::<AoEriArtifact>(&eri).unwrap();
        let prepared = data
            .prepare_calculation()
            .unwrap()
            .with_eri_memory_limit(MemoryLimit::Fixed(bytesize::ByteSize::b(48)));
        assert!(prepared.run_hf().unwrap().ao_eri().is_some());
        let prepared = prepared.with_eri_memory_limit(MemoryLimit::Fixed(bytesize::ByteSize::b(1)));
        let Err(error) = prepared.run_hf() else {
            panic!("The budget must be insufficient for direct HF as well");
        };
        assert!(matches!(
            error.cause(),
            CalculationError::HfSetup {
                error: HfSetupError::Numerical(NumericalError::DirectMemoryBudget {
                    budget: 1,
                    ..
                }),
                ..
            }
        ));
    }
}

#[cfg(all(test, feature = "density-fitting", not(feature = "direct-scf")))]
mod fitting_without_direct_tests {
    use super::*;
    use crate::{basis::DensityFittingBasis, test_utils};

    #[cfg_attr(
        target_family = "wasm",
        ignore = "SCF execution uses std::time::Instant (#332)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn fitted_hf_succeeds_and_mp2_reports_missing_direct_capability() {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let basis = test_utils::load_minimal_basis_file();
        let builder = super::super::CalculationBuilder::new(&geometry, &basis)
            .with_density_fitting(DensityFittingBasis::for_jk(&basis).unwrap());
        let prepared = builder.prepare().unwrap();
        let outcome = prepared.run_hf().unwrap().into_converged().unwrap();
        let super::super::AnyHfSolution::Restricted(hf) = outcome else {
            panic!("expected RHF for H2");
        };
        let error = hf.mp2(Mp2Config::default()).unwrap_err();
        assert!(matches!(
            error.cause(),
            CalculationError::Mp2 {
                error: crate::mp2::Mp2Error::DirectRequiredAfterDensityFitting,
                ..
            }
        ));
    }
}
