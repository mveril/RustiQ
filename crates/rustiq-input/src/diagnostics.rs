use miette::{Diagnostic, NamedSource, SourceSpan};
use thiserror::Error;

#[derive(Debug, Error, Diagnostic)]
#[error("{message}")]
#[diagnostic(code(rustiq::runfile::nickel))]
pub(crate) struct NickelRunfileDiagnostic {
    #[source_code]
    source_code: NamedSource<String>,
    #[label("{label}")]
    span: Option<SourceSpan>,
    message: String,
    label: String,
    #[related]
    details: Vec<NickelDiagnosticDetail>,
}

pub(crate) fn nickel_error(
    source_name: &str,
    source: &str,
    message: String,
    label: String,
    span: Option<SourceSpan>,
) -> NickelRunfileDiagnostic {
    NickelRunfileDiagnostic {
        source_code: NamedSource::new(source_name, source.to_owned()),
        span,
        message: if span.is_some() {
            message
        } else {
            format!("{source_name}: {message}\n{label}")
        },
        label,
        details: Vec::new(),
    }
}

impl NickelRunfileDiagnostic {
    pub(crate) fn with_details(mut self, details: Vec<NickelDiagnosticDetail>) -> Self {
        self.details = details;
        self
    }
}

/// Nickel's own labels and notes, grouped by source file for miette.
#[derive(Debug, Error, Diagnostic)]
#[error("{message}")]
#[diagnostic(code(rustiq::runfile::nickel::detail))]
pub struct NickelDiagnosticDetail {
    pub(crate) message: String,
    #[source_code]
    pub(crate) source_code: Option<NamedSource<String>>,
    #[label(collection)]
    pub(crate) labels: Vec<miette::LabeledSpan>,
    #[help]
    pub(crate) notes: Option<String>,
}

#[derive(Debug, Error, Diagnostic)]
#[error("runfile contains {count} configuration error(s)")]
#[diagnostic(
    code(rustiq::runfile::nickel),
    help("Fix each reported runfile field error.")
)]
struct NickelRunfileErrors {
    count: usize,
    #[related]
    diagnostics: Vec<NickelRunfileDiagnostic>,
}

pub(crate) fn group_nickel_errors(mut diagnostics: Vec<NickelRunfileDiagnostic>) -> miette::Report {
    if diagnostics.len() == 1 {
        diagnostics.remove(0).into()
    } else {
        NickelRunfileErrors {
            count: diagnostics.len(),
            diagnostics,
        }
        .into()
    }
}

pub(crate) fn geometry_error_label<'a>(path: Option<&str>, message: &'a str) -> &'a str {
    path.and_then(|path| message.strip_prefix(path)?.strip_prefix(": "))
        .unwrap_or("invalid inline geometry")
}

#[allow(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "These are case-sensitive TOML field paths, not filesystem extensions"
)]
pub(crate) fn humanized_runfile_error(
    kind: super::nickel::ConfigurationErrorKind,
    path: Option<&str>,
    raw_message: &str,
    default_label: &str,
) -> (String, String) {
    let Some(path) = path else {
        return (
            match kind {
                super::nickel::ConfigurationErrorKind::TomlSyntax => {
                    "The runfile is not valid TOML."
                }
                super::nickel::ConfigurationErrorKind::Contract
                | super::nickel::ConfigurationErrorKind::Domain
                | super::nickel::ConfigurationErrorKind::Geometry => {
                    "The runfile configuration is invalid."
                }
            }
            .to_string(),
            default_label.trim().to_string(),
        );
    };

    match path {
        _ if kind == super::nickel::ConfigurationErrorKind::Geometry => (
            raw_message.to_owned(),
            geometry_error_label(Some(path), raw_message).to_owned(),
        ),
        "basis.name" => (
            "The basis set must be written as a string.".to_string(),
            "expected a basis set name, for example name = \"sto-3g\"".to_string(),
        ),
        "molecule.geometry" => (
            "The molecule geometry must be a non-empty file path or an inline atom record; prefer relative paths using / separators for portability.".to_string(),
            "expected a geometry file path or inline geometry record".to_string(),
        ),
        "molecule.charge" => (
            "The molecule charge must be an integer.".to_string(),
            "expected an integer charge".to_string(),
        ),
        "molecule.multiplicity" => (
            "The molecule multiplicity must be an integer greater than zero.".to_string(),
            "expected a positive spin multiplicity".to_string(),
        ),
        "molecule.units" => (
            "The molecule unit must be one of the supported unit names.".to_string(),
            "expected Bohr or Angstrom".to_string(),
        ),
        "method.hf.max_iterations" => (
            "The HF iteration limit must be an integer greater than zero.".to_string(),
            "expected a positive iteration count".to_string(),
        ),
        "method.hf.convergence_threshold" => (
            "The HF convergence threshold must be a positive finite number.".to_string(),
            "expected a positive finite threshold".to_string(),
        ),
        "method.hf.orthogonalization.linear_dependency_threshold" => (
            "The HF linear dependency threshold must be a non-negative finite number.".to_string(),
            "expected a non-negative finite threshold".to_string(),
        ),
        "integrals.schwarz_threshold" => (
            "The ERI Schwarz threshold must be a non-negative finite number.".to_string(),
            "expected a non-negative finite threshold".to_string(),
        ),
        "integrals.memory_limit" => (
            "The AO ERI memory limit must be a positive byte size, an integer from 1% through 100%, or auto.".to_string(),
            "expected a string such as \"512 MiB\", \"75%\", or \"auto\"".to_string(),
        ),
        "method.hf.diis.enabled" => (
            "The DIIS flag must be a boolean.".to_string(),
            "expected true or false".to_string(),
        ),
        "method.hf.diis.max_history" => (
            "The DIIS history size must be an integer greater than or equal to 2.".to_string(),
            "expected a DIIS history size of at least 2".to_string(),
        ),
        "method.mp2.frozen_orbitals" => (
            "The MP2 frozen orbital count must be a non-negative integer.".to_string(),
            "expected a count of frozen orbitals".to_string(),
        ),
        "method.mp2.memory_limit" => (
            "The MP2 memory limit must be a positive byte size, an integer from 1% through 100%, or auto.".to_string(),
            "expected a string such as \"512 MiB\", \"75%\", or \"auto\"".to_string(),
        ),
        "method.hf.guess" => (
            "The HF density guess must be configured as a table.".to_string(),
            "expected a density guess configuration".to_string(),
        ),
        _ if path.ends_with(".std_dev") => (
            "The normal distribution standard deviation must be positive and finite.".to_string(),
            "expected a positive finite standard deviation".to_string(),
        ),
        _ if path.ends_with(".min") => (
            "The uniform distribution minimum must be a finite number.".to_string(),
            "expected a finite lower bound".to_string(),
        ),
        _ if path.ends_with(".max") => (
            "The uniform distribution maximum must be finite and greater than the minimum."
                .to_string(),
            "expected a valid upper bound".to_string(),
        ),
        _ => (
            format!("The value at `{path}` is invalid."),
            raw_message.trim().to_string(),
        ),
    }
}
