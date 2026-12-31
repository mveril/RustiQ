use super::{BondAngle, BondLength, DihedralAngle};
use std::{
    fmt,
    num::{ParseFloatError, ParseIntError},
    str::FromStr,
};

use miette::{Diagnostic, NamedSource, SourceSpan};
use thiserror::Error;

use super::{GeometryError, ZMatrix, ZMatrixAtom};
use crate::Element;

/// A source-located Z-matrix input error.
#[derive(Debug, Error, Diagnostic)]
#[error("invalid Z-matrix on line {line}: {kind}")]
#[diagnostic(
    code(rustiq::geometry::z_matrix),
    help("Use element symbols, one-based references, lengths, and angles in degrees.")
)]
pub struct ZMatrixParseError {
    pub line: usize,
    #[source]
    pub kind: ZMatrixParseErrorKind,
    #[source_code]
    source_code: NamedSource<String>,
    #[label("{kind}")]
    span: SourceSpan,
}

/// The specific problem in a Z-matrix entry.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ZMatrixParseErrorKind {
    #[error("expected at least one atom")]
    Empty,
    #[error("expected {expected} fields, found {found}")]
    FieldCount { expected: usize, found: usize },
    #[error("unknown element symbol")]
    Element,
    #[error("invalid reference: {0}")]
    Reference(#[source] ParseIntError),
    #[error("references must identify distinct earlier atoms")]
    ReferenceRange,
    #[error("invalid numeric value: {0}")]
    Number(#[source] ParseFloatError),
    #[error("length must be finite and positive")]
    Length,
    #[error("angle must be finite and between 0 and 180 degrees")]
    Angle,
    #[error("dihedral must be finite")]
    Dihedral,
}

impl ZMatrix {
    /// Parses numeric Z-matrix text with a source name for diagnostics.
    /// References are one-based; angles are in degrees. Blank lines and `#`
    /// comments are ignored. Lengths retain the caller's coordinate units.
    ///
    /// # Errors
    /// Returns a source-located error for malformed or invalid entries.
    #[allow(
        clippy::too_many_lines,
        reason = "Keeping the source spans and entry validation together avoids allocating intermediate tokens"
    )]
    pub fn from_source(
        source_name: impl AsRef<str>,
        source: &str,
    ) -> Result<Self, ZMatrixParseError> {
        let source_name = source_name.as_ref();
        let count = source
            .lines()
            .filter(|line| !line.split('#').next().unwrap_or("").trim().is_empty())
            .count();
        let mut atoms = Vec::with_capacity(count);
        let mut offset = 0;
        for (line_index, raw) in source.split_inclusive('\n').enumerate() {
            let line = raw.split('#').next().unwrap_or("");
            let mut fields = line.split_whitespace();
            let Some(symbol) = fields.next() else {
                offset += raw.len();
                continue;
            };
            let atom_index = atoms.len();
            let expected = match atom_index {
                0 => 1,
                1 => 3,
                2 => 5,
                _ => 7,
            };
            let found = 1 + fields.clone().count();
            let make_error = |kind, span: SourceSpan| ZMatrixParseError {
                line: line_index + 1,
                kind,
                source_code: NamedSource::new(source_name, source.to_owned()),
                span,
            };
            if found != expected {
                return Err(make_error(
                    ZMatrixParseErrorKind::FieldCount { expected, found },
                    (offset, line.trim_end().len()).into(),
                ));
            }
            let span = |field: &str| -> SourceSpan {
                (
                    offset + (field.as_ptr() as usize - raw.as_ptr() as usize),
                    field.len(),
                )
                    .into()
            };
            let element = Element::iter()
                .find(|e| e.symbol() == symbol)
                .ok_or_else(|| make_error(ZMatrixParseErrorKind::Element, span(symbol)))?;
            // Field counts have been checked, but fallible access keeps malformed input panic-free.
            let mut next = || {
                fields.next().ok_or_else(|| {
                    make_error(
                        ZMatrixParseErrorKind::FieldCount { expected, found },
                        (offset, line.len()).into(),
                    )
                })
            };
            // Parse alternating fields without collecting or copying tokens.
            if atom_index == 0 {
                atoms.push(ZMatrixAtom::First { element });
                offset += raw.len();
                continue;
            }
            let field = next()?;
            let bond = parse_reference(field, atom_index, &[], &make_error, span(field))?;
            let field = next()?;
            let length = BondLength::new(parse_number(field, &make_error, span(field))?)
                .map_err(|_| make_error(ZMatrixParseErrorKind::Length, span(field)))?;
            if atom_index == 1 {
                atoms.push(ZMatrixAtom::Second {
                    element,
                    bond,
                    length,
                });
                offset += raw.len();
                continue;
            }
            let field = next()?;
            let angle_ref = parse_reference(field, atom_index, &[bond], &make_error, span(field))?;
            let field = next()?;
            let angle = BondAngle::from_degrees(parse_number(field, &make_error, span(field))?)
                .map_err(|_| make_error(ZMatrixParseErrorKind::Angle, span(field)))?;
            if atom_index == 2 {
                atoms.push(ZMatrixAtom::Third {
                    element,
                    bond,
                    length,
                    angle_ref,
                    angle,
                });
                offset += raw.len();
                continue;
            }
            let field = next()?;
            let dihedral_ref = parse_reference(
                field,
                atom_index,
                &[bond, angle_ref],
                &make_error,
                span(field),
            )?;
            let field = next()?;
            let dihedral =
                DihedralAngle::from_degrees(parse_number(field, &make_error, span(field))?)
                    .map_err(|_| make_error(ZMatrixParseErrorKind::Dihedral, span(field)))?;
            atoms.push(ZMatrixAtom::General {
                element,
                bond,
                length,
                angle_ref,
                angle,
                dihedral_ref,
                dihedral,
            });
            offset += raw.len();
        }
        Self::new(String::new(), atoms).map_err(|error| ZMatrixParseError {
            line: 1,
            kind: match error {
                GeometryError::Empty => ZMatrixParseErrorKind::Empty,
                _ => ZMatrixParseErrorKind::ReferenceRange,
            },
            source_code: NamedSource::new(source_name, source.to_owned()),
            span: (0, 0).into(),
        })
    }
}

