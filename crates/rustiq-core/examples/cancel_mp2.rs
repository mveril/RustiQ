//! Cancel MP2, recover completed HF, and retry with a fresh cancellation source.
mod common;

use rustiq_core::prelude::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (geometry, basis) = common::h2_inputs()?;
    let source = CancellationTokenSource::new();
    let result = CalculationBuilder::new(&geometry, &basis)
        .with_mp2(Mp2Config::default())
        .execute_with_context(
            ExecutionContext::builder()
                .with_token(source.token())
                .with_event(|event| {
                    if matches!(event, CalculationEvent::Mp2Planned(_)) {
                        source.cancel();
                    }
                })
                .build(),
        );
    let error = match result {
        Err(error) if error.is_cancelled() => error,
        Err(error) => return Err(error.into()),
        Ok(_) => return Err("expected MP2 to be cancelled".into()),
    };
    let (_, hf) = error.into_parts();
    let hf = hf.ok_or("cancelled MP2 did not retain HF")?;
    let converged = hf.as_converged().ok_or("retained HF did not converge")?;
    println!("MP2 cancelled; completed HF retained.");

    // Sources cannot be reset. Reuse the HF orbitals and AO integrals with a
    // fresh source rather than recomputing HF or reusing the cancelled token.
    let retry_source = CancellationTokenSource::new();
    let context = ExecutionContext::builder()
        .with_token(retry_source.token())
        .build();
    let result = match converged {
        AnyHfSolution::Restricted(hf) => hf.mp2_with_context(Mp2Config::default(), context)?,
        AnyHfSolution::Unrestricted(hf) => hf.mp2_with_context(Mp2Config::default(), context)?,
        _ => return Err("unsupported HF reference for this example".into()),
    };
    if !result.correlation_energy.is_finite() {
        return Err("retried MP2 returned a non-finite correlation energy".into());
    }
    println!("MP2 retry completed using retained HF.");
    Ok(())
}
