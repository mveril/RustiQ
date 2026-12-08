//! Parse and serialize RustiQ runfiles independently of scientific execution.
//!
//! String parsing via [`ParsedInput`] accepts trusted TOML or Nickel. Use the
//! named functions when the format or source origin is known.
mod diagnostics;
mod memory_limit;
mod nickel;
pub mod output;
mod parsed_input;
mod parser;
pub mod resolved;
mod source_map;
use miette::{miette, IntoDiagnostic, Result};
use std::{fs::read_to_string, path::Path};

use parser::configuration_report;

pub use memory_limit::MemoryLimit;
pub use parsed_input::ParsedInput;
pub use source_map::TomlSourceMap;

/// A configuration that may be edited and must be validated before use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Editable;

/// A read-only configuration that satisfies the frontend contracts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Validated;

/// Parse a named TOML source using the embedded Nickel contracts.
/// Returns a read-only [`ParsedInput<Validated>`].
///
/// The name labels diagnostics. Geometry paths remain unresolved and no
/// external resources are loaded.
///
/// # Errors
///
/// Returns a report containing syntax or configuration diagnostics.
pub fn parse_toml(name: &str, source: &str) -> Result<ParsedInput> {
    parse_toml_with_locations(name, source).map(|(input, _)| input)
}

/// Parse named TOML and return byte spans for explicitly supplied fields.
///
/// # Errors
///
/// Returns structured diagnostics for invalid input.
pub fn parse_toml_with_locations(name: &str, source: &str) -> Result<(ParsedInput, TomlSourceMap)> {
    let (result, locations) = nickel::parse_toml_with_locations(name, source);
    let input =
        result.map_err(|errors| configuration_report(name, source, locations.as_ref(), errors))?;
    let locations = locations.ok_or_else(|| miette!("missing TOML source locations"))?;
    Ok((input, locations))
}

/// Read the optional MP2 settings from named TOML for an existing HF result.
/// Other calculation sections are not used by this operation.
///
/// # Errors
///
/// Returns structured diagnostics for invalid TOML or MP2 settings.
pub use nickel::parse_post_scf_toml;

/// Parse a named Nickel source. Relative imports follow Nickel's filesystem
/// resolution from the source path and then from each importing file.
/// This entry point allows filesystem imports using the process's permissions
/// and must be used only for trusted input. An in-memory source name is not
/// an import boundary. There is currently no restricted or disabled mode.
///
/// # Errors
///
/// Returns a report containing syntax, import, or configuration diagnostics.
pub use nickel::parse_nickel;

/// Read and parse a TOML file.
///
/// # Errors
///
/// Returns a report if the file cannot be read or its contents are invalid.
pub fn parse_toml_file(path: &Path) -> Result<ParsedInput> {
    let source = read_to_string(path).into_diagnostic()?;
    parse_toml(&path.to_string_lossy(), &source)
}

/// Read and parse a Nickel file, using its path as the import origin.
///
/// # Errors
///
/// Returns a report if the file or an import cannot be read or the input is invalid.
pub fn parse_nickel_file(path: &Path) -> Result<ParsedInput> {
    let source = read_to_string(path).into_diagnostic()?;
    parse_nickel(&path.to_string_lossy(), &source)
}
