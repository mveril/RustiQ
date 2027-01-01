//! Migration baseline for the production frontend, independent of rendering and source spans.
// Component tests in parser, hf, mp2, random_config, output, and diagnostics
// already protect spans, validation, distributions, memory syntax, and round trips.
// This baseline adds the missing sample-wide assertions on production core conversion.
#![allow(
    clippy::float_cmp,
    reason = "The baseline pins literal configuration values exactly"
)]
use std::{fs, path::Path};

use rustiq_input::config::{GeometryInput, IntegralRepresentation, IntegralStrategy};

use rustiq_core::{
    config::{DensityGuessConfig, HfMethod, MemoryLimit},
    molecules::Units,
};

use super::parser::parse_runfile;

fn collect_toml_files(dir: &Path, files: &mut Vec<String>, root: &Path) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_toml_files(&path, files, root);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "toml")
        {
            files.push(
                path.strip_prefix(root)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .replace('\\', "/"),
            );
        }
    }
}

#[derive(Clone, Copy)]
struct SampleExpectation {
    path: &'static str,
    geometry: GeometryExpectation,
    basis: &'static str,
    hf_method: HfMethod,
    charge: i32,
    multiplicity: u8,
    max_iterations: usize,
    convergence_threshold: f64,
    diis: DiisExpectation,
    guess: GuessExpectation,
    mp2: Option<Mp2Expectation>,
    cache_enabled: bool,
    integral_strategy: IntegralStrategy,
}

