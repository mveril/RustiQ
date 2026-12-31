//! Run a typed high-spin ROHF reference and then ROHF-MBPT(2), offline.
use rustiq_core::prelude::*;
use std::num::NonZeroU8;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let geometry = Geometry::from_source("oh", "2\nOH\nO 0 0 0\nH 0 0 0.970\n")?;
    let basis = BasisFile::from_reader(&include_bytes!("../tests/data/sto-3g.json")[..])?;

    // ANCHOR: rohf
    let mut molecule = MoleculeConfig::default();
    molecule.units = Units::Angstrom;
    molecule.multiplicity = NonZeroU8::new(2).ok_or("invalid multiplicity")?.into();
    let mut hf = HfConfig::default();
    hf.method = HfMethod::Rohf.into();
    let prepared = CalculationBuilder::new(&geometry, &basis)
        .with_molecule_config(molecule)
        .with_hf(hf)
        .prepare()?;

    let solution = prepared
        .run_hf()?
        .into_converged()?
        .into_restricted_open_shell()?;
    println!("ROHF: {:.12} Eh", solution.summary().scf.total_energy);
    println!("Occupations: {:?}", solution.occupied_orbitals());
    // ANCHOR_END: rohf

    // ANCHOR: mbpt2
    let correction = solution.mp2(Mp2Config::default())?;
    println!(
        "MBPT(2) correlation: {:.12} Eh",
        correction.correlation_energy
    );
    println!(
        "Total: {:.12} Eh",
        correction.electronic_energy + solution.summary().scf.nuclear_repulsion_energy
    );
    // ANCHOR_END: mbpt2
    Ok(())
}
