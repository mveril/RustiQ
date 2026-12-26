#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use std::time::Instant;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
use web_time::Instant;

pub(crate) struct Stage {
    name: &'static str,
    start: Option<Instant>,
}

impl Stage {
    pub(crate) fn new(name: &'static str) -> Self {
        Self {
            name,
            start: std::env::var_os("RUSTIQ_BENCH_STAGES").map(|_| Instant::now()),
        }
    }
}

impl Drop for Stage {
    #[allow(
        clippy::print_stderr,
        reason = "Opt-in benchmark diagnostics are separate from result output"
    )]
    fn drop(&mut self) {
        if let Some(start) = self.start {
            eprintln!(
                "rustiq-bench {} {:.9}",
                self.name,
                start.elapsed().as_secs_f64()
            );
        }
    }
}