#[derive(Clone, Copy)]
enum GeometryExpectation {
    Path(&'static str),
    InlineH2,
}

#[derive(Clone, Copy)]
struct DiisExpectation {
    enabled: bool,
    max_history: usize,
}

#[derive(Clone, Copy)]
enum GuessExpectation {
    CoreHamiltonian,
    OneElectron,
    SeededRandom,
}

#[derive(Clone, Copy)]
struct Mp2Expectation {
    frozen_orbitals: usize,
    memory_limit: MemoryLimitExpectation,
}

#[derive(Clone, Copy)]
enum MemoryLimitExpectation {
    Auto,
}

const SAMPLE_EXPECTATIONS: &[SampleExpectation] = &[
    SampleExpectation {
        path: "anthracene/cc-pvdz/calculation.toml",
        geometry: GeometryExpectation::Path("../anthracene.xyz"),
        basis: "cc-pvdz",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 1,
        max_iterations: 300,
        convergence_threshold: 1e-8,
        diis: DiisExpectation {
            enabled: true,
            max_history: 6,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: Some(Mp2Expectation {
            frozen_orbitals: 0,
            memory_limit: MemoryLimitExpectation::Auto,
        }),
        cache_enabled: true,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "benzene/cc-pvdz/calculation.toml",
        geometry: GeometryExpectation::Path("../benzene.xyz"),
        basis: "cc-pvdz",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 1,
        max_iterations: 150,
        convergence_threshold: 1e-10,
        diis: DiisExpectation {
            enabled: true,
            max_history: 10,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "cholesterol/sto-3g/calculation.toml",
        geometry: GeometryExpectation::Path("../cholesterol.xyz"),
        basis: "sto-3g",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 1,
        max_iterations: 100,
        convergence_threshold: 1e-8,
        diis: DiisExpectation {
            enabled: true,
            max_history: 8,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: Some(Mp2Expectation {
            frozen_orbitals: 0,
            memory_limit: MemoryLimitExpectation::Auto,
        }),
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "ethanol/6-31g/calculation.toml",
        geometry: GeometryExpectation::Path("../ethanol.xyz"),
        basis: "6-31g",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 1,
        max_iterations: 100,
        convergence_threshold: 1e-10,
        diis: DiisExpectation {
            enabled: true,
            max_history: 8,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "ethanol/cc-pvdz/calculation.toml",
        geometry: GeometryExpectation::Path("../ethanol.xyz"),
        basis: "cc-pvdz",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 1,
        max_iterations: 120,
        convergence_threshold: 1e-10,
        diis: DiisExpectation {
            enabled: true,
            max_history: 10,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "ethanol/sto-3g/calculation.toml",
        geometry: GeometryExpectation::Path("../ethanol.xyz"),
        basis: "sto-3g",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 1,
        max_iterations: 80,
        convergence_threshold: 1e-10,
        diis: DiisExpectation {
            enabled: true,
            max_history: 8,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "h2/6-31g/calculation.toml",
        geometry: GeometryExpectation::Path("../molecule.xyz"),
        basis: "6-31g",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 1,
        max_iterations: 100,
        convergence_threshold: 1e-8,
        diis: DiisExpectation {
            enabled: true,
            max_history: 2,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "h2/cc-pvdz/calculation.toml",
        geometry: GeometryExpectation::Path("../molecule.xyz"),
        basis: "cc-pvdz",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 1,
        max_iterations: 100,
        convergence_threshold: 1e-8,
        diis: DiisExpectation {
            enabled: true,
            max_history: 8,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "h2/cc-pvdz/mp2_calculation.toml",
        geometry: GeometryExpectation::Path("../molecule.xyz"),
        basis: "cc-pvdz",
        hf_method: HfMethod::Rhf,
        charge: 0,
        multiplicity: 1,
        max_iterations: 80,
        convergence_threshold: 1e-12,
        diis: DiisExpectation {
            enabled: true,
            max_history: 8,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: Some(Mp2Expectation {
            frozen_orbitals: 0,
            memory_limit: MemoryLimitExpectation::Auto,
        }),
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "h2/sto-3g/calculation-cache.toml",
        geometry: GeometryExpectation::Path("../molecule.xyz"),
        basis: "sto-3g",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 1,
        max_iterations: 100,
        convergence_threshold: 1e-8,
        diis: DiisExpectation {
            enabled: false,
            max_history: 6,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: None,
        cache_enabled: true,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "h2/sto-3g/calculation.toml",
        geometry: GeometryExpectation::Path("../molecule.xyz"),
        basis: "sto-3g",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 1,
        max_iterations: 100,
        convergence_threshold: 1e-8,
        diis: DiisExpectation {
            enabled: false,
            max_history: 6,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "h2/sto-3g/mp2_calculation.toml",
        geometry: GeometryExpectation::Path("../molecule.xyz"),
        basis: "sto-3g",
        hf_method: HfMethod::Rhf,
        charge: 0,
        multiplicity: 1,
        max_iterations: 100,
        convergence_threshold: 1e-8,
        diis: DiisExpectation {
            enabled: false,
            max_history: 6,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: Some(Mp2Expectation {
            frozen_orbitals: 0,
            memory_limit: MemoryLimitExpectation::Auto,
        }),
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "h2/sto-3g/uhf_h2_plus_calculation.toml",
        geometry: GeometryExpectation::Path("../molecule.xyz"),
        basis: "sto-3g",
        hf_method: HfMethod::Uhf,
        charge: 1,
        multiplicity: 2,
        max_iterations: 100,
        convergence_threshold: 1e-8,
        diis: DiisExpectation {
            enabled: false,
            max_history: 6,
        },
        guess: GuessExpectation::OneElectron,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "h2o/6-31g/calculation.toml",
        geometry: GeometryExpectation::Path("../h2o.xyz"),
        basis: "6-31g",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 1,
        max_iterations: 100,
        convergence_threshold: 1e-8,
        diis: DiisExpectation {
            enabled: true,
            max_history: 6,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "h2o/6-31g/mp2_calculation.toml",
        geometry: GeometryExpectation::Path("../h2o.xyz"),
        basis: "6-31g",
        hf_method: HfMethod::Rhf,
        charge: 0,
        multiplicity: 1,
        max_iterations: 80,
        convergence_threshold: 1e-12,
        diis: DiisExpectation {
            enabled: true,
            max_history: 6,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: Some(Mp2Expectation {
            frozen_orbitals: 0,
            memory_limit: MemoryLimitExpectation::Auto,
        }),
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "h2o/cc-pvdz/calculation.toml",
        geometry: GeometryExpectation::Path("../h2o.xyz"),
        basis: "cc-pvdz",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 1,
        max_iterations: 100,
        convergence_threshold: 1e-8,
        diis: DiisExpectation {
            enabled: true,
            max_history: 8,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "h2o/sto-3g/calculation.toml",
        geometry: GeometryExpectation::Path("../h2o.xyz"),
        basis: "sto-3g",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 1,
        max_iterations: 100,
        convergence_threshold: 1e-8,
        diis: DiisExpectation {
            enabled: false,
            max_history: 6,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "oh/sto-3g/calculation.toml",
        geometry: GeometryExpectation::Path("../oh.xyz"),
        basis: "sto-3g",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 2,
        max_iterations: 100,
        convergence_threshold: 1e-5,
        diis: DiisExpectation {
            enabled: true,
            max_history: 6,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "oh/sto-3g/mp2_calculation.toml",
        geometry: GeometryExpectation::Path("../oh.xyz"),
        basis: "sto-3g",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 2,
        max_iterations: 100,
        convergence_threshold: 1e-10,
        diis: DiisExpectation {
            enabled: true,
            max_history: 6,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: Some(Mp2Expectation {
            frozen_orbitals: 0,
            memory_limit: MemoryLimitExpectation::Auto,
        }),
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "lih/6-31g/calculation.toml",
        geometry: GeometryExpectation::Path("../lih.xyz"),
        basis: "6-31g",
        hf_method: HfMethod::Rhf,
        charge: 0,
        multiplicity: 1,
        max_iterations: 100,
        convergence_threshold: 1e-12,
        diis: DiisExpectation {
            enabled: true,
            max_history: 8,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "co/sto-3g/calculation.toml",
        geometry: GeometryExpectation::Path("../co.xyz"),
        basis: "sto-3g",
        hf_method: HfMethod::Rhf,
        charge: 0,
        multiplicity: 1,
        max_iterations: 100,
        convergence_threshold: 1e-12,
        diis: DiisExpectation {
            enabled: true,
            max_history: 8,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "co/sto-3g/mp2_calculation.toml",
        geometry: GeometryExpectation::Path("../co.xyz"),
        basis: "sto-3g",
        hf_method: HfMethod::Rhf,
        charge: 0,
        multiplicity: 1,
        max_iterations: 100,
        convergence_threshold: 1e-12,
        diis: DiisExpectation {
            enabled: true,
            max_history: 8,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: Some(Mp2Expectation {
            frozen_orbitals: 0,
            memory_limit: MemoryLimitExpectation::Auto,
        }),
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "h2o/cc-pvdz/mp2_calculation.toml",
        geometry: GeometryExpectation::Path("../h2o.xyz"),
        basis: "cc-pvdz",
        hf_method: HfMethod::Rhf,
        charge: 0,
        multiplicity: 1,
        max_iterations: 80,
        convergence_threshold: 1e-12,
        diis: DiisExpectation {
            enabled: true,
            max_history: 6,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: Some(Mp2Expectation {
            frozen_orbitals: 0,
            memory_limit: MemoryLimitExpectation::Auto,
        }),
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "oh/6-31g/calculation.toml",
        geometry: GeometryExpectation::Path("../oh.xyz"),
        basis: "6-31g",
        hf_method: HfMethod::Uhf,
        charge: 0,
        multiplicity: 2,
        max_iterations: 100,
        convergence_threshold: 1e-12,
        diis: DiisExpectation {
            enabled: true,
            max_history: 8,
        },
        guess: GuessExpectation::SeededRandom,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "oh/6-31g/mp2_calculation.toml",
        geometry: GeometryExpectation::Path("../oh.xyz"),
        basis: "6-31g",
        hf_method: HfMethod::Uhf,
        charge: 0,
        multiplicity: 2,
        max_iterations: 100,
        convergence_threshold: 1e-12,
        diis: DiisExpectation {
            enabled: true,
            max_history: 8,
        },
        guess: GuessExpectation::SeededRandom,
        mp2: Some(Mp2Expectation {
            frozen_orbitals: 0,
            memory_limit: MemoryLimitExpectation::Auto,
        }),
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "benzene/sto-3g/calculation.toml",
        geometry: GeometryExpectation::Path("../benzene.xyz"),
        basis: "sto-3g",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 1,
        max_iterations: 150,
        convergence_threshold: 1e-10,
        diis: DiisExpectation {
            enabled: true,
            max_history: 10,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "benzene/def2-tzvpd/calculation.toml",
        geometry: GeometryExpectation::Path("../benzene.xyz"),
        basis: "def2-tzvpd",
        hf_method: HfMethod::Rhf,
        charge: 0,
        multiplicity: 1,
        max_iterations: 150,
        convergence_threshold: 1e-6,
        diis: DiisExpectation {
            enabled: true,
            max_history: 10,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "chorismic-acid/cc-pvdz/calculation.toml",
        geometry: GeometryExpectation::Path("molecule.xyz"),
        basis: "cc-pvdz",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 1,
        max_iterations: 100,
        convergence_threshold: 1e-8,
        diis: DiisExpectation {
            enabled: true,
            max_history: 6,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Stored,
    },
    SampleExpectation {
        path: "chorismic-acid/def2-tzvp/calculation.toml",
        geometry: GeometryExpectation::Path("molecule.xyz"),
        basis: "def2-tzvp",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 1,
        max_iterations: 100,
        convergence_threshold: 1e-8,
        diis: DiisExpectation {
            enabled: true,
            max_history: 6,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Stored,
    },
    SampleExpectation {
        path: "h2/sto-3g/density-fitting.toml",
        geometry: GeometryExpectation::Path("../molecule.xyz"),
        basis: "sto-3g",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 1,
        max_iterations: 100,
        convergence_threshold: 1e-8,
        diis: DiisExpectation {
            enabled: false,
            max_history: 6,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: Some(Mp2Expectation {
            frozen_orbitals: 0,
            memory_limit: MemoryLimitExpectation::Auto,
        }),
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "oh/sto-3g/density-fitting.toml",
        geometry: GeometryExpectation::Path("../oh.xyz"),
        basis: "sto-3g",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 2,
        max_iterations: 100,
        convergence_threshold: 1e-9,
        diis: DiisExpectation {
            enabled: true,
            max_history: 6,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: Some(Mp2Expectation {
            frozen_orbitals: 0,
            memory_limit: MemoryLimitExpectation::Auto,
        }),
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
    SampleExpectation {
        path: "h2/sto-3g/inline.toml",
        geometry: GeometryExpectation::InlineH2,
        basis: "sto-3g",
        hf_method: HfMethod::Auto,
        charge: 0,
        multiplicity: 1,
        max_iterations: 100,
        convergence_threshold: 1e-8,
        diis: DiisExpectation {
            enabled: false,
            max_history: 6,
        },
        guess: GuessExpectation::CoreHamiltonian,
        mp2: None,
        cache_enabled: false,
        integral_strategy: IntegralStrategy::Auto,
    },
];

#[rstest::rstest]
#[case::anthracene(0)]
#[case::benzene(1)]
#[case::benzene_def2_tzvpd(26)]
#[case::cholesterol(2)]
#[case::ethanol_6_31g(3)]
#[case::ethanol_cc_pvdz(4)]
#[case::ethanol_sto_3g(5)]
#[case::h2_6_31g(6)]
#[case::h2_cc_pvdz(7)]
#[case::h2_cc_pvdz_mp2(8)]
#[case::h2_cache(9)]
#[case::h2_sto_3g(10)]
#[case::h2_sto_3g_mp2(11)]
#[case::h2_plus(12)]
#[case::h2o_6_31g(13)]
#[case::h2o_6_31g_mp2(14)]
#[case::h2o_cc_pvdz(15)]
#[case::h2o_sto_3g(16)]
#[case::oh_sto_3g(17)]
#[case::oh_sto_3g_mp2(18)]
#[case::new_reference_0(19)]
#[case::new_reference_1(20)]
#[case::new_reference_2(21)]
#[case::new_reference_3(22)]
#[case::new_reference_4(23)]
#[case::new_reference_5(24)]
#[case::benzene_sto_3g(25)]
#[case::david_302(27)]
#[case::david_303(28)]
#[case::h2_density_fitting(29)]
#[case::oh_density_fitting(30)]
#[case::h2_inline(31)]
fn every_valid_sample_has_expected_scientific_configuration(#[case] case: usize) {
    let expected = SAMPLE_EXPECTATIONS[case];
    let file = expected.path;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples");
    let source = fs::read_to_string(root.join(file)).unwrap();
    let parsed = parse_runfile(file, &source).unwrap_or_else(|error| panic!("{file}: {error:?}"));

    match (&parsed.runfile.molecule.geometry, expected.geometry) {
        (GeometryInput::Path(actual), GeometryExpectation::Path(expected)) => {
            assert_eq!(actual, Path::new(expected));
        }
        (GeometryInput::Inline(actual), GeometryExpectation::InlineH2) => {
            assert_eq!(actual.comment, "H2");
            assert_eq!(actual.atoms.len(), 2);
            let (first_element, first_position) = actual.atoms[0].components().unwrap();
            let (second_element, second_position) = actual.atoms[1].components().unwrap();
            assert_eq!(first_element.as_str(), Some("H"));
            assert_eq!(second_element.as_u64(), Some(1));
            for (position, z) in [(first_position, -0.37), (second_position, 0.37)] {
                assert_eq!(position.len(), 3);
                for (coordinate, expected) in position.iter().zip([0.0, 0.0, z]) {
                    assert_eq!(coordinate.as_f64(), Some(expected));
                }
            }
        }
        _ => panic!("Unexpected geometry in {file}"),
    }
    assert_eq!(parsed.runfile.basis.name, expected.basis);
    assert_eq!(parsed.molecule_config.units, Units::Angstrom);
    assert_eq!(parsed.molecule_config.charge.value, expected.charge);
    assert_eq!(
        parsed.molecule_config.multiplicity.value.get(),
        expected.multiplicity
    );
    let hf = parsed
        .hf_config
        .as_ref()
        .expect("All current samples request HF");
    assert_eq!(hf.method.value, expected.hf_method);
    assert_eq!(hf.max_iterations.get(), expected.max_iterations);
    assert_eq!(
        hf.convergence_threshold.into_inner(),
        expected.convergence_threshold
    );
    assert_eq!(hf.diis.enabled, expected.diis.enabled);
    assert_eq!(
        hf.diis.max_history.value.into_inner(),
        expected.diis.max_history
    );
    assert_eq!(
        hf.orthogonalization
            .linear_dependency_threshold
            .value
            .into_inner(),
        1e-8
    );
    match (expected.guess, hf.guess.value) {
        (GuessExpectation::OneElectron, DensityGuessConfig::OneElectron { perturbation: None })
        | (
            GuessExpectation::CoreHamiltonian,
            DensityGuessConfig::CoreHamiltonian { perturbation: None },
        ) => {}
        (GuessExpectation::SeededRandom, DensityGuessConfig::Random { config }) => {
            assert_eq!(config.random.seed, Some(42));
        }
        (_, guess) => panic!("Unexpected density guess: {guess:?}"),
    }
    match (expected.mp2, &parsed.mp2_config) {
        (None, None) => {}
        (Some(expected), Some(config)) => {
            assert_eq!(config.frozen_orbitals.value, expected.frozen_orbitals);
            match (expected.memory_limit, config.memory_limit.value) {
                (MemoryLimitExpectation::Auto, MemoryLimit::Auto) => {}
                _ => panic!(
                    "Unexpected MP2 memory limit: {:?}",
                    config.memory_limit.value
                ),
            }
        }
        _ => panic!("MP2 presence differs from the expected configuration"),
    }
    assert_eq!(
        parsed
            .integral_config
            .schwarz_threshold
            .value
            .unwrap()
            .into_inner(),
        1e-12
    );
    let integrals = &parsed.runfile.integrals;
    assert_eq!(integrals.strategy, expected.integral_strategy);
    let auxiliary_basis = match expected.path {
        "chorismic-acid/cc-pvdz/calculation.toml" => Some("cc-pvdz-jkfit"),
        "chorismic-acid/def2-tzvp/calculation.toml" => Some("def2-universal-jkfit"),
        path if path.ends_with("/density-fitting.toml") => Some("6-31g"),
        _ => None,
    };
    let representation = if auxiliary_basis.is_some() {
        IntegralRepresentation::DensityFitting
    } else {
        IntegralRepresentation::Conventional
    };
    assert_eq!(integrals.representation, representation);
    assert_eq!(integrals.auxiliary_basis.as_deref(), auxiliary_basis);
    assert_eq!(parsed.runfile.cache.enabled, expected.cache_enabled);
}

const POST_SCF_SAMPLE: &str = "h2/sto-3g/postscf.toml";

#[test]
fn post_scf_sample_has_expected_mp2_configuration() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("samples")
        .join(POST_SCF_SAMPLE);
    let source = std::fs::read_to_string(path).unwrap();
    let config = super::parser::parse_post_scf(POST_SCF_SAMPLE, &source).unwrap();
    let mp2 = config.mp2.unwrap();
    assert_eq!(mp2.frozen_orbitals.value, 0);
    assert_eq!(
        mp2.memory_limit.value,
        rustiq_core::config::MemoryLimit::Fixed(bytesize::ByteSize::gib(1))
    );
}

#[test]
fn valid_sample_set_matches_baseline_cases() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples");
    let mut actual_files = Vec::new();
    collect_toml_files(&root, &mut actual_files, &root);
    actual_files.retain(|path| path != "invalid_diagnostics.toml");
    actual_files.sort();
    let mut covered_files: Vec<_> = SAMPLE_EXPECTATIONS
        .iter()
        .map(|case| case.path.to_owned())
        .collect();
    covered_files.push(POST_SCF_SAMPLE.to_owned());
    covered_files.sort();
    assert_eq!(
        actual_files, covered_files,
        "Every valid sample needs explicit semantic expectations"
    );
}

#[test]
fn omitted_hf_is_resolved_before_core_conversion() {
    // The legacy syntax retains omission; the production resolved boundary materializes HF.
    let parsed = parse_runfile("omitted-hf.toml", "[basis]\nname = \"sto-3g\"\n").unwrap();
    assert!(parsed.runfile.method.hf.is_none());
    let hf = parsed.hf_config.unwrap();
    assert_eq!(hf.method.value, HfMethod::Auto);
    assert_eq!(hf.max_iterations.get(), 100);
    assert!(hf.method.span.is_none());
    assert!(parsed.mp2_config.is_none());
    assert_eq!(
        parsed.runfile.molecule.geometry.path(),
        Some(Path::new("./molecule.xyz"))
    );
    assert_eq!(parsed.molecule_config.units, Units::Angstrom);
}
