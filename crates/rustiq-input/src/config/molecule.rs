use serde::{Deserialize, Serialize};
use std::{num::NonZeroU8, path::PathBuf};

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedMoleculeConfig {
    #[serde(deserialize_with = "deserialize_geometry_path")]
    pub geometry: PathBuf,
    pub charge: i32,
    pub multiplicity: NonZeroU8,
    pub units: Units,
}

fn deserialize_geometry_path<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<PathBuf, D::Error> {
    let path = String::deserialize(deserializer)?;
    validate_geometry_path(&path).map_err(serde::de::Error::custom)?;
    Ok(PathBuf::from(path))
}

/// Check that a geometry path is nonempty.
///
/// # Errors
///
/// Returns an error if the input cannot be represented or violates the contract.
pub fn validate_geometry_path(path: &str) -> Result<(), &'static str> {
    if path.is_empty() {
        return Err("molecule.geometry must be a non-empty file path");
    }
    if path.contains('\0') {
        return Err("molecule.geometry must not contain a NUL character");
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
pub enum Units {
    Angstrom,
    Bohr,
}
