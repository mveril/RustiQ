pub use crate::mp2::Mp2MemoryPlan;
use std::time::Duration;

use super::{CalculationExecutionError, HfOutcome, ScfSetupStep};
use crate::{
    basis::Basis,
    calculation::{ScfIteration, ScfResult},
    cancellation::CancellationToken,
    config::{HfConfig, ResolvedHfMethod},
    mp2::Mp2Result,
};

#[derive(Debug, Clone)]
#[non_exhaustive]
/// Resolved HF method and its SCF metrics, produced by a completed calculation.
///
/// Use the calculation outcome's `summary()` accessor to inspect this value.
///
/// ```compile_fail
/// use rustiq_core::calculation::HfCalculationResult;
/// let _ = HfCalculationResult { ..unimplemented!() };
/// ```
pub struct HfCalculationResult {
    pub(crate) persistence_identity: Option<crate::persistence::Sha256Digest>,
    pub method: ResolvedHfMethod,
    pub scf: ScfResult,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum EriCacheAction {
    Hit,
    Stored,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct EriCacheEvent {
    pub action: EriCacheAction,
    pub name: Option<String>,
    pub fingerprint: String,
}

/// Progress of newly constructed AO ERIs.
///
/// Conventional builds count unique logical ERI entries, including entries
/// resolved to zero by screening. Density fitting counts orbital shell pairs.
/// A build emits `Started`, optionally one or more strictly increasing
/// `Advanced` counts, then `Finished` or `Interrupted`. Reused tensors produce
/// no progress events.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EriProgress {
    /// Construction started. The total counts logical ERI entries for
    /// conventional builds or orbital shell pairs for density fitting.
    Started { total: usize },
    /// An update after processing part of the build.
    Advanced { completed: usize, total: usize },
    /// Construction completed successfully.
    Finished { total: usize },
    /// Construction returned an error, including cooperative cancellation.
    Interrupted,
}

/// Per-artifact reuse decision.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactReuseDecision {
    Reused,
    Missing,
    Incompatible,
    /// Compatible state deliberately excluded by the reuse policy.
    Ignored,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ArtifactReuseEvent {
    pub artifact: &'static str,
    pub decision: ArtifactReuseDecision,
}

/// Results of the requested scientific stages, without presentation choices.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct CalculationResult {
    pub hf: HfOutcome,
    pub mp2: Option<Mp2Result>,
}

/// Synchronous notifications in scientific execution order on the calling thread.
///
/// References are valid during the callback; retaining data requires copying it.
/// Basis preparation precedes HF setup and iterations (including finalization).
/// Completed HF is reported before optional MP2, even if MP2 subsequently fails.
/// `CalculationCompleted` follows all requested stages and is absent on errors.
/// Standalone `run_hf_with_context` reports HF completion only; standalone MP2
/// reports MP2 planning and completion only. Neither emits `CalculationCompleted`.
/// A request made from the final stage's completion callback does not undo that
/// completed calculation; a request after HF completion prevents any pending MP2.
/// Scientific errors are returned by execution, not emitted as events. Frontends
/// retain their own rendering errors; callbacks do not control execution.
#[non_exhaustive]
#[derive(Debug, Clone)]
pub enum CalculationEvent<'a> {
    BasisStarted,
    BasisReady {
        basis: &'a Basis,
        elapsed: Duration,
    },
    HfStarted {
        method: ResolvedHfMethod,
        config: &'a HfConfig,
    },
    EriCache(EriCacheEvent),
    EriProgress(EriProgress),
    ArtifactReuse(ArtifactReuseEvent),
    ScfSetup(ScfSetupStep),
    ScfIteration(&'a ScfIteration),
    HfCompleted(&'a HfOutcome),
    Mp2Planned(Mp2MemoryPlan),
    Mp2Completed {
        hf: &'a HfCalculationResult,
        result: &'a Mp2Result,
    },
    /// All requested stages completed successfully; emitted once before returning `Ok`.
    /// HF-only execution may complete with an unconverged HF outcome.
    CalculationCompleted(&'a CalculationResult),
}

/// Runtime controls for a calculation, independent of scientific configuration.
///
/// The default context cannot be cancelled and reports no events.
/// Use [`ExecutionContext::builder`] to provide a shared token, an event
/// observer, or both.
#[must_use]
pub struct ExecutionContext<'a, O = fn(CalculationEvent<'_>)> {
    token: CancellationToken<'a>,
    observer: O,
    progress: bool,
}

impl ExecutionContext<'_> {
    /// Starts building a context with default runtime controls.
    pub fn builder() -> ExecutionContextBuilder<'static> {
        ExecutionContextBuilder::new()
    }
}

impl Default for ExecutionContext<'_> {
    fn default() -> Self {
        ExecutionContextBuilder::new().build()
    }
}

impl<'a, O> ExecutionContext<'a, O> {
    pub(crate) fn reports_progress(&self) -> bool {
        self.progress
    }

    /// Returns the cancellation selection and borrows the observer.
    pub fn split(&mut self) -> (CancellationToken<'a>, &mut O) {
        (self.token, &mut self.observer)
    }
}

/// Configures the runtime controls of an execution.
///
/// The cancellation token and observer are independently optional. The observer
/// retains its concrete type. Installing an observer enables detailed progress by
/// default unless explicitly overridden with [`Self::with_progress`].
///
/// ```
/// use rustiq_core::prelude::*;
///
/// let source = CancellationTokenSource::new();
/// let context = ExecutionContext::builder()
///     .with_token(source.token())
///     .with_event(|event| println!("{event:?}"))
///     .build();
/// ```
#[must_use]
pub struct ExecutionContextBuilder<'a, O = fn(CalculationEvent<'_>)> {
    token: CancellationToken<'a>,
    observer: O,
    progress: Option<bool>,
}

