use rustiq_core::{
    basis::BasisFile,
    calculation::CalculationBuilder,
    input::frontend::{
        output::Defaults,
        resolved::{ResolvedCalculationConfig, ResolvedMp2Config},
        ParsedInput,
    },
    molecules::Geometry,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut record = ResolvedCalculationConfig::new("sto-3g")?;
    record.method.mp2 = Some(ResolvedMp2Config::default());
    record.integrals.schwarz_threshold = 0.0;
    record.validate()?;
    let input = ParsedInput::from(record);
    input.validate()?;

    let geometry: Geometry = "2\nH2\nH 0 0 0\nH 0 0 0.74\n".parse()?;
    let basis = BasisFile::from_reader(
        &include_bytes!(concat!(
            env!("RUSTIQ_ARCHIVE_CORE"),
            "/tests/data/sto-3g.json"
        ))[..],
    )?;
    let _prepared = CalculationBuilder::new(&geometry, &basis)
        .with_input(input.single_calculation()?)?
        .prepare()?;

    assert_eq!(
        input.to_toml(Defaults::Omit)?.parse::<ParsedInput>()?,
        input
    );
    assert_eq!(input.to_nickel()?.parse::<ParsedInput>()?, input);
    Ok(())
}
