//! Cancel a calculation if it has not completed before a configurable timeout.
mod common;

use rustiq_core::prelude::*;
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (geometry, basis) = common::h2_inputs()?;
    let mut molecule = MoleculeConfig::default();
    molecule.units = Units::Angstrom;
    let calculation = CalculationBuilder::new(&geometry, &basis).with_molecule_config(molecule);
    let milliseconds = std::env::args()
        .nth(1)
        .map(|value| value.parse::<u64>())
        .transpose()?
        .unwrap_or(5_000);
    let timeout = Duration::from_millis(milliseconds);

    // ANCHOR: timeout
    let source = CancellationTokenSource::with_timeout(timeout);
    let result = calculation.execute_with_context(
        ExecutionContext::builder()
            .with_token(source.token())
            .build(),
    );

    match result {
        Err(error) if error.is_cancelled() => println!("Calculation cancelled."),
        Err(error) => return Err(error.into()),
        Ok(_) => println!("Calculation completed."),
    }
    // ANCHOR_END: timeout
    Ok(())
}
