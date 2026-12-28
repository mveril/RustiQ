//! Run HF and MP2 directly from the H2 sample inputs.
mod common;

use rustiq_core::{
    calculation::{CalculationBuilder, CalculationExecution},
    config::{MoleculeConfig, Mp2Config},
    molecules::Units,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (geometry, basis) = common::h2_inputs()?;
    let mut molecule = MoleculeConfig::default();
    molecule.units = Units::Angstrom;
    let prepared = CalculationBuilder::new(&geometry, &basis)
        .with_molecule_config(molecule)
        .with_mp2(Mp2Config::default())
        .prepare()?;
    let result = prepared.execute()?;
    println!(
        "Electronic HF energy: {:.12} Eh",
        result.hf.summary().scf.electronic_energy
    );
    println!(
        "Total HF energy: {:.12} Eh",
        result.hf.summary().scf.total_energy
    );
    if let Some(mp2) = result.mp2 {
        println!("MP2 correlation energy: {:.12} Eh", mp2.correlation_energy);
    }
    Ok(())
}
