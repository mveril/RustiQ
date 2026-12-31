//! Resolve a runfile and configure a calculation using application-owned resources.

use rustiq_core::{
    basis::BasisFile, calculation::CalculationBuilder, input::Input, molecules::Geometry,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = "[basis]\nname = 'sto-3g'\n[method.mp2]\n";
    // ANCHOR: parse-input
    let resolved: Input = source.parse()?;
    let config = resolved.single_calculation()?;
    // ANCHOR_END: parse-input
    // This example supplies the checked-in H2 geometry and STO-3G basis.
    let geometry: Geometry = include_str!("../tests/data/samples/h2/molecule.xyz").parse()?;
    let basis = BasisFile::from_reader(&include_bytes!("../tests/data/sto-3g.json")[..])?;
    // ANCHOR: prepare-input
    let builder = CalculationBuilder::new(&geometry, &basis).with_input(config)?;
    let _prepared = builder.prepare()?;
    // ANCHOR_END: prepare-input
    Ok(())
}
