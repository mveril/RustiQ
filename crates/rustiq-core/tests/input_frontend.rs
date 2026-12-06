#![cfg(feature = "input")]

use rustiq_core::{
    config::{HfConfig, IntegralConfig, MemoryLimit, Mp2Config},
    input::parse_toml,
};

#[test]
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

#[test]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify scientific round-trip semantics"
)]
fn edited_scientific_configuration_can_be_exported() -> Result<(), Box<dyn std::error::Error>> {
    use rustiq_input::{output::Defaults, resolved::ResolvedHfConfig};
    let mut input = parse_toml("input.toml", "[basis]\nname = 'sto-3g'\n[method.mp2]\n")?;
    let record = &mut input.calculations_mut()[0];
    let mut hf = HfConfig::try_from(&record.method.hf)?;
    hf.method.value = rustiq_core::config::HfMethod::Uhf;
    record.method.hf = ResolvedHfConfig::try_from(&hf)?;
    let mp2 = record.method.mp2.as_mut().ok_or("missing MP2")?;
    mp2.memory_limit = rustiq_input::MemoryLimit::Fixed(bytesize::ByteSize::b(0));
    assert!(Mp2Config::try_from(&*mp2).is_err());
    mp2.memory_limit = rustiq_input::MemoryLimit::Fixed(bytesize::ByteSize::b(513));
    assert_eq!(
        parse_toml("edited.toml", &input.to_toml(Defaults::Omit)?)?,
        input
    );
    Ok(())
}
