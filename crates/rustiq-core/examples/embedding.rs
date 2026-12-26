use std::{env, fs::File};

use rustiq_core::{
    basis::BasisFile,
    calculation::{CalculationBuilder, CalculationExecution},
    config::{MoleculeConfig, Mp2Config},
    molecules::{Geometry, Units},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let paths: Vec<_> = env::args_os().skip(1).collect();
    let [geometry_path, basis_path] = paths.as_slice() else {
        return Err("provide a geometry XYZ path and a basis JSON path".into());
    };

    let geometry = Geometry::from_file(File::open(geometry_path)?)?;
    let basis = BasisFile::from_reader(File::open(basis_path)?)?;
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