impl ExecutionContextBuilder<'_> {
    /// Creates a builder with no external token or event observer.
    pub fn new() -> Self {
        Self {
            token: CancellationToken::default(),
            observer: |_| {},
            progress: None,
        }
    }
}

impl Default for ExecutionContextBuilder<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a, O> ExecutionContextBuilder<'a, O> {
    /// Selects a shared cancellation token or a non-cancellable token.
    pub fn with_token(self, token: CancellationToken<'_>) -> ExecutionContextBuilder<'_, O> {
        ExecutionContextBuilder {
            token,
            observer: self.observer,
            progress: self.progress,
        }
    }

    /// Installs a synchronous observer, preserving the token and any explicit
    /// progress setting. Detailed progress is enabled by default.
    pub fn with_event<F>(self, observer: F) -> ExecutionContextBuilder<'a, F>
    where
        F: FnMut(CalculationEvent<'_>),
    {
        ExecutionContextBuilder {
            token: self.token,
            observer,
            progress: self.progress.or(Some(true)),
        }
    }

    /// Enables or disables detailed progress reporting, independently of the order
    /// of calls to [`Self::with_event`]. Regular calculation events are unaffected.
    /// Detailed progress is disabled by default without an observer and enabled
    /// by default when an observer is installed. This setting currently controls
    /// AO ERI construction progress.
    pub fn with_progress(mut self, enabled: bool) -> Self {
        self.progress = Some(enabled);
        self
    }

    /// Builds the context, using a non-cancellable token if none was supplied.
    pub fn build(self) -> ExecutionContext<'a, O> {
        ExecutionContext {
            token: self.token,
            observer: self.observer,
            progress: self.progress.unwrap_or(false),
        }
    }
}

/// Shared execution interface for builders and prepared calculations.
pub trait CalculationExecution {
    /// Prepares and executes the requested HF and optional MP2 calculation.
    ///
    /// # Errors
    /// Returns an error if preparation, HF execution, or a requested MP2 calculation fails.
    fn execute(&self) -> Result<CalculationResult, CalculationExecutionError> {
        self.execute_with_context(ExecutionContext::default())
    }

    /// Executes the calculation while reporting progress to the event callback.
    ///
    /// # Errors
    /// Returns an error if preparation, HF execution, or a requested MP2 calculation fails.
    #[deprecated(
        since = "0.1.0-beta.3",
        note = "Use execute_with_context with an ExecutionContext instead. \
                Scheduled for removal in 0.1.0-beta.4."
    )]
    fn execute_with_events(
        &self,
        events: impl FnMut(CalculationEvent<'_>),
    ) -> Result<CalculationResult, CalculationExecutionError> {
        self.execute_with_context(ExecutionContext::builder().with_event(events).build())
    }

    /// Executes the calculation with shared runtime controls and progress reporting.
    ///
    /// # Errors
    /// Returns an error if execution fails or cancellation is acknowledged.
    fn execute_with_context(
        &self,
        context: ExecutionContext<'_, impl FnMut(CalculationEvent<'_>)>,
    ) -> Result<CalculationResult, CalculationExecutionError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cancellation::{CancellationKind, CancellationTokenSource};

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn default_context_is_non_cancellable_and_explicit_token_is_shared() {
        let mut default = ExecutionContext::default();
        let (token, _) = default.split();
        assert!(matches!(token.kind(), CancellationKind::Never(_)));
        assert_eq!(token.check(), Ok(()));

        let supplied = CancellationTokenSource::new();
        let mut context = ExecutionContext::builder()
            .with_token(supplied.token())
            .build();
        let (token, _) = context.split();
        let CancellationKind::Cancellable(borrowed) = token.kind() else {
            panic!("expected cancellable token")
        };
        assert!(std::ptr::eq(borrowed, std::ptr::from_ref(&supplied)));
        supplied.cancel();
        assert!(token.check().is_err());
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn detailed_progress_defaults_and_explicit_overrides() {
        assert!(!ExecutionContext::default().reports_progress());
        let observer = |_: CalculationEvent<'_>| {};
        assert!(ExecutionContext::builder()
            .with_event(observer)
            .build()
            .reports_progress());

        for enabled in [false, true] {
            assert_eq!(
                ExecutionContext::builder()
                    .with_progress(enabled)
                    .with_event(observer)
                    .build()
                    .reports_progress(),
                enabled
            );
            assert_eq!(
                ExecutionContext::builder()
                    .with_event(observer)
                    .with_progress(enabled)
                    .with_token(CancellationToken::never())
                    .build()
                    .reports_progress(),
                enabled
            );
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn contexts_accept_and_forward_never_and_cancellable_tokens() {
        use crate::cancellation::NeverCancellationToken;
        let never = NeverCancellationToken;
        for token in [
            CancellationToken::never(),
            CancellationToken::default(),
            CancellationToken::from(never),
            CancellationToken::from(&never),
        ] {
            let mut first = ExecutionContext::builder().with_token(token).build();
            let (forwarded, _) = first.split();
            let mut second = ExecutionContext::builder().with_token(forwarded).build();
            assert!(matches!(
                second.split().0.kind(),
                CancellationKind::Never(_)
            ));
        }
        let token = CancellationTokenSource::new();
        let mut first = ExecutionContext::builder()
            .with_token(token.token())
            .build();
        let (forwarded, _) = first.split();
        let mut second = ExecutionContext::builder().with_token(forwarded).build();
        let CancellationKind::Cancellable(borrowed) = second.split().0.kind() else {
            panic!("expected cancellable token");
        };
        assert!(std::ptr::eq(borrowed, std::ptr::from_ref(&token)));
    }
}
