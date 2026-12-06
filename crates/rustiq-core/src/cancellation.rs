//! Runtime-independent cooperative cancellation primitives.

use std::sync::atomic::{AtomicBool, Ordering};

/// A thread-safe, irreversible cancellation request.
///
/// This flag does not synchronize access to unrelated data. A caller may share
/// a reference between scoped threads or use `Arc` for independent ownership.
#[derive(Debug, Default)]
pub struct CancellationToken {
    cancelled: AtomicBool,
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

#[cfg(test)]
mod tests {
    use super::*;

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
