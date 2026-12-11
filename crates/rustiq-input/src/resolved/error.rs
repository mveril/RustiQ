#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ResolutionError {
    #[error("at least one calculation is required")]
    EmptyInput,
    #[error("calculation index {index} is out of bounds for a batch of length {len}")]
    IndexOutOfBounds { index: usize, len: usize },
    #[error("expected one calculation, found {count}")]
    UnsupportedBatch { count: usize },
    #[error("invalid configuration value at {field}: {message}")]
    InvalidValue {
        field: &'static str,
        message: String,
    },
}
