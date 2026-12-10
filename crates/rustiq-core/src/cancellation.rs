//! Runtime-independent cooperative cancellation primitives.

use std::{
    convert::Infallible,
    sync::atomic::{AtomicBool, Ordering},
};

/// A zero-sized token that never requests cancellation.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct NeverCancellationToken;

pub(crate) trait CancellationCheck: Sync {
    type Error: Send + Into<Cancelled>;
    fn check(&self) -> Result<(), Self::Error>;

    #[inline]
    fn check_cancelled(&self) -> Result<(), Cancelled> {
        self.check().map_err(Into::into)
    }
}

impl CancellationCheck for NeverCancellationToken {
    type Error = Infallible;

    #[inline]
    fn check(&self) -> Result<(), Self::Error> {
        self.check()
    }
}

impl CancellationCheck for CancellationToken {
    type Error = Cancelled;

    #[inline]
    fn check(&self) -> Result<(), Self::Error> {
        self.check()
    }
}

impl CancellationCheck for AtomicBool {
    type Error = Cancelled;

    #[inline]
    fn check(&self) -> Result<(), Self::Error> {
        if self.load(Ordering::Relaxed) {
            Err(Cancelled)
        } else {
            Ok(())
        }
    }
}

impl NeverCancellationToken {
    /// Creates a token that cannot be cancelled.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Checks for cancellation, which is impossible for this token.
    ///
    /// # Errors
    /// This method cannot return an error.
    #[inline]
    #[must_use]
    pub const fn check(&self) -> Result<(), Infallible> {
        Ok(())
    }
}

/// A thread-safe, irreversible cancellation request.
///
/// This flag does not synchronize access to unrelated data. A caller may share
/// a reference between scoped threads or use `Arc` for independent ownership.
#[derive(Debug)]
pub struct CancellationToken {
    state: CancellationState,
}

#[derive(Debug)]
enum CancellationState {
    Cancellable(AtomicBool),
    Never(NeverCancellationToken),
}

pub(crate) enum CancellationRef<'a> {
    Cancellable(&'a AtomicBool),
    Never(&'a NeverCancellationToken),
}

impl Default for CancellationToken {
    fn default() -> Self {
        Self::new()
    }
}

impl CancellationToken {
    /// Creates a token without a cancellation request.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: CancellationState::Cancellable(AtomicBool::new(false)),
        }
    }

    pub(crate) const fn never() -> Self {
        Self {
            state: CancellationState::Never(NeverCancellationToken),
        }
    }

    pub(crate) fn kind(&self) -> CancellationRef<'_> {
        match &self.state {
            CancellationState::Never(token) => CancellationRef::Never(token),
            CancellationState::Cancellable(token) => CancellationRef::Cancellable(token),
        }
    }

    /// Requests cancellation. Repeated requests have no additional effect.
    pub fn cancel(&self) {
        if let CancellationState::Cancellable(cancelled) = &self.state {
            cancelled.store(true, Ordering::Relaxed);
        }
    }

    /// Returns whether cancellation has been requested.
    #[inline]
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        match &self.state {
            CancellationState::Cancellable(cancelled) => cancelled.load(Ordering::Relaxed),
            CancellationState::Never(_) => false,
        }
    }

    /// Checks for a cancellation request.
    ///
    /// # Errors
    /// Returns [`Cancelled`] if cancellation was requested.
    #[inline]
    pub fn check(&self) -> Result<(), Cancelled> {
        if self.is_cancelled() {
            Err(Cancelled)
        } else {
            Ok(())
        }
    }
}

/// A cooperative operation acknowledged a cancellation request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("operation cancelled")]
pub struct Cancelled;

impl From<Infallible> for Cancelled {
    fn from(value: Infallible) -> Self {
        match value {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_token_is_zero_sized_and_infallible() {
        assert_eq!(std::mem::size_of::<NeverCancellationToken>(), 0);
        let result: Result<(), Infallible> = NeverCancellationToken::new().check();
        assert_eq!(result, Ok(()));
    }

    #[test]
    fn cancellation_is_irreversible_and_idempotent() {
        let token = CancellationToken::default();
        assert_eq!(token.check(), Ok(()));
        token.cancel();
        token.cancel();
        assert_eq!(token.check(), Err(Cancelled));
    }

    #[test]
    fn request_is_visible_across_threads() {
        let token = CancellationToken::new();
        std::thread::scope(|scope| {
            scope.spawn(|| token.cancel()).join().unwrap();
            assert!(token.is_cancelled());
        });
    }
}
