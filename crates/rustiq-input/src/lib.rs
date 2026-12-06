//! Resolve and serialize RustiQ runfiles independently of scientific execution.
mod diagnostics;
pub mod nickel;
pub mod output;
pub mod parser;
pub mod resolved;
pub mod source_map;
use bytesize::ByteSize;
use serde::{Deserialize, Serialize};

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
    /// Parse the input memory setting.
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
        if size.as_u64() == 0 || size.as_u64() > isize::MAX as u64 {
            return Err("MP2 memory limit must be positive and fit the addressable range".into());
        }
        Ok(Self::Fixed(size))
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
    let (result, locations) = nickel::resolve_toml_with_locations(name, source);
    result.map_err(|errors| parser::configuration_report(name, source, locations.as_ref(), errors))
}

/// Resolve a named Nickel source. Relative imports follow Nickel's filesystem
/// resolution from the source path and then from each importing file.
/// Use trusted Nickel sources when filesystem imports are allowed.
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
