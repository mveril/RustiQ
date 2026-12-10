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
    token: ExecutionToken<'a>,
    observer: O,
}

enum ExecutionToken<'a> {
    Owned(CancellationToken),
    Borrowed(&'a CancellationToken),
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

impl<O> ExecutionContext<'_, O> {
    /// Borrows the cancellation token and observer for an execution stage.
    ///
    /// If no token was supplied, the returned token cannot be cancelled.
    pub fn split(&mut self) -> (&CancellationToken, &mut O) {
        let token: &CancellationToken = match &self.token {
            ExecutionToken::Owned(token) => token,
            ExecutionToken::Borrowed(token) => token,
        };
        (token, &mut self.observer)
    }
}

/// Configures the runtime controls of an execution.
///
/// Both options are independent and optional. The observer retains its
/// concrete type, so no heap allocation or dynamic dispatch is required
/// for a caller-provided observer.
///
/// ```
/// use rustiq_core::prelude::*;
///
/// let token = CancellationToken::new();
/// let context = ExecutionContext::builder()
///     .with_token(&token)
///     .with_event(|event| println!("{event:?}"))
///     .build();
/// ```
#[must_use]
pub struct ExecutionContextBuilder<'a, O = fn(CalculationEvent<'_>)> {
    token: Option<&'a CancellationToken>,
    observer: O,
}

impl ExecutionContextBuilder<'_> {
    /// Creates a builder with no external token or event observer.
    pub fn new() -> Self {
        Self {
            token: None,
            observer: |_| {},
        }
    }
}

impl Default for ExecutionContextBuilder<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a, O> ExecutionContextBuilder<'a, O> {
    /// Borrows a token shared with an external controller.
    pub fn with_token(self, token: &CancellationToken) -> ExecutionContextBuilder<'_, O> {
        ExecutionContextBuilder {
            token: Some(token),
            observer: self.observer,
        }
    }

    /// Replaces the synchronous event observer, preserving the token.
    pub fn with_event<F>(self, observer: F) -> ExecutionContextBuilder<'a, F>
    where
        F: FnMut(CalculationEvent<'_>),
    {
        ExecutionContextBuilder {
            token: self.token,
            observer,
        }
    }

    /// Builds the context, using a non-cancellable token if none was supplied.
    pub fn build(self) -> ExecutionContext<'a, O> {
        let token = match self.token {
            Some(token) => ExecutionToken::Borrowed(token),
            None => ExecutionToken::Owned(CancellationToken::never()),
        };
        ExecutionContext {
            token,
            observer: self.observer,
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

    #[test]
    fn default_context_is_non_cancellable_and_explicit_token_is_shared() {
        let mut default = ExecutionContext::default();
        let (token, _) = default.split();
        assert!(matches!(
            token.kind(),
            crate::cancellation::CancellationRef::Never(_)
        ));
        token.cancel();
        assert_eq!(token.check(), Ok(()));

        let supplied = CancellationToken::new();
        let mut context = ExecutionContext::builder().with_token(&supplied).build();
        let (token, _) = context.split();
        assert!(std::ptr::eq(token, std::ptr::from_ref(&supplied)));
        supplied.cancel();
        assert!(token.check().is_err());
    }
}
