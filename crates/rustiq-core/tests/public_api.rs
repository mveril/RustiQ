#![allow(
    clippy::unwrap_used,
    reason = "Integration tests and their fixture helpers intentionally panic on unexpected failures"
)]

//! These tests also run with no default features: no runfile parser or runtime.
use rustiq_core::Element;
use std::num::{NonZeroU8, NonZeroUsize};

use approx::assert_abs_diff_eq;
use miette::{Diagnostic, SourceSpan};
use nalgebra::Point3;
use rustiq_core::{
    basis::BasisFile,
    calculation::{
        CalculationBuilder, CalculationError, CalculationEvent, CalculationExecution, EriProgress,
        ExecutionContext, HfSetupError, Mp2Error, NumericalError, ScfSetupStep,
    },
    config::{
        DensityGuessConfig, DiisConfig, DistributionConfig, GuessPerturbationConfig, HfConfig,
        HfConfigError, HfMethod, IntegralConfig, Located, MoleculeConfig, Mp2Config,
        NonNegativeFiniteF64, OrthogonalizationConfig, PositiveFiniteF64, RandomConfig,
        RandomGuessConfig, ResolvedHfMethod, UniformDistributionConfig,
    },
    molecules::{Atom, Geometry, Units},
};

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn integral_strategy_remains_copy_for_embedding_callers() {
    fn assert_copy<T: Copy>() {}
    assert_copy::<rustiq_core::config::IntegralStrategy>();
    let config = IntegralConfig::default();
    let borrowed = &config;
    let strategy = borrowed.strategy.value;
    let reused = strategy;
    assert_eq!(strategy, reused);
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn resolved_integral_backends_convert_to_explicit_strategies() {
    use rustiq_core::config::{
        IntegralStrategy, ResolvedIntegralBackend, ResolvedIntegralStrategy,
    };

    let stored: IntegralStrategy = ResolvedIntegralStrategy::Stored.into();
    assert_eq!(stored, IntegralStrategy::Stored);
    assert_eq!(
        IntegralStrategy::from(ResolvedIntegralStrategy::Direct),
        IntegralStrategy::Direct,
    );
    assert_eq!(
        IntegralStrategy::from(ResolvedIntegralBackend::StoredDensityFitting),
        IntegralStrategy::Stored,
    );
}

/// These defaults are established scientific/input conventions, not placeholders
/// added to make non-exhaustive configuration types constructible.
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn public_configuration_defaults_preserve_existing_scientific_conventions() {
    let hf = HfConfig::default();
    assert!(matches!(hf.method.value, HfMethod::Auto));
    assert_eq!(hf.max_iterations.get(), 100);
    assert_abs_diff_eq!(hf.convergence_threshold.into_inner(), 1e-8);
    assert!(matches!(
        hf.guess.value,
        DensityGuessConfig::CoreHamiltonian { perturbation: None }
    ));
    assert!(!hf.diis.enabled);
    assert_eq!(hf.diis.max_history.value.into_inner(), 6);
    assert_abs_diff_eq!(
        hf.orthogonalization
            .linear_dependency_threshold
            .value
            .into_inner(),
        1e-8
    );

    let molecule = MoleculeConfig::default();
    assert!(matches!(molecule.units, Units::Bohr));
    assert_eq!(molecule.charge.value, 0);
    assert_eq!(molecule.multiplicity.value.get(), 1);

    let integrals = IntegralConfig::default();
    let threshold = integrals.schwarz_threshold.value.unwrap();
    assert_abs_diff_eq!(threshold.into_inner(), 1e-12);

    let mp2 = Mp2Config::default();
    assert_eq!(mp2.frozen_orbitals.value, 0);
    assert_eq!(
        mp2.memory_limit.value,
        rustiq_core::config::MemoryLimit::Auto
    );

    // There is intentionally no universal RandomConfig::default():
    // the two consuming guess modes have different established distributions.
    let random = RandomGuessConfig::default().random;
    assert_eq!(random.seed, None);
    match random.distribution {
        DistributionConfig::Uniform { config } => {
            assert_abs_diff_eq!(config.min, -1.0);
            assert_abs_diff_eq!(config.max, 1.0);
        }
        _ => panic!("random initial guess must default to uniform [-1, 1]"),
    }

    let perturbation = GuessPerturbationConfig::default().random;
    assert_eq!(perturbation.seed, None);
    match perturbation.distribution {
        DistributionConfig::Normal { config } => {
            assert_abs_diff_eq!(config.mean, 0.0);
            assert_abs_diff_eq!(config.std_dev.into_inner(), 1e-4);
        }
        _ => panic!("density perturbation must default to normal(0, 1e-4)"),
    }
}

fn geometry() -> Geometry {
    let hydrogen = Element::H;
    Geometry::new(
        "H2".into(),
        vec![
            Atom::new(hydrogen, Point3::new(0.0, 0.0, -0.37)),
            Atom::new(hydrogen, Point3::new(0.0, 0.0, 0.37)),
        ],
    )
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn builder_propagates_mp2_memory_budget_and_reports_plan() {
    for method in [HfMethod::Rhf, HfMethod::Uhf] {
        let geometry = geometry();
        let file = basis_file();
        let mut hf = HfConfig::default();
        hf.method = method.into();
        let builder = CalculationBuilder::new(&geometry, &file).with_hf(hf);
        let span = Some((12, 4).into());
        let mut observer = WorkflowObserver::default();
        let mut insufficient_memory = Mp2Config::default();
        insufficient_memory.memory_limit = Located {
            value: rustiq_core::config::MemoryLimit::Fixed(bytesize::ByteSize::b(1)),
            span,
        };
        let error = builder
            .clone()
            .with_mp2(insufficient_memory)
            .execute_with_context(
                ExecutionContext::builder()
                    .with_event(|event| observer.on_event(event))
                    .build(),
            )
            .unwrap_err();
        assert!(observer.events.contains(&"hf_complete"));
        assert!(!observer.events.contains(&"mp2_complete"));
        assert!(!observer.events.contains(&"calculation_complete"));
        assert!(matches!(
            error.cause(),
            CalculationError::Mp2 {
                error: Mp2Error::InsufficientMemory { budget: 1, .. },
                ..
            }
        ));
        assert_eq!(labels(&error), span.into_iter().collect::<Vec<_>>());
        let mut planned = false;
        let mut enough_memory = Mp2Config::default();
        enough_memory.memory_limit =
            rustiq_core::config::MemoryLimit::Fixed(bytesize::ByteSize::b(1024)).into();
        builder
            .with_mp2(enough_memory)
            .execute_with_context(
                ExecutionContext::builder()
                    .with_event(|event| {
                        if let CalculationEvent::Mp2Planned(plan) = event {
                            assert_eq!(plan.budget_bytes, 1024);
                            assert!(plan.workspace_bytes <= 1024);
                            planned = true;
                        }
                    })
                    .build(),
            )
            .unwrap();
        assert!(planned);
    }
}

#[derive(Default)]
struct WorkflowObserver {
    events: Vec<&'static str>,
    setup_steps: Vec<ScfSetupStep>,
}

impl WorkflowObserver {
    fn completion_count(&self) -> usize {
        self.events
            .iter()
            .filter(|&&event| event == "calculation_complete")
            .count()
    }

    #[allow(
        clippy::needless_pass_by_value,
        reason = "Match the owned calculation-event callback contract exercised by the integration test"
    )]
    fn on_event(&mut self, event: CalculationEvent<'_>) {
        match event {
            CalculationEvent::BasisStarted => self.events.push("basis_start"),
            CalculationEvent::BasisReady { .. } => self.events.push("basis_ready"),
            CalculationEvent::HfStarted { .. } => self.events.push("hf_start"),
            CalculationEvent::ScfSetup(step) => self.setup_steps.push(step),
            CalculationEvent::ScfIteration(_) => self.events.push("iteration"),
            CalculationEvent::HfCompleted(_) => self.events.push("hf_complete"),
            CalculationEvent::Mp2Completed { .. } => self.events.push("mp2_complete"),
            CalculationEvent::CalculationCompleted(_) => self.events.push("calculation_complete"),
            _ => {}
        }
    }
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
#[allow(
    clippy::float_cmp,
    reason = "Exact comparisons verify fixture values or intentionally unchanged state, not numerical convergence"
)]
fn calculation_builder_normalizes_units_and_orchestrates_both_hf_methods_and_mp2() {
    let geometry = geometry();
    let file = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    for method in [HfMethod::Rhf, HfMethod::Uhf] {
        let mut molecule = MoleculeConfig::default();
        molecule.units = Units::Angstrom;
        let mut hf = HfConfig::default();
        hf.method = method.into();
        let builder = CalculationBuilder::new(&geometry, &file)
            .with_molecule_config(molecule)
            .with_hf(hf)
            .with_mp2(Mp2Config::default());
        let mut observer = WorkflowObserver::default();
        let result = builder
            .execute_with_context(
                ExecutionContext::builder()
                    .with_event(|event| observer.on_event(event))
                    .build(),
            )
            .unwrap();
        assert_eq!(observer.completion_count(), 1);
        assert_abs_diff_eq!(
            result.hf.summary().scf.total_energy,
            -1.116_759_307_506_361_3,
            epsilon = 1e-10
        );
        assert_abs_diff_eq!(
            result.mp2.unwrap().correlation_energy,
            -0.013_138_073_589_533,
            epsilon = 1e-10
        );
        assert_eq!(
            &observer.events[..3],
            &["basis_start", "basis_ready", "hf_start"]
        );
        assert!(observer.events.contains(&"iteration"));
        assert_eq!(
            &observer.events[observer.events.len() - 3..],
            &["hf_complete", "mp2_complete", "calculation_complete"]
        );
        assert_eq!(
            &observer.setup_steps[..3],
            &[
                ScfSetupStep::CoreHamiltonian,
                ScfSetupStep::OverlapMatrix,
                ScfSetupStep::OverlapOrthogonalizer,
            ]
        );
        assert!(matches!(
            observer.setup_steps[3],
            ScfSetupStep::OverlapOrthogonalized(_)
        ));
        assert_eq!(
            &observer.setup_steps[4..],
            &[
                ScfSetupStep::ElectronRepulsionIntegrals,
                ScfSetupStep::InitialDensityGuess,
            ]
        );

        observer.events.clear();
        let prepared = builder
            .prepare_with_context(
                ExecutionContext::builder()
                    .with_event(|event| observer.on_event(event))
                    .build(),
            )
            .unwrap();
        assert_eq!(observer.events, ["basis_start", "basis_ready"]);
        assert_eq!(prepared.get_molecule().unit(), Units::Bohr);
        assert_eq!(prepared.get_basis().nbasis(), 2);
        // Preparation leaves the caller's Angstrom geometry intact and can be reused.
        assert_eq!(geometry.atoms[0].position.z, -0.37);
        observer.events.clear();
        let repeated = prepared
            .execute_with_context(
                ExecutionContext::builder()
                    .with_event(|event| observer.on_event(event))
                    .build(),
            )
            .unwrap();
        assert_eq!(observer.events.first(), Some(&"hf_start"));
        assert!(!observer.events.contains(&"basis_start"));
        assert_eq!(observer.events.last(), Some(&"calculation_complete"));
        assert_eq!(observer.completion_count(), 1);
        assert_abs_diff_eq!(
            repeated.hf.summary().scf.total_energy,
            result.hf.summary().scf.total_energy,
            epsilon = 1e-10
        );
    }
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn prepared_calculation_resolves_missing_random_seeds_and_preserves_auto_event_config() {
    let geometry = geometry();
    let file = basis_file();
    let mut config = HfConfig::default();
    let mut random_guess = RandomGuessConfig::default();
    random_guess.random = RandomConfig::new(DistributionConfig::Uniform {
        config: UniformDistributionConfig {
            min: -1.0,
            max: 1.0,
        },
    });
    config.guess = DensityGuessConfig::Random {
        config: random_guess,
    }
    .into();
    config.method.value = HfMethod::Auto;
    let prepared = CalculationBuilder::new(&geometry, &file)
        .with_hf(config)
        .prepare()
        .unwrap();

    let request_guess = prepared.request().hf().guess.value;
    let resolved_guess = prepared.hf_config().guess.value;
    let seed = |guess| match guess {
        DensityGuessConfig::Random { config } => config.random.seed,
        _ => panic!("expected random guess"),
    };
    assert_eq!(seed(request_guess), None);
    let resolved_seed = seed(resolved_guess).expect("preparation resolves the missing seed");
    assert_eq!(seed(prepared.hf_config().guess.value), Some(resolved_seed));
    assert_eq!(prepared.hf_config().method.value, HfMethod::Rhf);

    for _ in 0..2 {
        let mut observed_auto = false;
        let mut event_seed = None;
        prepared
            .run_hf_with_context(
                ExecutionContext::builder()
                    .with_event(|event| {
                        if let CalculationEvent::HfStarted { method, config } = event {
                            observed_auto = method == ResolvedHfMethod::Rhf
                                && config.method.value == HfMethod::Auto;
                            event_seed = Some(seed(config.guess.value));
                        }
                    })
                    .build(),
            )
            .unwrap();
        assert!(observed_auto);
        assert_eq!(event_seed, Some(Some(resolved_seed)));
    }
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn preparation_resolves_missing_perturbation_seeds_but_keeps_explicit_seeds() {
    let geometry = geometry();
    let file = basis_file();
    for (guess, expected) in [
        (
            DensityGuessConfig::CoreHamiltonian {
                perturbation: Some(GuessPerturbationConfig::default()),
            },
            None,
        ),
        (
            DensityGuessConfig::OneElectron {
                perturbation: Some(GuessPerturbationConfig::default()),
            },
            None,
        ),
    ] {
        let mut hf = HfConfig::default();
        hf.guess = guess.into();
        let prepared = CalculationBuilder::new(&geometry, &file)
            .with_hf(hf)
            .prepare()
            .unwrap();
        let seed = |guess| match guess {
            DensityGuessConfig::CoreHamiltonian { perturbation }
            | DensityGuessConfig::OneElectron { perturbation } => perturbation.unwrap().random.seed,
            _ => panic!("expected perturbed guess"),
        };
        assert_eq!(seed(prepared.request().hf().guess.value), expected);
        assert!(seed(prepared.hf_config().guess.value).is_some());
        let resolved_seed = seed(prepared.hf_config().guess.value);
        assert!(resolved_seed.is_some());
        assert_eq!(seed(prepared.hf_config().guess.value), resolved_seed);
    }

    let mut perturbation = rustiq_core::config::GuessPerturbationConfig::default();
    perturbation.random = RandomConfig::new(DistributionConfig::Uniform {
        config: UniformDistributionConfig { min: 0.0, max: 1.0 },
    });
    perturbation.random.seed = Some(8_675_309);
    let explicit = DensityGuessConfig::CoreHamiltonian {
        perturbation: Some(perturbation),
    };
    let mut hf = HfConfig::default();
    hf.guess = explicit.into();
    let prepared = CalculationBuilder::new(&geometry, &file)
        .with_hf(hf)
        .prepare()
        .unwrap();
    match prepared.hf_config().guess.value {
        DensityGuessConfig::CoreHamiltonian { perturbation } => {
            assert_eq!(perturbation.unwrap().random.seed, Some(8_675_309));
        }
        _ => panic!("expected core Hamiltonian guess"),
    }
}

fn builder_with_mp2_cleared<'a>(
    geometry: &'a Geometry,
    file: &'a BasisFile,
) -> CalculationBuilder<'a> {
    let mut builder = CalculationBuilder::new(geometry, file);
    let mut hf = HfConfig::default();
    hf.method = HfMethod::Uhf.into();
    let mut molecule = MoleculeConfig::default();
    molecule.units = Units::Angstrom;
    builder
        .hf(hf)
        .mp2(Mp2Config::default())
        .clear_mp2()
        .molecule_config(molecule);
    builder
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn builder_mutable_setters_keep_hf_mandatory_and_allow_disabling_mp2() {
    let geometry = geometry();
    let file = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    let builder = builder_with_mp2_cleared(&geometry, &file);
    assert_eq!(builder.get_hf().method.value, HfMethod::Uhf);
    assert!(builder.get_mp2().is_none());
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Preparation requires std::time::Instant (#332)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn builder_execution_after_clearing_mp2_runs_only_hf() {
    let geometry = geometry();
    let file = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    let builder = builder_with_mp2_cleared(&geometry, &file);
    let mut observer = WorkflowObserver::default();
    let result = builder
        .execute_with_context(
            ExecutionContext::builder()
                .with_event(|event| observer.on_event(event))
                .build(),
        )
        .unwrap();
    assert_eq!(result.hf.summary().method, ResolvedHfMethod::Uhf);
    assert!(result.mp2.is_none());
    assert_eq!(
        &observer.events[..3],
        &["basis_start", "basis_ready", "hf_start"]
    );
    assert!(observer.events.contains(&"hf_complete"));
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn builder_never_runs_mp2_after_unconverged_hf() {
    let geometry = geometry();
    let file = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    let mut hf = HfConfig::default();
    hf.max_iterations = NonZeroUsize::MIN;
    let builder = CalculationBuilder::new(&geometry, &file)
        .with_hf(hf)
        .with_mp2(Mp2Config::default());
    let mut observer = WorkflowObserver::default();
    assert!(matches!(
        builder
            .execute_with_context(
                ExecutionContext::builder()
                    .with_event(|event| observer.on_event(event))
                    .build(),
            )
            .unwrap_err()
            .cause(),
        CalculationError::HfNotConverged { iterations: 1 }
    ));
    assert_eq!(observer.events.last(), Some(&"hf_complete"));
    assert!(!observer.events.contains(&"mp2_complete"));
    assert!(!observer.events.contains(&"calculation_complete"));
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation preparation uses std::time::Instant (#332)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn builder_selects_density_fitting_with_its_auxiliary_file() {
    use rustiq_core::{
        basis::DensityFittingBasis,
        config::{DensityFittingConfig, IntegralRepresentation},
    };

    let geometry = geometry();
    let file = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    let builder = CalculationBuilder::new(&geometry, &file);
    assert!(builder.prepare().is_ok());

    let mut fitting = IntegralConfig::default();
    fitting.representation =
        IntegralRepresentation::DensityFitting(DensityFittingConfig::new("sto-3g")).into();
    let missing = builder.clone().with_integrals(fitting.clone());
    assert!(matches!(
        missing.prepare(),
        Err(CalculationError::MissingAuxiliaryBasis)
    ));

    let fitted = builder.with_density_fitting(DensityFittingBasis::for_jk(&file).unwrap());
    assert_eq!(
        fitted.get_integrals().representation,
        fitting.representation
    );
    assert!(fitted.prepare().is_ok());
    // Replacing a request never reuses a previously attached auxiliary basis.
    assert!(matches!(
        fitted.clone().with_integrals(fitting).prepare(),
        Err(CalculationError::MissingAuxiliaryBasis)
    ));
    let conventional = fitted.with_integrals(IntegralConfig::default());
    assert_eq!(
        conventional.get_integrals().representation.value,
        IntegralRepresentation::Conventional
    );
    assert!(conventional.prepare().is_ok());
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation preparation uses std::time::Instant (#332)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn clearing_density_fitting_keeps_other_integral_settings() {
    use rustiq_core::{
        basis::DensityFittingBasis,
        config::{IntegralRepresentation, IntegralStrategy, MemoryLimit},
    };

    let geometry = geometry();
    let file = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    let auxiliary = DensityFittingBasis::for_jk(&file).unwrap();
    let mut settings = IntegralConfig::default();
    settings.strategy = IntegralStrategy::Stored.into();
    settings.memory_limit = MemoryLimit::Fixed(bytesize::ByteSize::b(1024)).into();
    settings.schwarz_threshold = Some(PositiveFiniteF64::try_new(1e-10).unwrap()).into();

    let mut builder = CalculationBuilder::new(&geometry, &file)
        .with_integrals(settings.clone())
        .with_density_fitting(auxiliary);
    let fitted = builder.prepare().unwrap();
    let conventional = builder
        .clear_density_fitting()
        .clear_density_fitting()
        .prepare()
        .unwrap();

    assert!(matches!(
        fitted.integral_config().representation.value,
        IntegralRepresentation::DensityFitting(_)
    ));
    assert_eq!(
        conventional.integral_config().representation.value,
        IntegralRepresentation::Conventional
    );
    let current = builder.get_integrals();
    assert_eq!(current.strategy, settings.strategy);
    assert_eq!(current.memory_limit, settings.memory_limit);
    assert_eq!(current.schwarz_threshold, settings.schwarz_threshold);
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation preparation uses std::time::Instant (#332)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn auxiliary_basis_role_validation_does_not_skip_element_coverage() {
    use rustiq_core::basis::{BasisError, DensityFittingBasis};

    let geometry = geometry();
    let data = include_bytes!("data/sto-3g.json");
    let primary = BasisFile::from_reader(data.as_slice()).unwrap();
    let mut json: serde_json::Value = serde_json::from_slice(data).unwrap();
    json["role"] = "jkfit".into();
    json["elements"].as_object_mut().unwrap().remove("1");
    let data = serde_json::to_vec(&json).unwrap();
    let auxiliary = BasisFile::from_reader(data.as_slice()).unwrap();
    let auxiliary = DensityFittingBasis::from_file(&auxiliary).unwrap();

    let result = CalculationBuilder::new(&geometry, &primary)
        .with_density_fitting(auxiliary)
        .prepare();
    assert!(matches!(
        result,
        Err(CalculationError::Basis(BasisError::MissingElement {
            atomic_number: 1
        }))
    ));
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn builder_retains_typed_method_and_basis_errors() {
    let geometry = geometry();
    let file = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    let mut molecule = MoleculeConfig::default();
    molecule.charge = 1.into();
    molecule.multiplicity = NonZeroU8::new(2).unwrap().into();
    let mut hf = HfConfig::default();
    hf.method = Located {
        value: HfMethod::Rhf,
        span: Some((8, 5).into()),
    };
    let builder = CalculationBuilder::new(&geometry, &file)
        .with_molecule_config(molecule)
        .with_hf(hf);
    let error = builder.execute().unwrap_err();
    assert!(matches!(error.cause(), CalculationError::Method { .. }));
    assert_eq!(labels(&error), vec![(8, 5).into()]);

    let mut data: serde_json::Value =
        serde_json::from_slice(include_bytes!("data/sto-3g.json")).unwrap();
    data["elements"]["1"]["electron_shells"][0]["exponents"][0] = "0.0".into();
    let bytes = serde_json::to_vec(&data).unwrap();
    let invalid = BasisFile::from_reader(&bytes[..]).unwrap();
    assert!(matches!(
        CalculationBuilder::new(&geometry, &invalid)
            .execute()
            .unwrap_err()
            .cause(),
        CalculationError::Basis(_)
    ));
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn located_values_support_owned_extraction_with_or_without_provenance() {
    let plain = Located::from(String::from("direct Rust input"));
    assert!(plain.span.is_none());
    assert_eq!(plain.into_inner(), "direct Rust input");
    let sourced = Located {
        value: String::from("frontend input"),
        span: Some((4, 14).into()),
    };
    assert_eq!(sourced.into_inner(), "frontend input");
    let defaults = Mp2Config::default();
    assert_eq!(defaults.frozen_orbitals.into_inner(), 0);
    assert!(defaults.frozen_orbitals.span.is_none());
}

fn basis_file() -> BasisFile {
    BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap()
}

fn labels(error: &impl Diagnostic) -> Vec<SourceSpan> {
    error
        .labels()
        .into_iter()
        .flatten()
        .map(|label| *label.inner())
        .collect()
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn public_configuration_runs_rhf_and_uhf_mp2_without_a_frontend() {
    let geometry = geometry();
    let file = basis_file();
    for (method, resolved) in [
        (HfMethod::Auto, ResolvedHfMethod::Rhf),
        (HfMethod::Uhf, ResolvedHfMethod::Uhf),
    ] {
        let mut config = HfConfig::default();
        config.method = method.into();
        let mut diis = DiisConfig::default();
        diis.enabled = true;
        config.diis = diis;
        config.convergence_threshold = PositiveFiniteF64::try_new(1e-12).unwrap();
        let mut molecule = MoleculeConfig::default();
        molecule.units = Units::Angstrom;
        let result = CalculationBuilder::new(&geometry, &file)
            .with_molecule_config(molecule)
            .with_hf(config)
            .with_mp2(Mp2Config::default())
            .execute()
            .unwrap();
        assert_eq!(result.hf.summary().method, resolved);
        assert!(matches!(
            result.hf,
            rustiq_core::calculation::HfOutcome::Converged(_)
        ));
        assert_abs_diff_eq!(
            result.hf.summary().scf.electronic_energy,
            -1.831_863_646_477_507,
            epsilon = 1e-10
        );
        let mp2 = result.mp2.unwrap();
        assert_abs_diff_eq!(
            mp2.correlation_energy,
            -0.013_138_073_589_533,
            epsilon = 1e-11
        );

        for span in [None, Some((12, 1).into())] {
            let mut config = HfConfig::default();
            config.method = method.into();
            let mut diis = DiisConfig::default();
            diis.enabled = true;
            config.diis = diis;
            config.convergence_threshold = PositiveFiniteF64::try_new(1e-12).unwrap();
            let mut mp2 = Mp2Config::default();
            mp2.frozen_orbitals = Located { value: 2, span };
            let error = CalculationBuilder::new(&geometry, &file)
                .with_hf(config)
                .with_mp2(mp2)
                .execute()
                .unwrap_err();
            assert!(matches!(
                error.hf().unwrap(),
                rustiq_core::calculation::HfOutcome::Converged(_)
            ));
            assert!(matches!(
                error.cause(),
                CalculationError::Mp2 {
                    error: Mp2Error::InvalidFrozenOrbitalCount { .. },
                    ..
                }
            ));
            assert_eq!(labels(&error), span.into_iter().collect::<Vec<_>>());
            assert!(error.source_code().is_none());
        }
    }
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn public_api_rejects_mp2_after_unconverged_hf() {
    let geometry = geometry();
    let file = basis_file();
    for method in [HfMethod::Rhf, HfMethod::Uhf] {
        let mut config = HfConfig::default();
        config.method = method.into();
        config.max_iterations = NonZeroUsize::MIN;
        let error = CalculationBuilder::new(&geometry, &file)
            .with_hf(config)
            .with_mp2(Mp2Config::default())
            .execute()
            .unwrap_err();
        assert!(matches!(
            error.cause(),
            CalculationError::HfNotConverged { iterations: 1 }
        ));
        assert!(matches!(
            error.hf(),
            Some(rustiq_core::calculation::HfOutcome::Unconverged(_))
        ));
        let rustiq_core::calculation::HfOutcome::Unconverged(hf) = error.into_hf().unwrap() else {
            panic!("expected the unconverged HF solution");
        };
        assert_eq!(hf.summary().scf.iterations, 1);
    }
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn scientific_method_errors_preserve_optional_frontend_spans() {
    let mut molecule_config = MoleculeConfig::default();
    molecule_config.charge = 1.into();
    molecule_config.multiplicity = NonZeroU8::new(2).unwrap().into();
    let molecule = molecule_config.build(geometry()).unwrap();
    assert_eq!(
        HfConfig::default().resolve_method(&molecule).unwrap(),
        ResolvedHfMethod::Uhf
    );
    for span in [None, Some((7, 5).into())] {
        let mut config = HfConfig::default();
        config.method = HfMethod::Rhf.into();
        config.method.span = span;
        let error = config.resolve_method(&molecule).unwrap_err();
        assert!(matches!(error, HfConfigError { .. }));
        assert_eq!(labels(&error), span.into_iter().collect::<Vec<_>>());
        assert!(error.source_code().is_none());
    }
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn molecular_state_errors_can_label_both_related_values() {
    let mut config = MoleculeConfig::default();
    config.charge = Located {
        value: 1,
        span: Some((3, 1).into()),
    };
    config.multiplicity = Located {
        value: NonZeroU8::MIN,
        span: Some((20, 1).into()),
    };
    let error: CalculationError = config.build(geometry()).err().unwrap().into();
    assert!(matches!(error, CalculationError::Molecule { .. }));
    assert_eq!(labels(&error), vec![(3, 1).into(), (20, 1).into()]);
    assert!(error.source_code().is_none());
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn setup_errors_retain_threshold_and_guess_locations() {
    let geometry = geometry();
    let file = basis_file();
    let span: SourceSpan = (30, 4).into();
    for method in [HfMethod::Rhf, HfMethod::Uhf] {
        let mut config = HfConfig::default();
        config.method = method.into();
        let mut orthogonalization = OrthogonalizationConfig::default();
        orthogonalization.linear_dependency_threshold =
            NonNegativeFiniteF64::try_new(1.0).unwrap().into();
        config.orthogonalization = orthogonalization;
        config.orthogonalization.linear_dependency_threshold.span = Some(span);
        let error = CalculationBuilder::new(&geometry, &file)
            .with_hf(config.clone())
            .execute()
            .err()
            .unwrap();
        assert_eq!(labels(&error), vec![span]);
        assert!(error.hf().is_none());
        if method == HfMethod::Rhf {
            assert!(matches!(
                error.cause(),
                CalculationError::HfSetup {
                    method: ResolvedHfMethod::Rhf,
                    error: HfSetupError::Numerical(NumericalError::InsufficientOverlapRank { .. }),
                    ..
                }
            ));
        }
        config.orthogonalization = OrthogonalizationConfig::default();
        let mut random_guess = RandomGuessConfig::default();
        random_guess.random = RandomConfig::new(DistributionConfig::Uniform {
            config: UniformDistributionConfig {
                min: 1.0,
                max: -1.0,
            },
        });
        random_guess.random.seed = Some(42);
        config.guess.value = DensityGuessConfig::Random {
            config: random_guess,
        };
        config.guess.span = Some(span);
        let error = CalculationBuilder::new(&geometry, &file)
            .with_hf(config)
            .execute()
            .err()
            .unwrap();
        assert_eq!(labels(&error), vec![span]);
    }
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn overlap_rank_failure_precedes_electron_repulsion_integrals() {
    let geometry = geometry();
    let file = basis_file();

    for method in [HfMethod::Rhf, HfMethod::Uhf] {
        let mut config = HfConfig::default();
        config.method = method.into();
        let mut orthogonalization = OrthogonalizationConfig::default();
        orthogonalization.linear_dependency_threshold =
            NonNegativeFiniteF64::try_new(1.0).unwrap().into();
        config.orthogonalization = orthogonalization;
        let mut setup_steps = Vec::new();

        let error = CalculationBuilder::new(&geometry, &file)
            .with_hf(config)
            .execute_with_context(
                ExecutionContext::builder()
                    .with_event(|event| {
                        if let CalculationEvent::ScfSetup(step) = event {
                            setup_steps.push(step);
                        }
                    })
                    .build(),
            )
            .unwrap_err();

        assert!(matches!(
            error.cause(),
            CalculationError::HfSetup {
                error: HfSetupError::Numerical(NumericalError::InsufficientOverlapRank { .. }),
                ..
            }
        ));
        assert_eq!(
            setup_steps,
            vec![
                ScfSetupStep::CoreHamiltonian,
                ScfSetupStep::OverlapMatrix,
                ScfSetupStep::OverlapOrthogonalizer,
            ]
        );
    }
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
#[allow(
    clippy::float_cmp,
    reason = "Configuration parsing and default restoration must preserve the literal values exactly"
)]
fn configured_eri_threshold_reaches_scf_integrals() {
    let geometry = geometry();
    let file = basis_file();
    let mut default_molecule = MoleculeConfig::default();
    default_molecule.units = Units::Angstrom;
    let default_result = CalculationBuilder::new(&geometry, &file)
        .with_molecule_config(default_molecule)
        .with_hf(HfConfig::default())
        .execute()
        .unwrap();
    let mut screened_molecule = MoleculeConfig::default();
    screened_molecule.units = Units::Angstrom;
    let mut screened_integrals = IntegralConfig::default();
    screened_integrals.schwarz_threshold = Some(PositiveFiniteF64::try_new(1.0).unwrap()).into();
    let screened_result = CalculationBuilder::new(&geometry, &file)
        .with_molecule_config(screened_molecule)
        .with_hf(HfConfig::default())
        .with_integrals(screened_integrals)
        .execute()
        .unwrap();
    let mut unscreened_molecule = MoleculeConfig::default();
    unscreened_molecule.units = Units::Angstrom;
    let mut unscreened_integrals = IntegralConfig::default();
    unscreened_integrals.schwarz_threshold = None.into();
    let unscreened_result = CalculationBuilder::new(&geometry, &file)
        .with_molecule_config(unscreened_molecule)
        .with_hf(HfConfig::default())
        .with_integrals(unscreened_integrals)
        .execute()
        .unwrap();

    assert_ne!(
        default_result.hf.summary().scf.electronic_energy,
        screened_result.hf.summary().scf.electronic_energy
    );
    assert_abs_diff_eq!(
        default_result.hf.summary().scf.electronic_energy,
        unscreened_result.hf.summary().scf.electronic_energy,
        epsilon = 1e-12
    );
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Requires native threads or panic unwinding"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn eri_progress_follows_construction_and_is_silent_on_reuse_or_opt_out() {
    let geometry = geometry();
    let file = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    let cache_dir = tempfile::tempdir().unwrap();
    let uncached = CalculationBuilder::new(&geometry, &file).prepare().unwrap();
    let cached = CalculationBuilder::new(&geometry, &file)
        .with_eri_cache(rustiq_core::persistence::EriCache::new(cache_dir.path()))
        .prepare()
        .unwrap();
    let mut progress = Vec::new();
    let caller = std::thread::current().id();
    let mut observer = |event: CalculationEvent<'_>| {
        assert_eq!(std::thread::current().id(), caller);
        if let CalculationEvent::EriProgress(event) = event {
            progress.push(event);
        }
    };
    cached
        .run_hf_with_context(
            ExecutionContext::builder()
                .with_event(&mut observer)
                .build(),
        )
        .unwrap();
    cached
        .run_hf_with_context(
            ExecutionContext::builder()
                .with_event(&mut observer)
                .build(),
        )
        .unwrap();
    uncached
        .run_hf_with_context(
            ExecutionContext::builder()
                .with_event(&mut observer)
                .with_progress(false)
                .build(),
        )
        .unwrap();
    uncached
        .run_hf_with_context(
            ExecutionContext::builder()
                .with_progress(false)
                .with_event(&mut observer)
                .build(),
        )
        .unwrap();
    let built = uncached.run_hf().unwrap();
    let supplied = built.ao_eri().unwrap().clone();
    uncached
        .run_hf_with_eri_and_context(
            supplied,
            ExecutionContext::builder()
                .with_event(&mut observer)
                .build(),
        )
        .unwrap();
    let boundaries: Vec<_> = progress
        .into_iter()
        .filter(|event| !matches!(event, EriProgress::Advanced { .. }))
        .collect();
    let expected_boundaries = [
        EriProgress::Started { total: 6 },
        EriProgress::Finished { total: 6 },
    ];
    let expected_runs = if cfg!(feature = "experimental-stored-integral") {
        2
    } else {
        1
    };
    assert_eq!(boundaries, expected_boundaries.repeat(expected_runs));
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn disabling_detailed_progress_preserves_regular_calculation_events() {
    let geometry = geometry();
    let file = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    let mut setup_seen = false;
    let mut iteration_seen = false;
    let mut completion_seen = false;
    CalculationBuilder::new(&geometry, &file)
        .execute_with_context(
            ExecutionContext::builder()
                .with_progress(false)
                .with_event(|event| match event {
                    CalculationEvent::EriProgress(_) => panic!("unexpected detailed progress"),
                    CalculationEvent::ScfSetup(_) => setup_seen = true,
                    CalculationEvent::ScfIteration(_) => iteration_seen = true,
                    CalculationEvent::HfCompleted(_) => completion_seen = true,
                    _ => {}
                })
                .build(),
        )
        .unwrap();
    assert!(setup_seen && iteration_seen && completion_seen);
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn cancelling_from_eri_progress_ends_the_event_stream() {
    let geometry = geometry();
    let file = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    let source = rustiq_core::cancellation::CancellationTokenSource::new();
    let mut progress = Vec::new();
    let error = CalculationBuilder::new(&geometry, &file)
        .execute_with_context(
            ExecutionContext::builder()
                .with_token(source.token())
                .with_event(|event| {
                    if let CalculationEvent::EriProgress(event) = event {
                        progress.push(event);
                        if matches!(event, EriProgress::Started { .. }) {
                            source.cancel();
                        }
                    }
                })
                .build(),
        )
        .unwrap_err();
    assert!(error.is_cancelled());
    assert_eq!(
        progress,
        [EriProgress::Started { total: 6 }, EriProgress::Interrupted]
    );
}
