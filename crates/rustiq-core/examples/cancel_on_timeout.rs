//! Cancel a calculation if it has not completed before a configurable timeout.
mod common;

use rustiq_core::prelude::*;
use std::{sync::mpsc, thread, time::Duration};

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
    let source = CancellationTokenSource::new();
    let result = thread::scope(|scope| {
        let (finished, completion) = mpsc::channel::<()>();
        let controller_source = &source;
        scope.spawn(move || {
            if completion.recv_timeout(timeout) == Err(mpsc::RecvTimeoutError::Timeout) {
                controller_source.cancel();
            }
        });

        let result = calculation.execute_with_context(
            ExecutionContext::builder()
                .with_token(source.token())
                .build(),
        );
        // Wake the controller immediately, on success or error.
        let _ = finished.send(());
        result
    });

    match result {
        Err(error) if error.is_cancelled() => println!("Calculation cancelled."),
        Err(error) => return Err(error.into()),
        Ok(_) => println!("Calculation completed."),
    }
    // ANCHOR_END: timeout
    Ok(())
}
