//! Resolve a runfile and configure a calculation using application-owned resources.
mod common;

use rustiq_core::calculation::CalculationBuilder;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = "[basis]\nname = 'sto-3g'\n[method.mp2]\n";
    let resolved = rustiq_core::input::parse_toml("example.toml", source)?;
    let config = resolved.single_calculation()?;
    // This example supplies the checked-in H2 geometry and STO-3G basis.
    let (geometry, basis) = common::h2_inputs()?;
    let builder = CalculationBuilder::new(&geometry, &basis)
        .with_basis_label(&config.basis.name)
        .with_molecule_config(rustiq_core::config::MoleculeConfig::from(&config.molecule))
        .with_hf(rustiq_core::config::HfConfig::try_from(&config.method.hf)?)
        .with_integrals(rustiq_core::config::IntegralConfig::try_from(
            &config.integrals,
        )?)
        .with_mp2(
            config
                .method
                .mp2
                .as_ref()
                .map(rustiq_core::config::Mp2Config::from),
        );
    let _prepared = builder.prepare()?;
    Ok(())
}
