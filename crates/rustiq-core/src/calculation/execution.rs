pub use crate::mp2::Mp2MemoryPlan;
use std::time::Duration;

use super::{CalculationExecutionError, HfOutcome, ScfSetupStep};
use crate::{
    basis::Basis,
    cancellation::CancellationToken,
    calculation::{ScfIteration, ScfResult},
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

/// Synchronous notifications in scientific execution order.
///
/// References are valid during the callback; retaining data requires copying it.
/// Basis preparation precedes HF setup and iterations (including finalization).
/// Completed HF is reported before optional MP2, even if MP2 subsequently fails.
/// `CalculationCompleted` follows all requested stages and is absent on errors.
/// Standalone `run_hf_with_context` reports HF completion only.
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
/// The default context owns a fresh cancellation token and reports no events.
/// Use `new` to borrow a token shared with a controller, and `with_observer`
/// to install a synchronous, statically dispatched observer.
#[must_use]
pub struct ExecutionContext<'a, O = fn(CalculationEvent<'_>)> {
    token: ExecutionToken<'a>,
    observer: O,
}

enum ExecutionToken<'a> {
    Owned(CancellationToken),
    Borrowed(&'a CancellationToken),
}

impl<'a> ExecutionContext<'a> {
    /// Creates a context borrowing an externally controlled cancellation token.
    pub fn new(token: &'a CancellationToken) -> Self {
        Self {
            token: ExecutionToken::Borrowed(token),
            observer: |_| {},
        }
    }
}

impl Default for ExecutionContext<'_> {
    fn default() -> Self {
        Self {
            token: ExecutionToken::Owned(CancellationToken::new()),
            observer: |_| {},
        }
    }
}

impl<'a, O> ExecutionContext<'a, O> {
    /// Replaces the observer without changing cancellation ownership.
    pub fn with_observer<F>(self, observer: F) -> ExecutionContext<'a, F>
    where
        F: FnMut(CalculationEvent<'_>),
    {
        ExecutionContext {
            token: self.token,
            observer,
        }
    }

    /// Borrows the cancellation token and observer for an execution stage.
    pub fn split(&mut self) -> (&CancellationToken, &mut O) {
        let token: &CancellationToken = match &self.token {
            ExecutionToken::Owned(token) => token,
            ExecutionToken::Borrowed(token) => token,
        };
        (token, &mut self.observer)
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
    #[deprecated(note = "Use execute_with_context with an ExecutionContext instead")]
    fn execute_with_events(
        &self,
        events: impl FnMut(CalculationEvent<'_>),
    ) -> Result<CalculationResult, CalculationExecutionError> {
        self.execute_with_context(ExecutionContext::default().with_observer(events))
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
