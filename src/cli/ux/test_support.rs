use std::sync::OnceLock;

use rustiq_core::{
    basis::BasisFile,
    calculation::{
        CalculationBuilder, CalculationEvent, CalculationExecution, CalculationResult,
        ExecutionContext, ScfIteration,
    },
    config::MoleculeConfig,
    molecules::{Geometry, Units},
};

static SAMPLE: OnceLock<(CalculationResult, ScfIteration)> = OnceLock::new();

fn sample() -> &'static (CalculationResult, ScfIteration) {
    SAMPLE.get_or_init(|| {
        let geometry =
            Geometry::from_reader(&include_bytes!("../../../samples/h2/molecule.xyz")[..])
                .expect("bundled H2 geometry is valid");
        let basis = BasisFile::from_reader(
            &include_bytes!("../../../crates/rustiq-core/tests/data/sto-3g.json")[..],
        )
        .expect("bundled STO-3G basis is valid");
        let mut molecule_config = MoleculeConfig::default();
        molecule_config.units = Units::Angstrom;
        let mut first_iteration = None;
        let result = CalculationBuilder::new(&geometry, &basis)
            .with_molecule_config(molecule_config)
            .execute_with_context(
                ExecutionContext::builder()
                    .with_event(|event| {
                        if let CalculationEvent::ScfIteration(iteration) = event {
                            first_iteration.get_or_insert_with(|| iteration.clone());
                        }
                    })
                    .build(),
            )
            .expect("bundled H2 calculation succeeds");
        (
            result,
            first_iteration.expect("SCF emits at least one iteration"),
        )
    })
}

pub(crate) fn scf_result() -> rustiq_core::calculation::ScfResult {
    sample().0.hf.summary().scf.clone()
}

pub(crate) fn scf_iteration() -> ScfIteration {
    sample().1.clone()
}

#[test]
fn h2_fixture_uses_angstrom_coordinates() {
    let scf = scf_result();
    let reference_energy = -1.116_759_307_506_361_3_f64;
    assert!(
        (scf.total_energy - reference_energy).abs() < 1e-9,
        "H2/STO-3G total energy must match the Angstrom-coordinate reference: {}",
        scf.total_energy
    );
}
