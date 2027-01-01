use crate::{
    diagnostics::{group_nickel_errors, humanized_runfile_error, nickel_error},
    nickel::ConfigurationError,
    TomlSourceMap,
};
use miette::Report;

#[must_use]
pub fn configuration_report(
    source_name: &str,
    toml_content: &str,
    source_map: Option<&TomlSourceMap>,
    errors: Vec<ConfigurationError>,
) -> Report {
    let diagnostics = errors
        .into_iter()
        .map(|error| {
            let (path, span) = match source_map {
                Some(source_map) => {
                    let (path, span) =
                        source_map.error_location(error.path.as_deref(), &error.message);
                    (
                        path,
                        if error.kind == crate::nickel::ConfigurationErrorKind::Geometry {
                            error.span
                        } else {
                            span
                        },
                    )
                }
                None => (None, error.span),
            };
            let default_label = error
                .message
                .lines()
                .next()
                .unwrap_or("invalid configuration");
            let (message, label) =
                humanized_runfile_error(error.kind, path.as_deref(), &error.message, default_label);
            // Pre-validation errors have a source span but no completed source map.
            // Keep their source name and reason visible in plain-text reports too.
            let message = if source_map.is_none()
                && error.kind == crate::nickel::ConfigurationErrorKind::Domain
                && span.is_some()
            {
                format!("{source_name}: {message}\n{label}")
            } else {
                message
            };
            nickel_error(source_name, toml_content, message, label, span)
                .with_details(error.details)
        })
        .collect();
    group_nickel_errors(diagnostics)
}
