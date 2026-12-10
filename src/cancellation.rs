use rustiq_core::{calculation::CalculationError, cancellation::CancellationTokenSource};

pub(crate) static TOKEN_SOURCE: CancellationTokenSource = CancellationTokenSource::new();

#[allow(
    clippy::exit,
    reason = "A second interrupt explicitly forces process termination"
)]
pub(crate) fn install() -> miette::Result<()> {
    ctrlc::set_handler(|| {
        if TOKEN_SOURCE.is_cancelled() {
            std::process::exit(130);
        }
        TOKEN_SOURCE.cancel();
        drop(
            std::thread::Builder::new()
                .name("cancellation-notice".into())
                .spawn(|| eprintln!("Cancellation requested…")),
        );
    })
    .map_err(|error| miette::miette!("could not install Ctrl+C handler: {error}"))
}

pub(crate) fn check() -> Result<(), CalculationError> {
    Ok(TOKEN_SOURCE.check()?)
}
