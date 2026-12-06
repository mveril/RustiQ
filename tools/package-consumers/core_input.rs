use rustiq_core::{
    basis::BasisFile,
    calculation::CalculationBuilder,
    config::{HfConfig, IntegralConfig, MoleculeConfig, Mp2Config},
    input::frontend::{output::Defaults, ParsedInput},
    molecules::Geometry,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut input: ParsedInput = "[basis]\nname = 'sto-3g'\n[method.mp2]\n".parse()?;
    let record = &mut input[0];
    record.integrals.schwarz_threshold = 0.0;
    let molecule = MoleculeConfig::from(&record.molecule);
    let hf = HfConfig::try_from(&record.method.hf)?;
    let integrals = IntegralConfig::try_from(&record.integrals)?;
    let mp2 = record
        .method
        .mp2
        .as_ref()
        .map(Mp2Config::try_from)
        .transpose()?;

    let geometry: Geometry = "2\nH2\nH 0 0 0\nH 0 0 0.74\n".parse()?;
    let basis = BasisFile::from_reader(
        &include_bytes!(concat!(
            env!("RUSTIQ_ARCHIVE_CORE"),
            "/tests/data/sto-3g.json"
        ))[..],
    )?;
    let _prepared = CalculationBuilder::new(&geometry, &basis)
        .with_molecule_config(molecule)
        .with_hf(hf)
        .with_integrals(integrals)
        .with_mp2(mp2)
        .prepare()?;

    assert_eq!(
        input.to_toml(Defaults::Omit)?.parse::<ParsedInput>()?,
        input
    );
    assert_eq!(input.to_nickel()?.parse::<ParsedInput>()?, input);
    Ok(())
}
