//! Resolve a runfile and configure a calculation using application-owned resources.

use rustiq_core::{
    basis::BasisFile,
    calculation::CalculationBuilder,
    config::{HfConfig, IntegralConfig, MoleculeConfig, Mp2Config},
    input::frontend::ParsedInput,
    molecules::Geometry,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = "[basis]\nname = 'sto-3g'\n[method.mp2]\n";
    let resolved: ParsedInput = source.parse()?;
    let config = resolved.single_calculation()?;
    // This example supplies the checked-in H2 geometry and STO-3G basis.
    let geometry: Geometry = include_str!("../tests/data/samples/h2/molecule.xyz").parse()?;
    let basis = BasisFile::from_reader(&include_bytes!("../tests/data/sto-3g.json")[..])?;
    let builder = CalculationBuilder::new(&geometry, &basis)
        .with_basis_label(&config.basis.name)
        .with_molecule_config(MoleculeConfig::from(&config.molecule))
        .with_hf(HfConfig::try_from(&config.method.hf)?)
        .with_integrals(IntegralConfig::try_from(&config.integrals)?)
        .with_mp2(
            config
                .method
                .mp2
                .as_ref()
                .map(Mp2Config::try_from)
                .transpose()?,
        );
    let _prepared = builder.prepare()?;
    Ok(())
}
