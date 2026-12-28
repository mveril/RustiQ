#![allow(
    clippy::unwrap_used,
    reason = "Integration-test helpers fail immediately on invalid fixtures"
)]
use rustiq_core::{
    basis::BasisFile,
    calculation::{
        ArtifactReuseDecision, CalculationBuilder, CalculationEvent, CalculationExecution,
        ExecutionContext,
    },
    config::Mp2Config,
    molecules::Geometry,
    persistence::{AoEriArtifact, ArtifactRef, CompactEri, EriCache, RustiQData},
};

fn inputs(distance: f64) -> (Geometry, BasisFile) {
    let geometry = Geometry::from_source(
        "h2.xyz",
        &format!("2\nH2 in Bohr\nH 0 0 0\nH {distance} 0 0\n"),
    )
    .unwrap();
    let basis = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    (geometry, basis)
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[cfg_attr(
    all(not(target_family = "wasm"), feature = "experimental-stored-integral"),
    ignore = "requires portable reuse of the native stored ERI backend"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
#[allow(
    clippy::float_cmp,
    reason = "Artifact reuse must preserve identical execution results and stored values exactly"
)]
fn execute_automatically_reuses_portable_eri_and_preserves_mp2_results() {
    let (geometry, basis) = inputs(1.4);
    let original = CalculationBuilder::new(&geometry, &basis)
        .with_mp2(Mp2Config::default())
        .prepare()
        .unwrap();
    let expected = original.execute().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("h2.rustiq");
    RustiQData::from_calculation(&original)
        .unwrap()
        .write_with_eri(&path, expected.hf.ao_eri().unwrap())
        .unwrap();
    let archive_bytes = std::fs::read(&path).unwrap();
    let restored = RustiQData::open(&path)
        .unwrap()
        .prepare_calculation()
        .unwrap();
    let mut decisions = Vec::new();
    let mut eri_progress = false;
    let result = restored
        .execute_with_context(
            ExecutionContext::builder()
                .with_event(|event| match event {
                    CalculationEvent::ArtifactReuse(event) => {
                        assert_eq!(event.artifact, "ao_eri");
                        decisions.push(event.decision);
                    }
                    CalculationEvent::EriProgress(_) => eri_progress = true,
                    _ => {}
                })
                .build(),
        )
        .unwrap();
    assert_eq!(decisions, [ArtifactReuseDecision::Reused]);
    assert!(!eri_progress);
    assert_eq!(
        result.hf.summary().scf.total_energy,
        expected.hf.summary().scf.total_energy
    );
    assert_eq!(
        result.mp2.unwrap().correlation_energy,
        expected.mp2.unwrap().correlation_energy
    );

    let overridden = restored
        .run_hf_with_eri(CompactEri::try_zeroed(2, rustiq_core::config::MemoryLimit::Auto).unwrap())
        .unwrap();
    assert_eq!(overridden.ao_eri().unwrap()[(0, 0, 0, 0)], 0.0);
    let repeated = restored.execute().unwrap();
    let hf_only = restored.run_hf().unwrap();
    for indices in 0..16 {
        let index = (
            indices & 1,
            (indices >> 1) & 1,
            (indices >> 2) & 1,
            (indices >> 3) & 1,
        );
        assert_eq!(
            result.hf.ao_eri().unwrap()[index],
            repeated.hf.ao_eri().unwrap()[index]
        );
        assert_eq!(
            result.hf.ao_eri().unwrap()[index],
            hf_only.ao_eri().unwrap()[index]
        );
    }
    assert_eq!(std::fs::read(path).unwrap(), archive_bytes);
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn restored_eri_obeys_the_explicit_and_overridden_memory_budget() {
    use rustiq_core::{
        calculation::{CalculationError, EriError, HfSetupError, NumericalError},
        config::{IntegralConfig, IntegralStrategy, MemoryLimit, ResolvedIntegralBackend},
        persistence::{ArtifactError, NpyError},
    };

    let (geometry, basis) = inputs(1.4);
    let limited = MemoryLimit::Fixed(bytesize::ByteSize::b(1));
    let sufficient = MemoryLimit::Fixed(bytesize::ByteSize::b(48));
    for strategy in [IntegralStrategy::Auto, IntegralStrategy::Stored] {
        let mut integrals = IntegralConfig::default();
        integrals.strategy = strategy.into();
        let original = CalculationBuilder::new(&geometry, &basis)
            .with_integrals(integrals)
            .prepare()
            .unwrap()
            .with_eri_memory_limit(limited);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("limited.rustiq");
        let eri = CompactEri::try_zeroed(2, MemoryLimit::Auto).unwrap();
        RustiQData::from_calculation(&original)
            .unwrap()
            .write_with_eri(&path, &eri)
            .unwrap();
        let restored = RustiQData::open(path)
            .unwrap()
            .prepare_calculation()
            .unwrap();
        assert_eq!(restored.integral_config().strategy.value, strategy);
        assert_eq!(restored.integral_config().memory_limit.value, limited);
        let error = restored.run_hf().unwrap_err();
        if cfg!(feature = "direct-scf") && strategy == IntegralStrategy::Auto {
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
        } else {
            assert!(matches!(
                error.cause(),
                CalculationError::Artifact(ArtifactError::Npy(NpyError::EriMemoryLimit(
                    EriError::MemoryBudgetExceeded {
                        required: 48,
                        limit: 1
                    }
                )))
            ));
        }
        let restored = restored.with_eri_memory_limit(sufficient);
        assert_eq!(
            restored.request().integrals().memory_limit.value,
            sufficient
        );
        let hf = restored.run_hf().unwrap().into_converged().unwrap();
        assert_eq!(hf.integral_backend(), ResolvedIntegralBackend::Stored);
        assert!(hf.ao_eri().is_some());
    }
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[cfg_attr(
    all(not(target_family = "wasm"), feature = "experimental-stored-integral"),
    ignore = "requires portable reuse of the native stored ERI backend"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
#[allow(
    clippy::float_cmp,
    reason = "Artifact reuse must preserve identical execution results and stored values exactly"
)]
fn missing_eri_are_recomputed_without_implicit_staging() {
    let (geometry, basis) = inputs(1.4);
    let original = CalculationBuilder::new(&geometry, &basis)
        .prepare()
        .unwrap();
    let expected = original.execute().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("inputs-only.rustiq");
    RustiQData::from_calculation(&original)
        .unwrap()
        .write(&path)
        .unwrap();
    let archive_bytes = std::fs::read(&path).unwrap();
    let restored = RustiQData::open(&path)
        .unwrap()
        .prepare_calculation()
        .unwrap();
    let mut decisions = Vec::new();
    let mut execute = || {
        restored
            .execute_with_context(
                ExecutionContext::builder()
                    .with_event(|event| {
                        if let CalculationEvent::ArtifactReuse(event) = event {
                            decisions.push(event.decision);
                        }
                    })
                    .build(),
            )
            .unwrap()
    };
    let first = execute();
    let second = execute();
    assert_eq!(
        decisions,
        [
            ArtifactReuseDecision::Missing,
            ArtifactReuseDecision::Missing
        ]
    );
    assert_eq!(
        first.hf.summary().scf.total_energy,
        expected.hf.summary().scf.total_energy
    );
    assert_eq!(
        first.hf.summary().scf.total_energy,
        second.hf.summary().scf.total_energy
    );
    for indices in 0..16 {
        let index = (
            indices & 1,
            (indices >> 1) & 1,
            (indices >> 2) & 1,
            (indices >> 3) & 1,
        );
        assert_eq!(
            first.hf.ao_eri().unwrap()[index],
            second.hf.ao_eri().unwrap()[index]
        );
    }
    assert_eq!(std::fs::read(path).unwrap(), archive_bytes);
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[cfg_attr(
    all(not(target_family = "wasm"), feature = "experimental-stored-integral"),
    ignore = "requires portable reuse of the native stored ERI backend"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
#[allow(
    clippy::float_cmp,
    reason = "Artifact reuse must preserve identical execution results and stored values exactly"
)]
fn incompatible_artifacts_fall_back_to_the_current_calculation_and_local_cache() {
    let (source_geometry, basis) = inputs(1.4);
    let source_calculation = CalculationBuilder::new(&source_geometry, &basis)
        .prepare()
        .unwrap();
    let mut source = RustiQData::from_calculation(&source_calculation).unwrap();
    source
        .set_eri(&CompactEri::try_zeroed(2, rustiq_core::config::MemoryLimit::Auto).unwrap())
        .unwrap();
    let (geometry, _) = inputs(1.6);
    let expected = CalculationBuilder::new(&geometry, &basis)
        .execute()
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let cache_root = directory.path().join("cache");
    let calculation = CalculationBuilder::new(&geometry, &basis)
        .with_eri_cache(EriCache::new(&cache_root))
        .prepare()
        .unwrap()
        .with_reuse_data(source)
        .unwrap();
    let mut decisions = Vec::new();
    let mut cache_events = Vec::new();
    let result = calculation
        .execute_with_context(
            ExecutionContext::builder()
                .with_event(|event| match event {
                    CalculationEvent::ArtifactReuse(event) => decisions.push(event.decision),
                    CalculationEvent::EriCache(event) => cache_events.push(event.action),
                    _ => {}
                })
                .build(),
        )
        .unwrap();
    assert_eq!(decisions, [ArtifactReuseDecision::Incompatible]);
    assert_eq!(
        cache_events,
        [rustiq_core::calculation::EriCacheAction::Stored]
    );
    assert_eq!(
        result.hf.summary().scf.total_energy,
        expected.hf.summary().scf.total_energy
    );
    assert!(result.hf.ao_eri().unwrap()[(0, 0, 0, 0)] > 0.0);
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
#[allow(
    clippy::float_cmp,
    reason = "Artifact reuse must preserve identical execution results and stored values exactly"
)]
fn explicit_portable_eri_take_precedence_over_local_cache_and_computation() {
    let (geometry, basis) = inputs(1.4);
    let original = CalculationBuilder::new(&geometry, &basis)
        .prepare()
        .unwrap();
    let mut source = RustiQData::from_calculation(&original).unwrap();
    source
        .set_eri(&CompactEri::try_zeroed(2, rustiq_core::config::MemoryLimit::Auto).unwrap())
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let cache_root = directory.path().join("unused-cache");
    let calculation = CalculationBuilder::new(&geometry, &basis)
        .with_eri_cache(EriCache::new(&cache_root))
        .prepare()
        .unwrap()
        .with_reuse_data(source)
        .unwrap();
    let result = calculation.execute().unwrap();
    assert_eq!(result.hf.ao_eri().unwrap()[(0, 0, 0, 0)], 0.0);
    assert!(!cache_root.exists());
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[cfg_attr(
    all(not(target_family = "wasm"), feature = "experimental-stored-integral"),
    ignore = "requires portable reuse of the native stored ERI backend"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
#[allow(
    clippy::float_cmp,
    reason = "Artifact reuse must preserve identical execution results and stored values exactly"
)]
fn restored_open_shell_calculation_preserves_requested_units_and_resolved_method() {
    use rustiq_core::{
        config::{DiisConfig, HfConfig, MoleculeConfig, ResolvedHfMethod},
        molecules::Units,
    };
    use std::num::NonZeroU8;
    let geometry = Geometry::from_source("oh.xyz", "2\nOH\nO 0 0 0\nH 0 0 0.97\n").unwrap();
    let (_, basis) = inputs(1.4);
    let original = CalculationBuilder::new(&geometry, &basis)
        .with_molecule_config({
            let mut updated_config = MoleculeConfig::default();
            updated_config.units = Units::Angstrom;
            updated_config.multiplicity = NonZeroU8::new(2).unwrap().into();
            updated_config
        })
        .with_hf({
            let mut updated_config = HfConfig::default();
            updated_config.diis = {
                let mut updated_config = DiisConfig::default();
                updated_config.enabled = true;
                updated_config
            };
            updated_config
        })
        .prepare()
        .unwrap();
    let expected = original.execute().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("oh.rustiq");
    RustiQData::from_calculation(&original)
        .unwrap()
        .write_with_eri(&path, expected.hf.ao_eri().unwrap())
        .unwrap();
    let restored = RustiQData::open(path)
        .unwrap()
        .prepare_calculation()
        .unwrap();
    assert_eq!(restored.hf_method(), ResolvedHfMethod::Uhf);
    assert_eq!(restored.request().molecule().units, Units::Angstrom);
    assert!(restored.hf_config().diis.enabled);
    let result = restored.execute().unwrap();
    assert!(result.hf.is_converged());
    assert_eq!(
        result.hf.summary().scf.total_energy,
        expected.hf.summary().scf.total_energy
    );
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[cfg_attr(
    all(not(target_family = "wasm"), feature = "experimental-stored-integral"),
    ignore = "requires portable reuse of the native stored ERI backend"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
#[allow(
    clippy::float_cmp,
    reason = "Artifact reuse must preserve identical execution results and stored values exactly"
)]
fn resolved_spherical_ao_components_are_restored_without_renormalization() {
    let (geometry, _) = inputs(1.4);
    let mut basis_json: serde_json::Value =
        serde_json::from_slice(include_bytes!("data/sto-3g.json")).unwrap();
    basis_json["elements"]["1"]["electron_shells"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "function_type": "gto_spherical",
            "angular_momentum": [2],
            "exponents": ["0.8"],
            "coefficients": [["1.0"]]
        }));
    let basis =
        BasisFile::from_reader(serde_json::to_vec(&basis_json).unwrap().as_slice()).unwrap();
    let original = CalculationBuilder::new(&geometry, &basis)
        .prepare()
        .unwrap();
    let restored = RustiQData::from_calculation(&original)
        .unwrap()
        .prepare_calculation()
        .unwrap();
    assert_eq!(original.get_basis().nbasis(), 12);
    assert_eq!(
        restored.get_basis().overlap_ints(),
        original.get_basis().overlap_ints()
    );
    assert_eq!(
        restored.get_basis().kinetic_ints(),
        original.get_basis().kinetic_ints()
    );
    let expected = original.execute().unwrap();
    let result = restored.execute().unwrap();
    assert_eq!(
        result.hf.summary().scf.total_energy,
        expected.hf.summary().scf.total_energy
    );
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[cfg_attr(
    all(not(target_family = "wasm"), feature = "experimental-stored-integral"),
    ignore = "requires portable reuse of the native stored ERI backend"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn execution_does_not_need_temporary_artifact_storage() {
    const CHILD_ARCHIVE: &str = "RUSTIQ_TEST_READ_ONLY_EXECUTION_ARCHIVE";
    if let Some(path) = std::env::var_os(CHILD_ARCHIVE) {
        assert!(
            tempfile::tempdir().is_err(),
            "the child must not have usable temporary storage"
        );
        let path = std::path::PathBuf::from(path);
        let data = RustiQData::open(&path).unwrap();
        let publication = data.clone();
        let expected = if data.artifact_representations().count() == 0 {
            ArtifactReuseDecision::Missing
        } else {
            ArtifactReuseDecision::Reused
        };
        let prepared = data.prepare_calculation().unwrap();
        for attempt in 0..2 {
            let mut decisions = Vec::new();
            let result = prepared
                .execute_with_context(
                    ExecutionContext::builder()
                        .with_event(|event| {
                            if let CalculationEvent::ArtifactReuse(event) = event {
                                decisions.push(event.decision);
                            }
                        })
                        .build(),
                )
                .unwrap();
            assert!(result.hf.is_converged());
            assert_eq!(decisions, [expected]);
            if attempt == 0 {
                // Only the sibling archive temporary file is needed; TMPDIR remains unusable.
                publication
                    .write_with_artifacts(
                        path.with_extension("direct.rustiq"),
                        &[ArtifactRef::new::<AoEriArtifact>(
                            result.hf.ao_eri().unwrap(),
                        )],
                    )
                    .unwrap();
            }
        }
        return;
    }

    let directory = tempfile::tempdir().unwrap();
    let blocked = directory.path().join("unavailable-temporary-directory");
    std::fs::write(&blocked, b"not a directory").unwrap();
    let (geometry, basis) = inputs(1.4);
    let prepared = CalculationBuilder::new(&geometry, &basis)
        .prepare()
        .unwrap();
    let hf = prepared.run_hf().unwrap();
    for include_eri in [false, true] {
        let path = directory
            .path()
            .join(format!("source-{include_eri}.rustiq"));
        let mut data = RustiQData::from_calculation(&prepared).unwrap();
        if include_eri {
            data.write_with_eri(&path, hf.ao_eri().unwrap()).unwrap();
        } else {
            data.write(&path).unwrap();
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "execution_does_not_need_temporary_artifact_storage",
                "--nocapture",
            ])
            .env(CHILD_ARCHIVE, &path)
            .env("TMPDIR", &blocked)
            .env("TMP", &blocked)
            .env("TEMP", &blocked)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "child failed: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
