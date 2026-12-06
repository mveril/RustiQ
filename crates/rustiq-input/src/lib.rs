//! Resolve and serialize RustiQ runfiles independently of scientific execution.
mod diagnostics;
mod nickel;
pub mod output;
mod parser;
pub mod resolved;
mod source_map;
use bytesize::ByteSize;
use serde::{Deserialize, Serialize};
pub use source_map::TomlSourceMap;

/// Memory limit selected for an MP2 calculation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MemoryLimit {
    /// Choose a limit from available system memory.
    #[default]
    Auto,
    /// An exact fixed limit in bytes.
    Fixed(ByteSize),
}

impl MemoryLimit {
    /// Parse `auto` or a positive byte size with an explicit unit.
    ///
    /// # Errors
    ///
    /// Returns an error if the input cannot be represented or violates the contract.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if text.eq_ignore_ascii_case("auto") {
            return Ok(Self::Auto);
        }
        if !text.chars().any(|c| c.is_ascii_alphabetic()) {
            return Err("MP2 memory limit requires a unit, for example 512 MiB".into());
        }
        let size = text.parse::<ByteSize>().map_err(|error| error.clone())?;
        let limit = Self::Fixed(size);
        limit.validate()?;
        Ok(limit)
    }

    /// Check that a fixed size is positive and fits the addressable range.
    ///
    /// # Errors
    ///
    /// Returns an error for zero or a size greater than `isize::MAX`.
    pub fn validate(self) -> Result<(), &'static str> {
        if matches!(self, Self::Fixed(size) if size.as_u64() == 0 || size.as_u64() > isize::MAX as u64)
        {
            return Err("MP2 memory limit must be positive and fit the addressable range");
        }
        Ok(())
    }

    /// Format a limit without losing any fixed bytes.
    #[must_use]
    pub fn exact(self) -> String {
        let Self::Fixed(size) = self else {
            return "auto".into();
        };
        let bytes = size.as_u64();
        for (unit, scale) in [("GiB", 1u64 << 30), ("MiB", 1 << 20), ("KiB", 1 << 10)] {
            if bytes % scale == 0 {
                return format!("{} {unit}", bytes / scale);
            }
        }
        format!("{bytes} B")
    }
}

impl Serialize for MemoryLimit {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.validate().map_err(serde::ser::Error::custom)?;
        serializer.serialize_str(&self.exact())
    }
}

impl<'de> Deserialize<'de> for MemoryLimit {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::parse(&String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

/// Resolve a named TOML source using the embedded Nickel contracts.
///
/// The name labels diagnostics. Geometry paths remain unresolved and no
/// external resources are loaded.
///
/// # Errors
///
/// Returns a report containing syntax or configuration diagnostics.
pub fn parse_toml(name: &str, source: &str) -> miette::Result<resolved::ResolvedInput> {
    parse_toml_with_locations(name, source).map(|(input, _)| input)
}

/// Resolve named TOML and return byte spans for explicitly supplied fields.
///
/// # Errors
///
/// Returns structured diagnostics for invalid input.
pub fn parse_toml_with_locations(
    name: &str,
    source: &str,
) -> miette::Result<(resolved::ResolvedInput, TomlSourceMap)> {
    let (result, locations) = nickel::resolve_toml_with_locations(name, source);
    let input = result
        .map_err(|errors| parser::configuration_report(name, source, locations.as_ref(), errors))?;
    let locations = locations.ok_or_else(|| miette::miette!("missing TOML source locations"))?;
    Ok((input, locations))
}

/// Read the optional MP2 settings from named TOML for an existing HF result.
/// Other calculation sections are not used by this operation.
///
/// # Errors
///
/// Returns structured diagnostics for invalid TOML or MP2 settings.
pub use nickel::resolve_post_scf as parse_post_scf_toml;

/// Resolve a named Nickel source. Relative imports follow Nickel's filesystem
/// resolution from the source path and then from each importing file.
/// This entry point allows filesystem imports using the process's permissions
/// and must be used only for trusted input. An in-memory source name is not
/// an import boundary. There is currently no restricted or disabled mode.
///
/// # Errors
///
/// Returns a report containing syntax, import, or configuration diagnostics.
pub use nickel::resolve_nickel as parse_nickel;

/// Read and resolve a TOML file.
///
/// # Errors
///
/// Returns a report if the file cannot be read or its contents are invalid.
pub fn parse_toml_file(path: &std::path::Path) -> miette::Result<resolved::ResolvedInput> {
    use miette::IntoDiagnostic;
    let source = std::fs::read_to_string(path).into_diagnostic()?;
    parse_toml(&path.to_string_lossy(), &source)
}

/// Read and resolve a Nickel file, using its path as the import origin.
///
/// # Errors
///
/// Returns a report if the file or an import cannot be read or the input is invalid.
pub fn parse_nickel_file(path: &std::path::Path) -> miette::Result<resolved::ResolvedInput> {
    use miette::IntoDiagnostic;
    let source = std::fs::read_to_string(path).into_diagnostic()?;
    parse_nickel(&path.to_string_lossy(), &source)
}
