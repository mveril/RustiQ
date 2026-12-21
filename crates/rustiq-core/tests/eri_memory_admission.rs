use rustiq_core::{
    basis::BasisFile,
    calculation::{CalculationBuilder, CalculationError, EriError, HfSetupError},
    config::{IntegralConfig, IntegralStrategy, MemoryLimit},
    molecules::Geometry,
};

const PAYLOAD: u64 = 48;
const WORKSPACE: u64 = 201_350_784;

fn h2() -> (Geometry, BasisFile) {
    (
        Geometry::from_source("h2.xyz", "2\nH2\nH 0 0 0\nH 1.4 0 0\n").expect("valid H2 geometry"),
        BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..])
            .expect("valid STO-3G basis fixture"),
    )
}

fn config(strategy: IntegralStrategy, budget: u64) -> IntegralConfig {
    let mut config = IntegralConfig::default();
    config.strategy = strategy.into();
    config.memory_limit = MemoryLimit::Fixed(bytesize::ByteSize::b(budget)).into();
    config
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn stored_admission_boundaries() {
    let (geometry, basis) = h2();
    let run = |strategy, budget| {
        CalculationBuilder::new(&geometry, &basis)
            .with_integrals(config(strategy, budget))
            .prepare()
            .unwrap()
            .run_hf()
    };
    let experimental = cfg!(feature = "experimental-stored-integral");
    let direct = cfg!(feature = "direct-scf");
    // STO-3G H2 has two shells, six primitives and six packed f64 values.
    let minimum = PAYLOAD + if experimental { WORKSPACE } else { 0 };
    for budget in [minimum, minimum + 1] {
        for strategy in [IntegralStrategy::Stored, IntegralStrategy::Auto] {
            assert!(run(strategy, budget).unwrap().ao_eri().is_some());
        }
    }

    let assert_rejected = |strategy, budget, expected| {
        let Err(error) = run(strategy, budget) else {
            panic!("unexpected admission with a {budget}-byte budget");
        };
        assert!(matches!(
            error.cause(),
            CalculationError::HfSetup {
                error: HfSetupError::ElectronRepulsion(actual),
                ..
            } if *actual == expected
        ));
    };
    for budget in [PAYLOAD - 1, PAYLOAD, minimum - 1]
        .into_iter()
        .filter(|&budget| budget < minimum)
    {
        let expected = || {
            if budget < PAYLOAD {
                EriError::MemoryBudgetExceeded {
                    required: PAYLOAD,
                    limit: budget,
                }
            } else {
                EriError::StoredBackendMemoryBudgetExceeded {
                    required: u128::from(minimum),
                    payload: PAYLOAD,
                    limit: budget,
                }
            }
        };
        assert_rejected(IntegralStrategy::Stored, budget, expected());
        if !direct {
            assert_rejected(IntegralStrategy::Auto, budget, expected());
        }
    }

    if experimental && direct {
        // This admits Direct HF and the compact payload, but misses the
        // experimental stored estimate by one byte.
        assert!(run(IntegralStrategy::Auto, minimum - 1)
            .unwrap()
            .ao_eri()
            .is_none());
    }
    if direct {
        assert!(run(IntegralStrategy::Direct, WORKSPACE)
            .unwrap()
            .ao_eri()
            .is_none());
    } else {
        let Err(error) = run(IntegralStrategy::Direct, minimum) else {
            panic!("direct HF was built without its Cargo feature");
        };
        assert!(matches!(
            error.cause(),
            CalculationError::HfSetup {
                error: HfSetupError::Numerical(cause),
                ..
            } if cause.to_string() == "direct HF is unavailable in this build"
        ));
    }
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn auto_preserves_cancellation_during_stored_build() {
    use rustiq_core::{
        calculation::{CalculationEvent, EriProgress, ExecutionContext},
        cancellation::CancellationTokenSource,
    };

    let (geometry, basis) = h2();
    let prepared = CalculationBuilder::new(&geometry, &basis)
        .with_integrals(config(IntegralStrategy::Auto, PAYLOAD + WORKSPACE))
        .prepare()
        .unwrap();
    let source = CancellationTokenSource::new();
    let context = ExecutionContext::builder()
        .with_token(source.token())
        .with_event(|event| {
            if matches!(
                event,
                CalculationEvent::EriProgress(EriProgress::Started { .. })
            ) {
                source.cancel();
            }
        })
        .build();
    let Err(error) = prepared.run_hf_with_context(context) else {
        panic!("cancelled ERI construction completed");
    };
    assert!(error.is_cancelled(), "{error}");
}
