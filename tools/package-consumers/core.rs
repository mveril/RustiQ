use rustiq_core::{basis::BasisFile, calculation::CalculationBuilder, molecules::Geometry};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let geometry: Geometry = "2\nH2\nH 0 0 0\nH 0 0 0.74\n".parse()?;
    let basis = BasisFile::from_reader(
        &include_bytes!(concat!(
            env!("RUSTIQ_ARCHIVE_CORE"),
            "/tests/data/sto-3g.json"
        ))[..],
    )?;
    let _prepared = CalculationBuilder::new(&geometry, &basis).prepare()?;
    Ok(())
}
