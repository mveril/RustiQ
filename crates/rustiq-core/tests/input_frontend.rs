#![cfg(feature = "input")]

use rustiq_core::{
    config::{HfConfig, IntegralConfig, MemoryLimit, Mp2Config},
    input::parse_toml,
};

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify converted scientific values"
)]
fn convert_resolved_options_as_a_consumer() -> Result<(), Box<dyn std::error::Error>> {
    let input = parse_toml(
        "input.toml",
        "[basis]\nname = 'sto-3g'\n[molecule]\ncharge = 1\n[method.mp2]\nmemory_limit = '513 B'\n",
    )?;
    let calculation = input.single_calculation()?;
    assert_eq!(
        rustiq_core::config::MoleculeConfig::from(&calculation.molecule)
            .charge
            .value,
        1
    );
    HfConfig::try_from(&calculation.method.hf)?;
    IntegralConfig::try_from(&calculation.integrals)?;
    let mp2 = calculation.method.mp2.as_ref().ok_or("missing MP2")?;
    assert_eq!(
        Mp2Config::try_from(mp2)?.memory_limit.value,
        MemoryLimit::Fixed(bytesize::ByteSize::b(513))
    );
    Ok(())
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
#[allow(
    clippy::panic_in_result_fn,
    reason = "The test asserts the converted budget"
)]
fn integral_memory_limit_is_parsed_and_converted() -> Result<(), Box<dyn std::error::Error>> {
    let input = parse_toml(
        "input.toml",
        "[basis]\nname = 'sto-3g'\n[integrals]\nmemory_limit = '513 B'\n",
    )?;
    let config = IntegralConfig::try_from(&input.single_calculation()?.integrals)?;
    assert_eq!(
        config.memory_limit.value,
        MemoryLimit::Fixed(bytesize::ByteSize::b(513))
    );
    assert!(parse_toml(
        "invalid.toml",
        "[basis]\nname = 'sto-3g'\n[integrals]\nmemory_limit = '0 B'\n"
    )
    .is_err());
    Ok(())
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify scientific round-trip semantics"
)]
fn edited_scientific_configuration_can_be_exported() -> Result<(), Box<dyn std::error::Error>> {
    use rustiq_core::input::{config::HfConfig as InputHfConfig, output::Defaults};
    let mut input =
        parse_toml("input.toml", "[basis]\nname = 'sto-3g'\n[method.mp2]\n")?.into_editable();
    let record = &mut input[0];
    let mut hf = HfConfig::try_from(&record.method.hf)?;
    hf.method.value = rustiq_core::config::HfMethod::Uhf;
    record.method.hf = InputHfConfig::try_from(&hf)?;
    let mp2 = record.method.mp2.as_mut().ok_or("missing MP2")?;
    mp2.memory_limit = rustiq_core::input::MemoryLimit::Fixed(bytesize::ByteSize::b(0));
    assert!(Mp2Config::try_from(&*mp2).is_err());
    mp2.memory_limit = rustiq_core::input::MemoryLimit::Fixed(bytesize::ByteSize::b(513));
    let input = input.validate()?;
    assert_eq!(
        parse_toml("edited.toml", &input.to_toml_with_defaults(Defaults::Omit)?)?,
        input
    );
    Ok(())
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify scientific conversion failures"
)]
fn edited_values_still_have_to_satisfy_scientific_invariants(
) -> Result<(), Box<dyn std::error::Error>> {
    use rustiq_core::input::{
        config::{Distribution, Guess},
        Input,
    };

    let input: Input = "[basis]\nname = 'sto-3g'\n".parse()?;
    let mut input = input.into_editable();
    let hf = &mut input[0].method.hf;
    let threshold = hf.convergence_threshold;
    hf.convergence_threshold = f64::NAN;
    assert!(HfConfig::try_from(&*hf).is_err());
    hf.convergence_threshold = threshold;
    let history = hf.diis.max_history;
    hf.diis.max_history = 1;
    assert!(HfConfig::try_from(&*hf).is_err());
    hf.diis.max_history = history;
    for distribution in [
        Distribution::Normal {
            mean: f64::INFINITY,
            std_dev: 0.1,
            seed: None,
        },
        Distribution::Normal {
            mean: 0.0,
            std_dev: 0.0,
            seed: None,
        },
        Distribution::Uniform {
            min: 1.0,
            max: 1.0,
            seed: None,
        },
        Distribution::Uniform {
            min: -f64::MAX,
            max: f64::MAX,
            seed: None,
        },
    ] {
        hf.guess = Guess::Random { distribution };
        assert!(HfConfig::try_from(&*hf).is_err());
    }
    Ok(())
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify builder configuration and atomic conversion failure"
)]
fn apply_frontend_record_to_builder() -> Result<(), Box<dyn std::error::Error>> {
    use rustiq_core::{
        basis::BasisFile, calculation::CalculationBuilder, input::config::CalculationConfig,
        molecules::Geometry,
    };

    let geometry: Geometry = "2\nH2\nH 0 0 0\nH 0 0 0.74\n".parse()?;
    let basis = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..])?;
    let record: CalculationConfig =
        "[basis]\nname = 'sto-3g'\n[method.mp2]\nmemory_limit = '513 B'\n".parse()?;
    let mut builder = CalculationBuilder::new(&geometry, &basis).with_input(&record)?;
    assert_eq!(
        builder.get_mp2().ok_or("missing MP2")?.memory_limit.value,
        MemoryLimit::Fixed(bytesize::ByteSize::b(513))
    );

    let initial_charge = builder.get_molecule_config().charge.value;
    let mut record = record.into_editable();
    record.molecule.charge = 1;
    record.method.hf.guess = rustiq_core::input::config::Guess::Random {
        distribution: rustiq_core::input::config::Distribution::Uniform {
            min: -1e308,
            max: 1e308,
            seed: None,
        },
    };
    assert!(builder.input(&record.validate()?).is_err());
    assert_eq!(builder.get_molecule_config().charge.value, initial_charge);
    assert_eq!(
        builder.get_mp2().ok_or("missing MP2")?.memory_limit.value,
        MemoryLimit::Fixed(bytesize::ByteSize::b(513))
    );

    record.molecule.charge = 0;
    record.method.mp2 = None;
    record.method.hf.guess = rustiq_core::input::config::Guess::Zero;
    builder.input(&record.validate()?)?;
    assert!(builder.get_mp2().is_none());
    Ok(())
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify preparation of the converted builder"
)]
fn prepare_frontend_record() -> Result<(), Box<dyn std::error::Error>> {
    use rustiq_core::{
        basis::BasisFile, calculation::CalculationBuilder, input::config::CalculationConfig,
        molecules::Geometry,
    };

    let geometry: Geometry =
        Geometry::from_reader(&include_bytes!("data/samples/h2/molecule.xyz")[..])?;
    let basis = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..])?;
    let mut record = "[basis]\nname = 'sto-3g'\n[molecule]\nunits = 'Angstrom'\n[integrals]\nmemory_limit = '512 MiB'\n"
        .parse::<CalculationConfig>()?
        .into_editable();
    record.method.hf.guess = rustiq_core::input::config::Guess::Zero;
    let prepared = CalculationBuilder::new(&geometry, &basis)
        .with_input(&record.validate()?)?
        .prepare()?;
    assert_eq!(prepared.request().basis_name(), "sto-3g");
    let outcome = prepared.run_hf()?;
    assert!(matches!(
        outcome,
        rustiq_core::calculation::HfOutcome::Converged(_)
    ));
    let scf = &outcome.summary().scf;
    assert!((scf.total_energy - (-1.116_759_307_396_425)).abs() < 1e-8);
    assert!(scf.timings.total >= scf.timings.setup.total);
    assert!(scf.timings.total >= scf.timings.iterations);
    Ok(())
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify molecular input conversion and path validation"
)]
fn molecular_configuration_to_input() -> Result<(), Box<dyn std::error::Error>> {
    use rustiq_core::{config::MoleculeConfig, molecules::Units};
    use std::path::PathBuf;

    let mut config = MoleculeConfig::default();
    config.units = Units::Angstrom;
    config.charge = 1.into();
    let geometry = PathBuf::from("molecule.xyz");
    let record = config.to_input(geometry.clone())?;
    assert_eq!(record.geometry, geometry);
    assert_eq!(record.charge, 1);
    let restored = MoleculeConfig::from(&record);
    assert_eq!(restored.charge.value, config.charge.value);
    assert_eq!(restored.multiplicity.value, config.multiplicity.value);
    assert!(matches!(restored.units, Units::Angstrom));
    assert!(config.to_input(PathBuf::new()).is_err());
    Ok(())
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn percentage_memory_limits_survive_core_conversion() {
    use rustiq_core::{config::MemoryPercentage, input::config as frontend};
    let input = parse_toml(
        "input.toml",
        "[basis]\nname = 'sto-3g'\n[integrals]\nmemory_limit = '75%'\n[method.mp2]\nmemory_limit = '25%'",
    )
    .unwrap();
    let record = input.single_calculation().unwrap();
    let input_mp2 = record.method.mp2.as_ref().unwrap();
    let integrals = IntegralConfig::try_from(&record.integrals).unwrap();
    let mp2 = Mp2Config::try_from(input_mp2).unwrap();
    assert_eq!(
        integrals.memory_limit.value,
        MemoryLimit::Percentage(MemoryPercentage::new(75).unwrap())
    );
    assert_eq!(
        mp2.memory_limit.value,
        MemoryLimit::Percentage(MemoryPercentage::new(25).unwrap())
    );
    assert_eq!(frontend::IntegralConfig::from(&integrals), record.integrals);
    assert_eq!(&frontend::Mp2Config::try_from(&mp2).unwrap(), input_mp2);
}
