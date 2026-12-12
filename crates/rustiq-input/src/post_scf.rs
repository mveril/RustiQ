use crate::config::ResolvedMp2Config;

/// Read-only post-SCF settings validated against the dedicated input contracts.
/// Scientific compatibility with the existing HF reference is checked separately.
#[derive(Debug, Clone, PartialEq)]
pub struct PostScfInput {
    mp2: Option<ResolvedMp2Config>,
}

impl PostScfInput {
    pub(crate) fn new(mp2: Option<ResolvedMp2Config>) -> Self {
        Self { mp2 }
    }

    /// Return the requested MP2 settings, if present.
    #[must_use]
    pub fn mp2(&self) -> Option<&ResolvedMp2Config> {
        self.mp2.as_ref()
    }
}
