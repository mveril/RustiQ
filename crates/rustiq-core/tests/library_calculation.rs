use approx::assert_abs_diff_eq;
use rustiq_core::{
    basis::BasisFile,
    calculation::{CalculationBuilder, CalculationExecution, ExecutionContext},
    config::{HfConfig, HfMethod, Mp2Config},
    molecules::{Geometry, Units},
};

// Exercise the same calculation types as an external consumer, without access
// to crate-private helpers or the optional benchmark interface.
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn library_runs_hf_and_mp2_with_public_types() {
    let geometry =
        Geometry::from_reader(&include_bytes!("data/samples/h2/molecule.xyz")[..]).unwrap();
    let file = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    let rhf_result = CalculationBuilder::new(&geometry, &file)
        .with_molecule_config({
            let mut updated_config = rustiq_core::config::MoleculeConfig::default();
            updated_config.units = Units::Angstrom;
            updated_config
        })
        .with_hf({
            let mut updated_config = HfConfig::default();
            updated_config.method = HfMethod::Rhf.into();
            updated_config
        })
        .with_mp2(Mp2Config::default())
        .execute()
        .unwrap();
    assert!(matches!(
        rhf_result.hf,
        rustiq_core::calculation::HfOutcome::Converged(_)
    ));
    assert_abs_diff_eq!(
        rhf_result.hf.summary().scf.electronic_energy,
        -1.831_863_646_477_507,
        epsilon = 1e-10
    );
    assert_abs_diff_eq!(
        rhf_result.mp2.unwrap().correlation_energy,
        -0.013_138_073_589_533,
        epsilon = 1e-11
    );

    let uhf_result = CalculationBuilder::new(&geometry, &file)
        .with_molecule_config({
            let mut updated_config = rustiq_core::config::MoleculeConfig::default();
            updated_config.units = Units::Angstrom;
            updated_config
        })
        .with_hf({
            let mut updated_config = HfConfig::default();
            updated_config.method = HfMethod::Uhf.into();
            updated_config
        })
        .with_mp2(Mp2Config::default())
        .execute()
        .unwrap();
    assert!(matches!(
        uhf_result.hf,
        rustiq_core::calculation::HfOutcome::Converged(_)
    ));
    assert_abs_diff_eq!(
        uhf_result.hf.summary().scf.electronic_energy,
        rhf_result.hf.summary().scf.electronic_energy,
        epsilon = 1e-10
    );
    assert_abs_diff_eq!(
        uhf_result.mp2.unwrap().correlation_energy,
        -0.013_138_073_589_533,
        epsilon = 1e-11
    );
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn cancellable_and_default_contexts_produce_the_same_hf_and_mp2_energies() {
    use rustiq_core::cancellation::{CancellationToken, CancellationTokenSource};

    let geometry =
        Geometry::from_reader(&include_bytes!("data/samples/h2/molecule.xyz")[..]).unwrap();
    let basis = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    for method in [HfMethod::Rhf, HfMethod::Uhf, HfMethod::Rohf] {
        let mut hf = HfConfig::default();
        hf.method = method.into();
        let calculation = CalculationBuilder::new(&geometry, &basis)
            .with_hf(hf)
            .with_mp2(Mp2Config::default());
        let default = calculation.execute().unwrap();
        let never = calculation
            .execute_with_context(
                ExecutionContext::builder()
                    .with_token(CancellationToken::never())
                    .build(),
            )
            .unwrap();
        let token = CancellationTokenSource::new();
        let cancellable = calculation
            .execute_with_context(
                ExecutionContext::builder()
                    .with_token(token.token())
                    .build(),
            )
            .unwrap();
        assert_abs_diff_eq!(
            default.hf.summary().scf.electronic_energy,
            never.hf.summary().scf.electronic_energy,
            epsilon = 1e-12
        );
        assert_abs_diff_eq!(
            default.mp2.as_ref().unwrap().correlation_energy,
            never.mp2.unwrap().correlation_energy,
            epsilon = 1e-12
        );
        assert_abs_diff_eq!(
            default.hf.summary().scf.electronic_energy,
            cancellable.hf.summary().scf.electronic_energy,
            epsilon = 1e-12
        );
        assert_abs_diff_eq!(
            default.mp2.unwrap().correlation_energy,
            cancellable.mp2.unwrap().correlation_energy,
            epsilon = 1e-12
        );
    }
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn timed_cancellation_is_observed_by_calculation_execution() {
    use rustiq_core::cancellation::CancellationTokenSource;
    use std::time::Duration;

    let geometry =
        Geometry::from_reader(&include_bytes!("data/samples/h2/molecule.xyz")[..]).unwrap();
    let basis = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    let calculation = CalculationBuilder::new(&geometry, &basis).with_mp2(Mp2Config::default());
    let expired = CancellationTokenSource::with_timeout(Duration::ZERO);
    let error = calculation
        .execute_with_context(
            ExecutionContext::builder()
                .with_token(expired.token())
                .build(),
        )
        .unwrap_err();
    assert!(error.is_cancelled());

    let future = CancellationTokenSource::with_timeout(Duration::MAX);
    let result = calculation
        .execute_with_context(
            ExecutionContext::builder()
                .with_token(future.token())
                .build(),
        )
        .unwrap();
    assert!(result.mp2.is_some());
    future.cancel();
    assert!(future.is_cancelled());
    assert!(result.mp2.is_some());
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn cancellation_is_reported_before_work_and_after_an_iteration_event() {
    use rustiq_core::{
        calculation::{CalculationError, CalculationEvent},
        cancellation::CancellationTokenSource,
    };
    let geometry =
        Geometry::from_reader(&include_bytes!("data/samples/h2/molecule.xyz")[..]).unwrap();
    let basis = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    let prepared = CalculationBuilder::new(&geometry, &basis)
        .prepare()
        .unwrap();
    let token = CancellationTokenSource::new();
    token.cancel();
    let mut events = 0;
    let error = prepared
        .execute_with_context(
            ExecutionContext::builder()
                .with_token(token.token())
                .with_event(|_| events += 1)
                .build(),
        )
        .unwrap_err();
    assert!(matches!(error.cause(), CalculationError::Cancelled(_)));
    assert_eq!(events, 0);

    for method in [HfMethod::Rhf, HfMethod::Uhf, HfMethod::Rohf] {
        let mut hf = HfConfig::default();
        hf.method = method.into();
        let builder = CalculationBuilder::new(&geometry, &basis).with_hf(hf);
        let token = CancellationTokenSource::new();
        let mut saw_iteration = false;
        let error = builder
            .execute_with_context(
                ExecutionContext::builder()
                    .with_token(token.token())
                    .with_event(|event| match event {
                        CalculationEvent::ScfIteration(_) => {
                            saw_iteration = true;
                            token.cancel();
                        }
                        CalculationEvent::HfCompleted(_)
                        | CalculationEvent::CalculationCompleted(_) => {
                            panic!("cancelled SCF must not complete");
                        }
                        _ => {}
                    })
                    .build(),
            )
            .unwrap_err();
        assert!(matches!(error.cause(), CalculationError::Cancelled(_)));
        assert!(saw_iteration);
    }
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Requires native threads or panic unwinding"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn cancellation_at_mp2_plan_retains_completed_hf() {
    use rustiq_core::{
        calculation::{CalculationError, CalculationEvent},
        cancellation::CancellationTokenSource,
    };
    let geometry =
        Geometry::from_reader(&include_bytes!("data/samples/h2/molecule.xyz")[..]).unwrap();
    let basis = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    let token = CancellationTokenSource::new();
    let result = CalculationBuilder::new(&geometry, &basis)
        .with_mp2(Mp2Config::default())
        .execute_with_context(
            ExecutionContext::builder()
                .with_token(token.token())
                .with_event(|event| match event {
                    CalculationEvent::Mp2Planned(_) => std::thread::scope(|scope| {
                        scope.spawn(|| token.cancel()).join().unwrap();
                    }),
                    CalculationEvent::Mp2Completed { .. }
                    | CalculationEvent::CalculationCompleted(_) => {
                        panic!("cancelled MP2 must not complete");
                    }
                    _ => {}
                })
                .build(),
        );
    let error = result.unwrap_err();
    assert!(matches!(error.cause(), CalculationError::Cancelled(_)));
    assert!(error.hf().unwrap().as_converged().is_some());
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn context_observer_api_executes() {
    let geometry =
        Geometry::from_reader(&include_bytes!("data/samples/h2/molecule.xyz")[..]).unwrap();
    let basis = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    let builder = CalculationBuilder::new(&geometry, &basis);
    let mut events = 0;
    let prepared = builder
        .prepare_with_context(
            ExecutionContext::builder()
                .with_event(|_| events += 1)
                .build(),
        )
        .unwrap();
    assert!(events > 0);
    prepared
        .run_hf_with_context(
            ExecutionContext::builder()
                .with_event(|_| events += 1)
                .build(),
        )
        .unwrap();
    prepared
        .execute_with_context(
            ExecutionContext::builder()
                .with_event(|_| events += 1)
                .build(),
        )
        .unwrap();
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn cancellation_after_final_stage_does_not_undo_completion() {
    use rustiq_core::{calculation::CalculationEvent, cancellation::CancellationTokenSource};
    let geometry =
        Geometry::from_reader(&include_bytes!("data/samples/h2/molecule.xyz")[..]).unwrap();
    let basis = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    for mp2 in [false, true] {
        let token = CancellationTokenSource::new();
        let builder =
            CalculationBuilder::new(&geometry, &basis).with_mp2(mp2.then(Mp2Config::default));
        let mut completions = 0;
        let context = ExecutionContext::builder()
            .with_token(token.token())
            .with_event(|event| match event {
                CalculationEvent::HfCompleted(_) if !mp2 => token.cancel(),
                CalculationEvent::Mp2Completed { .. } if mp2 => token.cancel(),
                CalculationEvent::CalculationCompleted(_) => completions += 1,
                _ => {}
            })
            .build();
        let result = builder.execute_with_context(context).unwrap();
        assert_eq!(completions, 1);
        assert!(token.is_cancelled());
        assert_eq!(result.mp2.is_some(), mp2);
    }
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn supplied_eri_respects_context_cancellation() {
    use rustiq_core::{calculation::CalculationError, cancellation::CancellationTokenSource};
    let geometry =
        Geometry::from_reader(&include_bytes!("data/samples/h2/molecule.xyz")[..]).unwrap();
    let basis = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    let prepared = CalculationBuilder::new(&geometry, &basis)
        .prepare()
        .unwrap();
    let hf = prepared.run_hf().unwrap();
    let eri = hf.ao_eri().unwrap().clone();
    let token = CancellationTokenSource::new();
    token.cancel();
    let error = prepared
        .execute_with_eri_and_context(
            eri.clone(),
            ExecutionContext::builder()
                .with_token(token.token())
                .build(),
        )
        .unwrap_err();
    assert!(matches!(error.cause(), CalculationError::Cancelled(_)));
    let error = prepared
        .run_hf_with_eri_and_context(
            eri,
            ExecutionContext::builder()
                .with_token(token.token())
                .build(),
        )
        .unwrap_err();
    assert!(matches!(error.cause(), CalculationError::Cancelled(_)));
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn execution_context_builder_supports_independent_optional_controls() {
    use rustiq_core::{
        calculation::{CalculationEvent, ExecutionContextBuilder},
        cancellation::CancellationTokenSource,
    };

    let token = CancellationTokenSource::new();

    let mut default_context = ExecutionContextBuilder::new().build();
    assert!(!default_context.split().0.is_cancelled());

    let mut token_only = ExecutionContext::builder()
        .with_token(token.token())
        .build();
    let token_only_ref = token_only.split().0;
    assert!(!token_only_ref.is_cancelled());

    let mut events = 0;
    let mut context = ExecutionContext::builder()
        .with_event(|_: CalculationEvent<'_>| events += 1)
        .with_token(token.token())
        .build();
    let (shared_token, observer) = context.split();
    assert!(!shared_token.is_cancelled());
    token.cancel();
    assert!(token_only_ref.is_cancelled());
    assert!(shared_token.is_cancelled());
    observer(CalculationEvent::BasisStarted);
    assert_eq!(events, 1);

    let mut events = 0;
    let mut context = ExecutionContextBuilder::default()
        .with_event(|_: CalculationEvent<'_>| events += 1)
        .build();
    let (default_token, observer) = context.split();
    assert!(!default_token.is_cancelled());
    observer(CalculationEvent::BasisStarted);
    assert_eq!(events, 1);
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn standalone_mp2_context_reports_only_mp2_events_and_retains_hf_on_cancel() {
    use rustiq_core::prelude::{
        AnyHfSolution, CalculationEvent, CancellationTokenSource, Mp2Calculation,
    };

    fn check_mp2(solution: &impl Mp2Calculation) {
        let token = CancellationTokenSource::new();
        let error = solution
            .mp2_with_context(
                Mp2Config::default(),
                ExecutionContext::builder()
                    .with_token(token.token())
                    .with_event(|event| match event {
                        CalculationEvent::Mp2Planned(_) => token.cancel(),
                        _ => panic!("unexpected event: {event:?}"),
                    })
                    .build(),
            )
            .unwrap_err();
        assert!(error.is_cancelled());
        let (cause, hf) = error.into_parts();
        assert!(cause.is_cancelled());
        assert!(hf.unwrap().as_converged().is_some());

        let token = CancellationTokenSource::new();
        let mut completed = 0;
        solution
            .mp2_with_context(
                Mp2Config::default(),
                ExecutionContext::builder()
                    .with_token(token.token())
                    .with_event(|event| match event {
                        CalculationEvent::Mp2Planned(_) => {}
                        CalculationEvent::Mp2Completed { .. } => {
                            completed += 1;
                            token.cancel();
                        }
                        _ => panic!("unexpected event: {event:?}"),
                    })
                    .build(),
            )
            .unwrap();
        assert_eq!(completed, 1);
    }

    let geometry =
        Geometry::from_reader(&include_bytes!("data/samples/h2/molecule.xyz")[..]).unwrap();
    let basis = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    for method in [HfMethod::Rhf, HfMethod::Uhf] {
        let mut config = HfConfig::default();
        config.method = method.into();
        let hf = CalculationBuilder::new(&geometry, &basis)
            .with_hf(config)
            .prepare()
            .unwrap()
            .run_hf()
            .unwrap()
            .into_converged()
            .unwrap();
        match hf {
            AnyHfSolution::Restricted(hf) => check_mp2(&hf),
            AnyHfSolution::Unrestricted(hf) => check_mp2(&hf),
            _ => panic!("unexpected HF reference"),
        }
    }
}
