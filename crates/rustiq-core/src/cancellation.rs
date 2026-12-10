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

impl NeverCancellationToken {
    /// Creates a token that cannot be cancelled.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Returns false because this token cannot be cancelled.
    #[must_use]
    pub const fn is_cancelled(&self) -> bool {
        false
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
#[derive(Debug, Default)]
pub struct CancellationToken {
    cancelled: AtomicBool,
}

/// A read-only, runtime-selected cancellation token.
///
/// This handle can be checked or forwarded without granting the ability to
/// request cancellation. Retain the original [`CancellationToken`] to cancel.
#[derive(Debug, Clone, Copy)]
pub struct CancellationRef<'a> {
    inner: CancellationKind<'a>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum CancellationKind<'a> {
    /// A shared cancellable token.
    Cancellable(&'a CancellationToken),
    /// A token that cannot be cancelled.
    Never(NeverCancellationToken),
}

impl Default for CancellationRef<'_> {
    fn default() -> Self {
        Self::from(NeverCancellationToken)
    }
}

impl<'a> From<&'a CancellationToken> for CancellationRef<'a> {
    fn from(token: &'a CancellationToken) -> Self {
        Self {
            inner: CancellationKind::Cancellable(token),
        }
    }
}
impl From<NeverCancellationToken> for CancellationRef<'_> {
    fn from(token: NeverCancellationToken) -> Self {
        Self {
            inner: CancellationKind::Never(token),
        }
    }
}
impl From<&NeverCancellationToken> for CancellationRef<'_> {
    fn from(token: &NeverCancellationToken) -> Self {
        Self::from(*token)
    }
}
impl<'a> CancellationRef<'a> {
    #[inline]
    pub(crate) fn kind(self) -> CancellationKind<'a> {
        self.inner
    }

    /// Returns whether cancellation was requested.
    #[must_use]
    pub fn is_cancelled(self) -> bool {
        match self.inner {
            CancellationKind::Cancellable(token) => token.is_cancelled(),
            CancellationKind::Never(token) => token.is_cancelled(),
        }
    }
    /// Checks for a cancellation request.
    ///
    /// # Errors
    /// Returns [`Cancelled`] if cancellation was requested.
    pub fn check(self) -> Result<(), Cancelled> {
        match self.inner {
            CancellationKind::Cancellable(token) => token.check(),
            CancellationKind::Never(token) => token.check().map_err(Into::into),
        }
    }
}

impl CancellationToken {
    /// Creates a token without a cancellation request.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
        }
    }
    /// Requests cancellation. Repeated requests have no additional effect.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
    /// Returns whether cancellation has been requested.
    #[inline]
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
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
        assert!(!NeverCancellationToken.is_cancelled());
    }

    #[test]
    fn cancellation_refs_preserve_token_identity_and_never_variants() {
        assert!(matches!(
            CancellationRef::default().kind(),
            CancellationKind::Never(_)
        ));
        let token = CancellationToken::new();
        let reference = CancellationRef::from(&token);
        let CancellationKind::Cancellable(borrowed) = reference.kind() else {
            panic!("expected cancellable token")
        };
        assert!(std::ptr::eq(borrowed, std::ptr::from_ref(&token)));
        assert!(matches!(
            CancellationRef::from(NeverCancellationToken).kind(),
            CancellationKind::Never(_)
        ));
        assert!(matches!(
            CancellationRef::from(&NeverCancellationToken).kind(),
            CancellationKind::Never(_)
        ));
        token.cancel();
        assert!(reference.is_cancelled());
        assert_eq!(reference.check(), Err(Cancelled));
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
