use approx::assert_abs_diff_eq;
use rustiq_core::{
    basis::BasisFile,
    calculation::{CalculationBuilder, CalculationExecution},
    config::{HfConfig, HfMethod, Mp2Config},
    molecules::{Geometry, Units},
};

// Exercise the same calculation types as an external consumer, without access
// to crate-private helpers or the optional benchmark interface.
#[test]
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

#[test]
fn cancellation_is_reported_before_work_and_after_an_iteration_event() {
    use rustiq_core::{
        calculation::{CalculationError, CalculationEvent},
        cancellation::CancellationToken,
    };
    let geometry =
        Geometry::from_reader(&include_bytes!("data/samples/h2/molecule.xyz")[..]).unwrap();
    let basis = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    let prepared = CalculationBuilder::new(&geometry, &basis)
        .prepare()
        .unwrap();
    let token = CancellationToken::new();
    token.cancel();
    let mut events = 0;
    let error = prepared
        .execute_cancellable_with_events(&token, |_| events += 1)
        .unwrap_err();
    assert!(matches!(error.cause(), CalculationError::Cancelled(_)));
    assert_eq!(events, 0);

    for method in [HfMethod::Rhf, HfMethod::Uhf] {
        let mut hf = HfConfig::default();
        hf.method = method.into();
        let builder = CalculationBuilder::new(&geometry, &basis).with_hf(hf);
        let token = CancellationToken::new();
        let mut saw_iteration = false;
        let error = builder
            .execute_cancellable_with_events(&token, |event| match event {
                CalculationEvent::ScfIteration(_) => {
                    saw_iteration = true;
                    token.cancel();
                }
                CalculationEvent::HfCompleted(_) | CalculationEvent::CalculationCompleted(_) => {
                    panic!("cancelled SCF must not complete");
                }
                _ => {}
            })
            .unwrap_err();
        assert!(matches!(error.cause(), CalculationError::Cancelled(_)));
        assert!(saw_iteration);
    }
}

#[test]
fn cancellation_at_mp2_plan_retains_completed_hf() {
    use rustiq_core::{
        calculation::{CalculationError, CalculationEvent},
        cancellation::CancellationToken,
    };
    let geometry =
        Geometry::from_reader(&include_bytes!("data/samples/h2/molecule.xyz")[..]).unwrap();
    let basis = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    let token = CancellationToken::new();
    let result = CalculationBuilder::new(&geometry, &basis)
        .with_mp2(Mp2Config::default())
        .execute_cancellable_with_events(&token, |event| match event {
            CalculationEvent::Mp2Planned(_) => std::thread::scope(|scope| {
                scope.spawn(|| token.cancel()).join().unwrap();
            }),
            CalculationEvent::Mp2Completed { .. } | CalculationEvent::CalculationCompleted(_) => {
                panic!("cancelled MP2 must not complete");
            }
            _ => {}
        });
    let error = result.unwrap_err();
    assert!(matches!(error.cause(), CalculationError::Cancelled(_)));
    assert!(error.hf().unwrap().as_converged().is_some());
}
