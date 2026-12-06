//! Resolve a runfile and configure a calculation using application-owned resources.
mod common;

use rustiq_core::{calculation::CalculationBuilder, input::CalculationConfigExt};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = "[basis]\nname = 'sto-3g'\n[method.mp2]\n";
    let resolved = rustiq_core::input::parse_toml("example.toml", source)?;
    let config = resolved.single_calculation()?;
    // This example supplies the checked-in H2 geometry and STO-3G basis.
    let (geometry, basis) = common::h2_inputs()?;
    let builder = CalculationBuilder::new(&geometry, &basis)
        .with_basis_label(&config.basis.name)
        .with_molecule_config(config.molecule_config())
        .with_hf(config.hf_config()?)
        .with_integrals(config.integral_config()?)
        .with_mp2(config.mp2_config());
    let _prepared = builder.prepare()?;
    Ok(())
}
