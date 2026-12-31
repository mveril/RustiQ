use super::*;
use crate::{molecules::Units, test_utils};
use std::num::NonZeroU8;

fn reference_case(path: &str, charge: i32, diis: bool) -> (Spin<usize>, f64) {
    use crate::{
        calculation::CalculationBuilder,
        config::{HfMethod, MoleculeConfig},
    };
    let geometry = test_utils::load_sample_geometry_in_bohr(path);
    let basis = test_utils::load_minimal_basis_file();
    let molecule = MoleculeConfig {
        units: Units::Bohr,
        charge: charge.into(),
        multiplicity: NonZeroU8::new(2).unwrap().into(),
        ..MoleculeConfig::default()
    };
    let mut config = HfConfig {
        method: HfMethod::Rohf.into(),
        ..HfConfig::default()
    };
    config.diis.enabled = diis;
    let result = CalculationBuilder::new(&geometry, &basis)
        .with_molecule_config(molecule)
        .with_hf(config)
        .prepare()
        .unwrap()
        .run_hf()
        .unwrap()
        .into_converged()
        .unwrap()
        .into_restricted_open_shell()
        .unwrap();
    (
        *result.occupied_orbitals(),
        result.summary().scf.total_energy,
    )
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn one_electron_matches_pyscf() {
    let (occupations, energy) = reference_case("samples/h2/molecule.xyz", 1, false);
    assert_eq!(occupations, Spin::new(1, 0));
    assert!((energy - (-0.538_205_448_344_553_5)).abs() < 1e-8);
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn hydroxyl_matches_pyscf_rohf() {
    let (occupations, energy) = reference_case("samples/oh/oh.xyz", 0, true);
    assert_eq!(occupations, Spin::new(5, 4));
    assert!((energy - (-74.361_561_957_932_8)).abs() < 5e-8, "{energy}");
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn open_shell_uses_alpha_energy_after_filling_closed_orbitals() {
    let effective = DVector::from_vec(vec![-10.0, -0.2, 0.1, 0.5]);
    let alpha = DVector::from_vec(vec![-9.0, -0.5, -0.8, 0.6]);
    assert_eq!(
        occupation_order(&effective, Some(&alpha), Spin::new(2, 1)),
        vec![0, 2, 1, 3]
    );
    assert_eq!(
        occupation_order(&effective, None, Spin::new(2, 1)),
        vec![0, 1, 2, 3]
    );
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn high_spin_pyscf_references_and_projector_invariants() {
    use crate::{
        basis::BasisFile,
        calculation::CalculationBuilder,
        config::{HfMethod, MoleculeConfig},
        molecules::Geometry,
    };
    // PySCF 2.15.1, ROHF/STO-3G in angstrom, conv_tol=1e-12.
    // Energy tolerances allow the independently tabulated STO-3G coefficients
    // and degenerate rotations; orthonormality and populations do not.
    let cases = [
        ("H", "1\nH\nH 0 0 0\n", 2, Spin::new(1, 0), -0.466_581_850),
        (
            "Li",
            "1\nLi\nLi 0 0 0\n",
            2,
            Spin::new(2, 1),
            -7.315_525_981,
        ),
        (
            "OH",
            "2\nOH\nO 0 0 0\nH 0 0 .970\n",
            2,
            Spin::new(5, 4),
            -74.361_561_958,
        ),
        (
            "CH3",
            "4\nCH3\nC 0 0 0\nH 1.08 0 0\nH -.54 .9353 0\nH -.54 -.9353 0\n",
            2,
            Spin::new(5, 4),
            -39.072_117_199,
        ),
        (
            "O2",
            "2\nO2\nO 0 0 0\nO 0 0 1.21\n",
            3,
            Spin::new(9, 7),
            -147.632_274_661,
        ),
        ("N", "1\nN\nN 0 0 0\n", 4, Spin::new(5, 2), -53.719_010_163),
        (
            "H2O",
            "3\nH2O\nO 0 0 0\nH .758 0 .587\nH -.758 0 .587\n",
            1,
            Spin::new(5, 5),
            -74.963_150_318,
        ),
    ];
    let basis =
        BasisFile::from_reader(&include_bytes!("../../../../tests/data/rohf-sto-3g.json")[..])
            .unwrap();
    for (name, xyz, multiplicity, expected, energy) in cases {
        let geometry = Geometry::from_source(name, xyz).unwrap();
        let prepared = CalculationBuilder::new(&geometry, &basis)
            .with_molecule_config(MoleculeConfig {
                units: Units::Angstrom,
                multiplicity: NonZeroU8::new(multiplicity).unwrap().into(),
                ..MoleculeConfig::default()
            })
            .with_hf(HfConfig {
                method: HfMethod::Rohf.into(),
                ..HfConfig::default()
            })
            .prepare()
            .unwrap();
        let solution = prepared
            .run_hf()
            .unwrap()
            .into_converged()
            .unwrap_or_else(|_| panic!("{name} did not converge"))
            .into_restricted_open_shell()
            .unwrap();
        let scf = &solution.summary().scf;
        assert_eq!(*solution.occupied_orbitals(), expected, "{name}");
        assert!(
            (scf.total_energy - energy).abs() < 5e-7,
            "{name}: {}",
            scf.total_energy
        );
        assert!(scf.residual_norm < 1e-8, "{name}");
        let overlap = prepared.get_basis().overlap_ints();
        let c = solution.mo_coefficients();
        let metric = c.transpose() * &overlap * c;
        assert!(
            (metric - DMatrix::identity(c.ncols(), c.ncols())).norm() < 1e-8,
            "{name}"
        );
        let density = expected.map(|n| {
            let occupied = c.columns(0, n);
            occupied * occupied.transpose()
        });
        assert!(
            (&density.alpha * &overlap * &density.beta - &density.beta).norm() < 1e-8,
            "{name}"
        );
        let diagnostics = scf.spin.as_ref().unwrap();
        let spin = f64::from(multiplicity - 1) * 0.5;
        assert!(
            (diagnostics.s_squared - spin * (spin + 1.0)).abs() < 1e-12,
            "{name}"
        );
        assert!(diagnostics.spin_contamination.abs() < 1e-12, "{name}");
    }
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn iteration_limit_does_not_produce_converged_solution() {
    use crate::{calculation::CalculationBuilder, config::HfMethod};
    use std::num::NonZeroUsize;
    let geometry = test_utils::load_sample_geometry("samples/oh/oh.xyz");
    let basis = test_utils::load_minimal_basis_file();
    let prepared = CalculationBuilder::new(&geometry, &basis)
        .with_molecule_config(crate::config::MoleculeConfig {
            multiplicity: NonZeroU8::new(2).unwrap().into(),
            units: Units::Angstrom,
            ..Default::default()
        })
        .with_hf(HfConfig {
            method: HfMethod::Rohf.into(),
            max_iterations: NonZeroUsize::new(1).unwrap(),
            ..HfConfig::default()
        })
        .prepare()
        .unwrap();
    assert!(prepared.run_hf().unwrap().into_converged().is_err());
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn closed_shell_limit_and_invalid_spin_and_mp2_settings() {
    use crate::{
        calculation::{CalculationBuilder, CalculationError},
        config::{HfMethod, MoleculeConfig, Mp2Config},
        mp2::Mp2Error,
    };
    let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
    let basis = test_utils::load_minimal_basis_file();
    let builder = |method: HfMethod| {
        CalculationBuilder::new(&geometry, &basis).with_hf(HfConfig {
            method: method.into(),
            ..HfConfig::default()
        })
    };
    let closed_reference = builder(HfMethod::Rhf)
        .prepare()
        .unwrap()
        .run_hf()
        .unwrap()
        .into_converged()
        .unwrap()
        .into_restricted()
        .unwrap();
    let open_reference = builder(HfMethod::Rohf)
        .prepare()
        .unwrap()
        .run_hf()
        .unwrap()
        .into_converged()
        .unwrap()
        .into_restricted_open_shell()
        .unwrap();
    assert!(
        (closed_reference.summary().scf.total_energy - open_reference.summary().scf.total_energy)
            .abs()
            < 1e-10
    );
    let config = Mp2Config::default();
    assert!(
        (closed_reference.mp2(config).unwrap().correlation_energy
            - open_reference.mp2(config).unwrap().correlation_energy)
            .abs()
            < 1e-10
    );
    let invalid = Mp2Config {
        frozen_orbitals: 2.into(),
        ..config
    };
    assert!(matches!(
        open_reference.mp2(invalid).unwrap_err().cause(),
        CalculationError::Mp2 {
            error: Mp2Error::InvalidFrozenOrbitalCount { .. },
            ..
        }
    ));
    let invalid = builder(HfMethod::Rohf).with_molecule_config(MoleculeConfig {
        multiplicity: NonZeroU8::new(2).unwrap().into(),
        ..MoleculeConfig::default()
    });
    assert!(invalid.prepare().is_err());
}

#[cfg(feature = "direct-scf")]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn direct_rohf_mbpt2_matches_stored_for_open_shell() {
    use crate::config::{IntegralConfig, IntegralStrategy};

    let run = |strategy: IntegralStrategy| {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/oh/oh.xyz");
        let basis = test_utils::load_minimal_basis_file();
        open_shell_builder(&geometry, &basis)
            .with_integrals(IntegralConfig {
                strategy: strategy.into(),
                ..IntegralConfig::default()
            })
            .prepare()
            .unwrap()
            .run_hf()
            .unwrap()
            .into_converged()
            .unwrap()
            .into_restricted_open_shell()
            .unwrap()
    };
    let stored = run(IntegralStrategy::Stored);
    let direct = run(IntegralStrategy::Direct);
    assert_eq!(*direct.occupied_orbitals(), Spin::new(5, 4));
    assert!(direct.ao_eri().is_none());
    assert!((stored.summary().scf.total_energy - direct.summary().scf.total_energy).abs() < 1e-8);
    for frozen in [0, 1] {
        let config = crate::config::Mp2Config {
            frozen_orbitals: frozen.into(),
            ..Default::default()
        };
        assert!(
            (stored.mp2(config).unwrap().correlation_energy
                - direct.mp2(config).unwrap().correlation_energy)
                .abs()
                < 1e-8
        );
    }
    let low_budget = crate::config::Mp2Config {
        memory_limit: crate::config::MemoryLimit::Fixed(bytesize::ByteSize::b(1)).into(),
        ..Default::default()
    };
    let failure = direct.mp2(low_budget).unwrap_err();
    assert!(matches!(
        failure.cause(),
        crate::calculation::CalculationError::Mp2 {
            error: crate::mp2::Mp2Error::InsufficientMemory { .. },
            ..
        }
    ));
    assert!(failure.hf().is_some());
    let cancellation = crate::cancellation::CancellationTokenSource::new();
    let context = crate::calculation::ExecutionContext::builder()
        .with_token(cancellation.token())
        .with_event(|event| {
            if matches!(event, crate::calculation::CalculationEvent::Mp2Planned(_)) {
                cancellation.cancel();
            }
        })
        .build();
    let failure = direct
        .mp2_with_context(crate::config::Mp2Config::default(), context)
        .unwrap_err();
    assert!(matches!(
        failure.cause(),
        crate::calculation::CalculationError::Cancelled(_)
    ));
    assert!(failure.hf().is_some());
}

#[cfg(any(feature = "direct-scf", feature = "density-fitting"))]
fn open_shell_builder<'a>(
    geometry: &'a crate::molecules::Geometry,
    basis: &'a crate::basis::BasisFile,
) -> crate::calculation::CalculationBuilder<'a> {
    use crate::config::{HfMethod, MoleculeConfig};
    let mut hf = HfConfig {
        method: HfMethod::Rohf.into(),
        ..Default::default()
    };
    hf.diis.enabled = true;
    crate::calculation::CalculationBuilder::new(geometry, basis)
        .with_molecule_config(MoleculeConfig {
            units: Units::Bohr,
            multiplicity: NonZeroU8::new(2).unwrap().into(),
            ..Default::default()
        })
        .with_hf(hf)
}

#[cfg(feature = "density-fitting")]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn fitted_rohf_mbpt2_feature_contract() {
    use crate::{basis::DensityFittingBasis, config::Mp2Config};
    let geometry = test_utils::load_sample_geometry_in_bohr("samples/oh/oh.xyz");
    let basis = test_utils::load_minimal_basis_file();
    let hf = open_shell_builder(&geometry, &basis)
        .with_density_fitting(DensityFittingBasis::for_jk(&basis).unwrap())
        .prepare()
        .unwrap()
        .run_hf()
        .unwrap()
        .into_converged()
        .unwrap()
        .into_restricted_open_shell()
        .unwrap();
    assert_eq!(*hf.occupied_orbitals(), Spin::new(5, 4));
    assert!(hf.ao_eri().is_none());
    // Independent PySCF DF-JK Focks and NumPy conventional doubles, with
    // identical STO-3G orbital and test-only auxiliary basis data.
    assert!((hf.summary().scf.total_energy - (-74.256_788_903_564_04)).abs() < 5e-7);
    #[cfg(feature = "direct-scf")]
    for (frozen, reference) in [(0, -0.016_570_252_451_46), (1, -0.016_515_365_352_55)] {
        let config = Mp2Config {
            frozen_orbitals: frozen.into(),
            ..Default::default()
        };
        assert!((hf.mp2(config).unwrap().correlation_energy - reference).abs() < 5e-7);
    }
    #[cfg(not(feature = "direct-scf"))]
    {
        let error = hf.mp2(Mp2Config::default()).unwrap_err();
        assert!(matches!(
            error.cause(),
            crate::calculation::CalculationError::Mp2 {
                error: crate::mp2::Mp2Error::DirectRequiredAfterDensityFitting,
                ..
            }
        ));
        assert!(error.hf().is_some());
    }
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn diis_converges_difficult_cn_doublet() {
    use crate::{
        basis::BasisFile,
        calculation::CalculationBuilder,
        config::{HfMethod, MoleculeConfig},
        molecules::Geometry,
    };
    let geometry = Geometry::from_source("cn", "2\nCN\nC 0 0 0\nN 0 0 1.17\n").unwrap();
    let basis =
        BasisFile::from_reader(&include_bytes!("../../../../tests/data/rohf-sto-3g.json")[..])
            .unwrap();
    let mut config = HfConfig {
        method: HfMethod::Rohf.into(),
        ..HfConfig::default()
    };
    config.diis.enabled = true;
    let solution = CalculationBuilder::new(&geometry, &basis)
        .with_molecule_config(MoleculeConfig {
            units: Units::Angstrom,
            multiplicity: NonZeroU8::new(2).unwrap().into(),
            ..MoleculeConfig::default()
        })
        .with_hf(config)
        .prepare()
        .unwrap()
        .run_hf()
        .unwrap()
        .into_converged()
        .unwrap()
        .into_restricted_open_shell()
        .unwrap();
    assert_eq!(*solution.occupied_orbitals(), Spin::new(7, 6));
    assert!((solution.summary().scf.total_energy - (-90.997_470_368_131_79)).abs() < 5e-7);
}
