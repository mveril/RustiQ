use rustiq_core::{
    basis::BasisFile,
    calculation::CalculationBuilder,
    config::{HfMethod, IntegralStrategy},
    input::{
        config::{CalculationConfig, Mp2Config},
        output::Defaults,
        Input,
    },
    molecules::{Geometry, Units},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let geometry: rustiq_core::input::molecules::Geometry =
        Geometry::from_source("shared-geometry.xyz", "2\nH2\nH 0 0 0\nH 0 0 0.74\n")?;
    let molecule: rustiq_core::molecules::Molecule =
        rustiq_core::input::molecules::Molecule::try_new(
            geometry.clone(),
            Units::Angstrom,
            0,
            std::num::NonZeroU8::MIN,
        )?;
    assert_eq!(
        HfMethod::Auto.resolve(&molecule)?,
        rustiq_core::config::ResolvedHfMethod::Rhf
    );

    let mut record = CalculationConfig::new("sto-3g")?.into_editable();
    record.method.hf.method = HfMethod::Auto;
    record.molecule.units = Units::Angstrom;
    record.integrals.strategy = IntegralStrategy::Auto;
    record.method.mp2 = Some(Mp2Config::default());
    record.integrals.schwarz_threshold = 0.0;
    let input = Input::from(record).validate()?;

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
        input
            .to_toml_with_defaults(Defaults::Omit)?
            .parse::<Input>()?,
        input
    );
    assert_eq!(input.to_nickel()?.parse::<Input>()?, input);
    Ok(())
}
