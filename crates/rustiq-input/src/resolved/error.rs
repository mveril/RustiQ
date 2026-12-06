#[derive(Debug, thiserror::Error)]
pub enum ResolutionError {
    #[error("at least one calculation is required")]
    EmptyInput,
    #[error("expected one calculation, found {count}")]
    UnsupportedBatch { count: usize },
    #[error("invalid configuration value at {field}: {message}")]
    InvalidValue {
        field: &'static str,
        message: String,
    },
}
