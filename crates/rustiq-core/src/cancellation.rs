//! Runtime-independent cooperative cancellation primitives.

use std::{
    convert::Infallible,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use std::time::Instant;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
use web_time::Instant;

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

impl CancellationCheck for CancellationTokenSource {
    type Error = Cancelled;

    #[inline]
    fn check(&self) -> Result<(), Self::Error> {
        self.check()
    }
}

impl NeverCancellationToken {
    /// Returns false because this token cannot be cancelled.
    #[must_use]
    pub const fn can_be_cancelled(&self) -> bool {
        false
    }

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

/// The source of a thread-safe, irreversible cancellation request.
///
/// Inspired by .NET's separation of the cancellation source and its read-only
/// token. Use [`Self::token`] to pass the ability to observe cancellation.
///
/// This flag does not synchronize access to unrelated data. A caller may share
/// a reference between scoped threads or use `Arc` for independent ownership.
#[derive(Debug, Default)]
pub struct CancellationTokenSource {
    cancelled: AtomicBool,
    timeout: Option<(Instant, Duration)>,
}

/// A read-only, runtime-selected cancellation token.
///
/// Obtain one from a [`CancellationTokenSource`] or use [`Self::never`] for a
/// non-cancellable token.
///
/// This handle can be checked or forwarded without granting the ability to
/// request cancellation. Retain the original [`CancellationTokenSource`] to cancel.
#[derive(Debug, Clone, Copy)]
pub struct CancellationToken<'a> {
    inner: CancellationKind<'a>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum CancellationKind<'a> {
    /// A shared cancellable token.
    Cancellable(&'a CancellationTokenSource),
    /// A token that cannot be cancelled.
    Never(NeverCancellationToken),
}

impl Default for CancellationToken<'_> {
    fn default() -> Self {
        Self::never()
    }
}

impl From<NeverCancellationToken> for CancellationToken<'_> {
    fn from(token: NeverCancellationToken) -> Self {
        Self {
            inner: CancellationKind::Never(token),
        }
    }
}
impl From<&NeverCancellationToken> for CancellationToken<'_> {
    fn from(token: &NeverCancellationToken) -> Self {
        Self::from(*token)
    }
}
impl<'a> CancellationToken<'a> {
    /// Returns whether this token is linked to a cancellation source.
    ///
    /// This capability remains true after cancellation; use [`Self::is_cancelled`]
    /// to inspect whether cancellation has actually been requested.
    ///
    /// ```
    /// use rustiq_core::cancellation::{CancellationToken, CancellationTokenSource};
    /// const NEVER_CAN_CANCEL: bool = CancellationToken::never().can_be_cancelled();
    /// assert!(!NEVER_CAN_CANCEL);
    /// let source = CancellationTokenSource::new();
    /// assert!(source.token().can_be_cancelled());
    /// source.cancel();
    /// assert!(source.token().can_be_cancelled());
    /// assert!(source.token().is_cancelled());
    /// ```
    #[must_use]
    pub const fn can_be_cancelled(self) -> bool {
        matches!(self.inner, CancellationKind::Cancellable(_))
    }

