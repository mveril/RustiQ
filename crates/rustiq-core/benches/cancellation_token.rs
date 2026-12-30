//! Measure cancellation checkpoints independently of scientific calculations.
use std::{
    hint::black_box,
    time::{Duration, Instant},
};

use rustiq_core::cancellation::{
    CancellationToken, CancellationTokenSource, NeverCancellationToken,
};

const CHECKS: u32 = 1_000_000;
const ROUNDS: usize = 9;

#[derive(Clone, Copy)]
enum Mode {
    LoopFloor,
    NeverSpecialized,
    NeverToken,
    ManualSource,
    ManualToken,
    TimedSource,
    TimedToken,
    CancelledToken,
    ExpiredToken,
}

fn ns_per_check<T>(mut check: impl FnMut() -> T) -> f64 {
    let start = Instant::now();
    for _ in 0..CHECKS {
        // Keep both the call and its result observable to the optimizer.
        drop(black_box(check()));
    }
    start.elapsed().as_secs_f64() * 1e9 / f64::from(CHECKS)
}

fn main() {
    // All-target tests compile this executable without timing anything.
    if !std::env::args().any(|arg| arg == "--bench") {
        return;
    }

    let never = NeverCancellationToken::new();
    let never_token = CancellationToken::never();
    let manual = CancellationTokenSource::new();
    let timed = CancellationTokenSource::with_timeout(Duration::MAX);
    let cancelled = CancellationTokenSource::new();
    cancelled.cancel();
    let expired = CancellationTokenSource::with_timeout(Duration::ZERO);
    let manual_token = manual.token();
    let timed_token = timed.token();
    let cancelled_token = cancelled.token();
    let expired_token = expired.token();

    // Validate the states outside the timed loop; observe the expired source
    // once to measure its steady-state, latched path.
    assert!(never.check().is_ok());
    assert!(never_token.check().is_ok());
    assert!(manual_token.check().is_ok());
    assert!(timed_token.check().is_ok());
    assert!(cancelled_token.check().is_err());
    assert!(expired_token.check().is_err());

    let cases = [
        (Mode::LoopFloor, "loop_floor"),
        (Mode::NeverSpecialized, "never_specialized"),
        (Mode::NeverToken, "never_token"),
        (Mode::ManualSource, "manual_source"),
        (Mode::ManualToken, "manual_token"),
        (Mode::TimedSource, "timed_source"),
        (Mode::TimedToken, "timed_token"),
        (Mode::CancelledToken, "cancelled_token"),
        (Mode::ExpiredToken, "expired_token"),
    ];
    println!("mode,round,checks,ns_per_check");
    for round in 0..ROUNDS {
        for offset in 0..cases.len() {
            let (mode, name) = cases[(round + offset) % cases.len()];
            // Dispatch outside the loop instead of measuring a dynamic
            // function-pointer call on every checkpoint.
            let elapsed = match mode {
                Mode::LoopFloor => ns_per_check(|| ()),
                Mode::NeverSpecialized => ns_per_check(|| black_box(never).check()),
                Mode::NeverToken => ns_per_check(|| black_box(never_token).check()),
                Mode::ManualSource => ns_per_check(|| black_box(&manual).check()),
                Mode::ManualToken => ns_per_check(|| black_box(manual_token).check()),
                Mode::TimedSource => ns_per_check(|| black_box(&timed).check()),
                Mode::TimedToken => ns_per_check(|| black_box(timed_token).check()),
                Mode::CancelledToken => ns_per_check(|| black_box(cancelled_token).check()),
                Mode::ExpiredToken => ns_per_check(|| black_box(expired_token).check()),
            };
            println!("{name},{round},{CHECKS},{elapsed:.6}");
        }
    }
}
