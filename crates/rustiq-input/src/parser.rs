#[must_use]
pub fn configuration_report(
    source_name: &str,
    toml_content: &str,
    source_map: Option<&super::source_map::TomlSourceMap>,
    errors: Vec<super::nickel::ConfigurationError>,
) -> miette::Report {
    let diagnostics = errors
        .into_iter()
        .map(|error| {
            let (path, span) = match source_map {
                Some(source_map) => {
                    source_map.error_location(error.path.as_deref(), &error.message)
                }
                None => (None, error.span),
            };
            let default_label = error
                .message
                .lines()
                .next()
                .unwrap_or("invalid configuration");
            let (message, label) = super::diagnostics::humanized_runfile_error(
                error.kind,
                path.as_deref(),
                &error.message,
                default_label,
            );
            super::diagnostics::nickel_error(source_name, toml_content, message, label, span)
                .with_details(error.details)
        })
        .collect();
    super::diagnostics::group_nickel_errors(diagnostics)
}
