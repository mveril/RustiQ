/// Failure to convert an input value to or from a scientific configuration.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ConversionError {
    #[error("invalid configuration value at {field}: {message}")]
    InvalidValue {
        field: &'static str,
        message: String,
    },
}