fn parse_number(
    field: &str,
    error: &impl Fn(ZMatrixParseErrorKind, SourceSpan) -> ZMatrixParseError,
    span: SourceSpan,
) -> Result<f64, ZMatrixParseError> {
    field
        .parse()
        .map_err(|e| error(ZMatrixParseErrorKind::Number(e), span))
}
fn parse_reference(
    field: &str,
    atom_index: usize,
    prior: &[usize],
    error: &impl Fn(ZMatrixParseErrorKind, SourceSpan) -> ZMatrixParseError,
    span: SourceSpan,
) -> Result<usize, ZMatrixParseError> {
    let value = field
        .parse::<usize>()
        .map_err(|e| error(ZMatrixParseErrorKind::Reference(e), span))?;
    value
        .checked_sub(1)
        .filter(|v| *v < atom_index && !prior.contains(v))
        .ok_or_else(|| error(ZMatrixParseErrorKind::ReferenceRange, span))
}

impl FromStr for ZMatrix {
    type Err = ZMatrixParseError;
    fn from_str(source: &str) -> Result<Self, Self::Err> {
        Self::from_source("<geometry>", source)
    }
}

impl fmt::Display for ZMatrix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for atom in self.atoms() {
            match *atom {
                ZMatrixAtom::First { element } => writeln!(f, "{}", element.symbol())?,
                ZMatrixAtom::Second {
                    element,
                    bond,
                    length,
                } => writeln!(
                    f,
                    "{} {} {:.17e}",
                    element.symbol(),
                    bond as u128 + 1,
                    length.value()
                )?,
                ZMatrixAtom::Third {
                    element,
                    bond,
                    length,
                    angle_ref,
                    angle,
                } => writeln!(
                    f,
                    "{} {} {:.17e} {} {:.17e}",
                    element.symbol(),
                    bond as u128 + 1,
                    length.value(),
                    angle_ref as u128 + 1,
                    angle.degrees()
                )?,
                ZMatrixAtom::General {
                    element,
                    bond,
                    length,
                    angle_ref,
                    angle,
                    dihedral_ref,
                    dihedral,
                } => writeln!(
                    f,
                    "{} {} {:.17e} {} {:.17e} {} {:.17e}",
                    element.symbol(),
                    bond as u128 + 1,
                    length.value(),
                    angle_ref as u128 + 1,
                    angle.degrees(),
                    dihedral_ref as u128 + 1,
                    dihedral.degrees()
                )?,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn parse_and_display_round_trip() {
        let source = "# comment\nO\nH 1 1.2\nH 1 1.8 2 104.5\nC 2 1.2 1 90 3 -90\n";
        let matrix: ZMatrix = source.parse().unwrap();
        let text = matrix.to_string();
        let parsed: ZMatrix = text.parse().unwrap();
        let original = matrix.to_cartesian().unwrap();
        let reconstructed = parsed.to_cartesian().unwrap();
        for (a, b) in original.atoms.iter().zip(&reconstructed.atoms) {
            assert_eq!(a.element, b.element);
            assert!((a.position - b.position).norm() < 1e-12);
        }
        let tiny: ZMatrix = "H\nH 1 1e-20\n".parse().unwrap();
        let tiny_text = tiny.to_string();
        let reparsed: ZMatrix = tiny_text.parse().unwrap();
        assert!(
            matches!(reparsed.atoms()[1], ZMatrixAtom::Second { length, .. } if length.value().to_bits() == (1e-20_f64).to_bits())
        );
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn empty_inputs_keep_the_parse_diagnostic() {
        for source in ["", "  \n# comment\n"] {
            let error = ZMatrix::from_source("empty.zmat", source).unwrap_err();
            assert!(matches!(error.kind, ZMatrixParseErrorKind::Empty));
            assert_eq!(error.line, 1);
            assert_eq!((error.span.offset(), error.span.len()), (0, 0));
        }
        let matrix: ZMatrix = "He\n".parse().unwrap();
        assert_eq!(matrix.atoms().len(), 1);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn source_diagnostics_are_typed_and_located() {
        let source = "# comment\nH\nH 1 1\nH 1 1 2 nope\n";
        let error = ZMatrix::from_source("bad.zmat", source).unwrap_err();
        assert!(matches!(error.kind, ZMatrixParseErrorKind::Number(_)));
        assert_eq!(error.line, 4);
        assert_eq!(
            (error.span.offset(), error.span.len()),
            (source.find("nope").unwrap(), 4)
        );
        assert_eq!(error.source_code.name(), "bad.zmat");
        let error = "H\nH 0 1\n".parse::<ZMatrix>().unwrap_err();
        assert!(matches!(error.kind, ZMatrixParseErrorKind::ReferenceRange));
        let error = "H\nH 1 NaN\n".parse::<ZMatrix>().unwrap_err();
        assert!(matches!(error.kind, ZMatrixParseErrorKind::Length));
        let error = "H\nH 1 1\nH 1 1 1 90\n".parse::<ZMatrix>().unwrap_err();
        assert!(matches!(error.kind, ZMatrixParseErrorKind::ReferenceRange));
    }
}

/// I/O or parsing failure while loading a Z-matrix.
#[derive(Debug, Error, Diagnostic)]
pub enum ZMatrixReadError {
    #[error("unable to read Z-matrix: {0}")]
    #[diagnostic(code(rustiq::geometry::z_matrix_io))]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    #[diagnostic(transparent)]
    Parse(#[from] ZMatrixParseError),
}

impl ZMatrix {
    /// Reads a numeric Z-matrix from a buffered reader.
    ///
    /// # Errors
    /// Returns an I/O or source-located parse error.
    pub fn from_reader(mut reader: impl std::io::BufRead) -> Result<Self, ZMatrixReadError> {
        let mut source = String::new();
        reader.read_to_string(&mut source)?;
        Ok(Self::from_source("<geometry>", &source)?)
    }

    /// Reads a numeric Z-matrix from a file.
    ///
    /// # Errors
    /// Returns an I/O or source-located parse error.
    pub fn from_file(file: std::fs::File) -> Result<Self, ZMatrixReadError> {
        Self::from_reader(std::io::BufReader::new(file))
    }

    /// Reads a numeric Z-matrix from a named path.
    ///
    /// # Errors
    /// Returns an I/O or source-located parse error.
    pub fn from_path(path: &std::path::Path) -> Result<Self, ZMatrixReadError> {
        let source = std::fs::read_to_string(path)?;
        Ok(Self::from_source(path.display().to_string(), &source)?)
    }

    /// Writes Z-matrix text without consuming the matrix.
    ///
    /// # Errors
    /// Returns an error if writing fails.
    pub fn to_writer(&self, mut writer: impl std::io::Write) -> std::io::Result<()> {
        write!(writer, "{self}")
    }
}

#[cfg(test)]
mod io_tests {
    use super::*;
    use std::io::Cursor;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn paths_keep_source_names_and_typed_io_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.zmat");
        std::fs::write(&path, "H\nH 0 1\n").unwrap();
        match ZMatrix::from_path(&path) {
            Err(ZMatrixReadError::Parse(error)) => {
                assert!(error.source_code.name().ends_with("bad.zmat"));
            }
            other => panic!("expected parse error, got {other:?}"),
        }
        assert!(matches!(
            ZMatrix::from_path(&dir.path().join("missing")),
            Err(ZMatrixReadError::Io(_))
        ));
        let file = std::fs::File::open(&path).unwrap();
        assert!(matches!(
            ZMatrix::from_file(file),
            Err(ZMatrixReadError::Parse(_))
        ));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn buffered_read_and_write() {
        let matrix = ZMatrix::from_reader(Cursor::new("O\nH 1 1.8\n")).unwrap();
        let mut output = Vec::new();
        matrix.to_writer(&mut output).unwrap();
        assert_eq!(
            ZMatrix::from_reader(Cursor::new(output))
                .unwrap()
                .atoms()
                .len(),
            2
        );
        assert!(matches!(
            ZMatrix::from_reader(Cursor::new("H\nH 0 1\n")),
            Err(ZMatrixReadError::Parse(_))
        ));
    }
}
