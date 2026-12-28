//! Cancel an H2 calculation from a scoped controller thread.
mod common;

use rustiq_core::prelude::*;
use std::sync::mpsc;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (geometry, basis) = common::h2_inputs()?;
    let calculation = CalculationBuilder::new(&geometry, &basis);
    let source = CancellationTokenSource::new();
    let result = std::thread::scope(|scope| {
        let (request, requested) = mpsc::channel();
        let (acknowledge, acknowledged) = mpsc::channel();
        let controller_source = &source;
        scope.spawn(move || {
            if requested.recv().is_ok() {
                controller_source.cancel();
                acknowledge
                    .send(())
                    .expect("execution is waiting for cancellation");
            }
        });
        let mut requested_once = false;
        calculation.execute_with_context(
            ExecutionContext::builder()
                .with_token(source.token())
                .with_event(move |event| {
                    if matches!(event, CalculationEvent::ScfIteration(_)) && !requested_once {
                        requested_once = true;
                        // Synchronize this demonstration instead of relying on a
                        // sleep: H2 can finish before a timer gets scheduled.
                        request.send(()).expect("controller is waiting");
                        acknowledged.recv().expect("controller cancelled");
                    }
                })
                .build(),
        )
    });
    match result {
        Err(error) if error.is_cancelled() => {
            println!("Calculation cancelled by controller thread.");
        }
        Err(error) => return Err(error.into()),
        Ok(_) => return Err("expected the controller to cancel the calculation".into()),
    }
    Ok(())
}
