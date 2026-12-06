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
        Mp2Config::from(mp2).memory_limit.value,
        MemoryLimit::Fixed(bytesize::ByteSize::b(513))
    );
    Ok(())
}
