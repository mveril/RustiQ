use serde::{de, Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::{ffi::OsString, num::NonZeroU8, path::PathBuf};

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MoleculeConfig {
    pub geometry: GeometryInput,
    pub charge: i32,
    pub multiplicity: NonZeroU8,
    pub units: Units,
}

/// A geometry supplied as a file path or directly as atom data.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum GeometryInput {
    Path(PathBuf),
    Inline(InlineGeometry),
}

impl From<PathBuf> for GeometryInput {
    fn from(path: PathBuf) -> Self {
        Self::Path(path)
    }
}

impl From<String> for GeometryInput {
    fn from(path: String) -> Self {
        Self::Path(path.into())
    }
}

impl From<OsString> for GeometryInput {
    fn from(path: OsString) -> Self {
        Self::Path(path.into())
    }
}

impl From<&str> for GeometryInput {
    fn from(path: &str) -> Self {
        Self::Path(path.into())
    }
}

impl PartialEq<PathBuf> for GeometryInput {
    fn eq(&self, other: &PathBuf) -> bool {
        matches!(self, Self::Path(path) if path == other)
    }
}

impl<'de> Deserialize<'de> for GeometryInput {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        if let Some(path) = value.as_str() {
            validate_geometry_path(path).map_err(de::Error::custom)?;
            return Ok(Self::Path(PathBuf::from(path)));
        }
        serde_json::from_value::<InlineGeometry>(value)
            .map(Self::Inline)
            .map_err(de::Error::custom)
    }
}

impl GeometryInput {
    /// Clear the stored path, preserving the legacy `PathBuf::clear` behavior.
    /// Inline geometries are left unchanged.
    pub fn clear(&mut self) {
        if let Self::Path(path) = self {
            path.clear();
        }
    }

    #[must_use]
    pub fn path(&self) -> Option<&std::path::Path> {
        match self {
            Self::Path(path) => Some(path),
            Self::Inline(_) => None,
        }
    }
}

/// Inline molecular coordinates in the units selected by the molecule record.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InlineGeometry {
    pub comment: String,
    pub atoms: Vec<GeometryAtom>,
}

impl<'de> Deserialize<'de> for InlineGeometry {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Input {
            #[serde(default)]
            comment: String,
            atoms: Vec<GeometryAtom>,
        }

        let input = Input::deserialize(deserializer)?;
        if input.atoms.is_empty() {
            return Err(de::Error::custom(
                "inline geometry requires at least one atom",
            ));
        }
        for atom in &input.atoms {
            let (element, coordinates) = atom.components().map_err(de::Error::custom)?;
            if !(element.is_string()
                || element
                    .as_u64()
                    .is_some_and(|atomic_number| atomic_number > 0))
            {
                return Err(de::Error::custom(
                    "atom element must be a symbol or a positive integer atomic number",
                ));
            }
            for coordinate in coordinates {
                let number = coordinate.as_f64().ok_or_else(|| {
                    de::Error::custom("atom coordinates must be finite representable numbers")
                })?;
                if !number.is_finite() {
                    return Err(de::Error::custom("atom coordinates must be finite"));
                }
                if let Some(integer) = coordinate.as_i64() {
                    if integer.unsigned_abs() > (1_u64 << 53) {
                        return Err(de::Error::custom(
                            "integer coordinate is not exactly representable",
                        ));
                    }
                } else if let Some(integer) = coordinate.as_u64() {
                    if integer > (1_u64 << 53) {
                        return Err(de::Error::custom(
                            "integer coordinate is not exactly representable",
                        ));
                    }
                }
            }
        }
        Ok(Self {
            comment: input.comment,
            atoms: input.atoms,
        })
    }
}

/// One inline atom, in compact XYZ-like or named-record form.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum GeometryAtom {
    Row(Vec<Value>),
    Record {
        element: Value,
        position: Vec<Value>,
    },
}

impl GeometryAtom {
    /// Return the element token and coordinate values after checking row shape.
    ///
    /// # Errors
    /// Returns an error if the atom does not contain exactly three coordinates.
    pub fn components(&self) -> Result<(&Value, &[Value]), &'static str> {
        match self {
            Self::Row(values) if values.len() == 4 => Ok((&values[0], &values[1..])),
            Self::Row(_) => Err("inline atom rows must contain an element and three coordinates"),
            Self::Record { element, position } if position.len() == 3 => Ok((element, position)),
            Self::Record { .. } => {
                Err("inline atom positions must contain exactly three coordinates")
            }
        }
    }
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