    /// Creates a token that can never be cancelled.
    #[must_use]
    pub const fn never() -> Self {
        Self {
            inner: CancellationKind::Never(NeverCancellationToken),
        }
    }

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

impl CancellationTokenSource {
    /// Creates a source without a cancellation request.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            timeout: None,
        }
    }
    /// Creates a source whose timeout starts immediately.
    ///
    /// Expiry is checked cooperatively, without a background thread. A zero
    /// duration is already expired. Use a fresh source for a new deadline.
    /// Manual cancellation can request cancellation sooner. A completed result
    /// is not revoked when the deadline subsequently expires; other errors are
    /// preserved by the operation that produced them.
    ///
    /// ```
    /// use std::time::Duration;
    /// use rustiq_core::cancellation::CancellationTokenSource;
    /// let source = CancellationTokenSource::with_timeout(Duration::ZERO);
    /// assert!(source.token().is_cancelled());
    /// ```
    #[must_use]
    pub fn with_timeout(timeout: Duration) -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            timeout: Some((Instant::now(), timeout)),
        }
    }

    /// Returns a read-only token borrowing this source.
    #[must_use]
    pub const fn token(&self) -> CancellationToken<'_> {
        CancellationToken {
            inner: CancellationKind::Cancellable(self),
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
        if self.cancelled.load(Ordering::Relaxed) {
            return true;
        }
        if self
            .timeout
            .as_ref()
            .is_some_and(|(start, duration)| start.elapsed() >= *duration)
        {
            self.cancel();
            return true;
        }
        false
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

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn cancellation_capability_is_const_and_independent_of_request_state() {
        static SOURCE: CancellationTokenSource = CancellationTokenSource::new();
        const NEVER: bool = CancellationToken::never().can_be_cancelled();
        const ZERO_SIZED_NEVER: bool = NeverCancellationToken::new().can_be_cancelled();
        const CANCELLABLE: bool = SOURCE.token().can_be_cancelled();
        assert_eq!((NEVER, ZERO_SIZED_NEVER, CANCELLABLE), (false, false, true));

        let source = CancellationTokenSource::new();
        let token = source.token();
        assert!(token.can_be_cancelled());
        assert!(!token.is_cancelled());
        source.cancel();
        assert!(token.can_be_cancelled());
        assert!(token.is_cancelled());
        assert!(!CancellationToken::default().can_be_cancelled());
        assert!(!CancellationToken::from(NeverCancellationToken).can_be_cancelled());
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn timed_sources_share_irreversible_cancellation() {
        let source = CancellationTokenSource::with_timeout(Duration::ZERO);
        let first = source.token();
        let copy = first;
        assert!(first.can_be_cancelled());
        assert_eq!(copy.check(), Err(Cancelled));
        assert!(first.is_cancelled());
        let future = CancellationTokenSource::with_timeout(Duration::MAX);
        assert!(!future.is_cancelled());
        future.cancel();
        assert!(future.token().is_cancelled());
        assert!(!CancellationTokenSource::default().is_cancelled());
        assert!(!CancellationToken::never().is_cancelled());
    }

    // Keep the assertions identical while each host uses its own timer.
    macro_rules! timeout_expiration_checks {
        ($wait:expr) => {{
            let zero = CancellationTokenSource::with_timeout(Duration::ZERO);
            assert_eq!(zero.token().check(), Err(Cancelled));
            let source = CancellationTokenSource::with_timeout(Duration::from_millis(20));
            let token = source.token();
            let copy = token;
            $wait;
            assert!(zero.token().is_cancelled());
            assert_eq!(token.check(), Err(Cancelled));
            assert!(copy.is_cancelled());
            assert!(source.is_cancelled());
        }};
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn zero_and_nonzero_timeouts_expire() {
        timeout_expiration_checks!(std::thread::sleep(Duration::from_millis(60)));
    }

    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    #[wasm_bindgen_test::wasm_bindgen_test]
    async fn zero_and_nonzero_timeouts_expire() {
        use wasm_bindgen::JsCast;
        timeout_expiration_checks!({
            // Start the host timer only after creating the cancellation source.
            let timer = js_sys::Promise::new(&mut |resolve, _reject| {
                let global = js_sys::global();
                let set_timeout = js_sys::Reflect::get(&global, &"setTimeout".into())
                    .unwrap()
                    .dyn_into::<js_sys::Function>()
                    .unwrap();
                set_timeout.call2(&global, &resolve, &60.into()).unwrap();
            });
            wasm_bindgen_futures::JsFuture::from(timer).await.unwrap();
        });
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn never_token_is_zero_sized_and_infallible() {
        assert_eq!(std::mem::size_of::<NeverCancellationToken>(), 0);
        let result: Result<(), Infallible> = NeverCancellationToken::new().check();
        assert_eq!(result, Ok(()));
        assert!(!NeverCancellationToken.is_cancelled());
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn tokens_preserve_source_identity_and_never_variants() {
        assert!(matches!(
            CancellationToken::never().kind(),
            CancellationKind::Never(_)
        ));
        assert!(matches!(
            CancellationToken::default().kind(),
            CancellationKind::Never(_)
        ));
        let token = CancellationTokenSource::new();
        let reference = token.token();
        let CancellationKind::Cancellable(borrowed) = reference.kind() else {
            panic!("expected cancellable token")
        };
        assert!(std::ptr::eq(borrowed, std::ptr::from_ref(&token)));
        assert!(matches!(
            CancellationToken::from(NeverCancellationToken).kind(),
            CancellationKind::Never(_)
        ));
        assert!(matches!(
            CancellationToken::from(&NeverCancellationToken).kind(),
            CancellationKind::Never(_)
        ));
        token.cancel();
        assert!(reference.is_cancelled());
        assert_eq!(reference.check(), Err(Cancelled));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn cancellation_is_irreversible_and_idempotent() {
        let token = CancellationTokenSource::default();
        assert_eq!(token.check(), Ok(()));
        token.cancel();
        token.cancel();
        assert_eq!(token.check(), Err(Cancelled));
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native threads or panic unwinding"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn request_is_visible_across_threads() {
        let token = CancellationTokenSource::new();
        std::thread::scope(|scope| {
            scope.spawn(|| token.cancel()).join().unwrap();
            assert!(token.is_cancelled());
        });
    }
}
