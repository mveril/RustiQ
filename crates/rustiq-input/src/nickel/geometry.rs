//! Validate evaluated inline coordinates while Nickel still retains source positions.
//! As with XYZ parsing, report independent atom problems together instead of
//! stopping at the first incorrect field or labeling a reserialized document.
use super::{ConfigurationError, ConfigurationErrorKind, Context, NickelDiagnosticDetail};
use mendeleev::Element;
use miette::{LabeledSpan, NamedSource};
use nickel_lang_core::{
    eval::value::{Container, NickelValue},
    term::Number,
};

pub(super) fn validate(
    context: &Context,
    input: &NickelValue,
) -> Result<(), Vec<ConfigurationError>> {
    let mut errors = Vec::new();
    if let Some(calculations) = field(input, "calculations").and_then(NickelValue::as_array) {
        for (calculation_index, calculation) in calculations.iter().enumerate() {
            if let Some(atoms) = field(calculation, "molecule")
                .and_then(|molecule| field(molecule, "geometry"))
                .and_then(|geometry| field(geometry, "atoms"))
            {
                validate_atoms(context, atoms, calculation_index, &mut errors);
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

pub(super) fn validate_atoms(
    context: &Context,
    atoms: &NickelValue,
    calculation_index: usize,
    errors: &mut Vec<ConfigurationError>,
) {
    Validator {
        context,
        errors,
        path: format!("calculations[{calculation_index}].molecule.geometry"),
    }
    .atoms(atoms);
}

fn field<'a>(value: &'a NickelValue, name: &str) -> Option<&'a NickelValue> {
    value
        .as_record()
        .and_then(Container::into_opt)?
        .fields
        .iter()
        .find(|(key, _)| key.label() == name)?
        .1
        .value
        .as_ref()
}

struct Validator<'a> {
    context: &'a Context,
    errors: &'a mut Vec<ConfigurationError>,
    path: String,
}

impl Validator<'_> {
    fn atoms(&mut self, atoms: &NickelValue) {
        let Some(array) = atoms.as_array() else {
            return;
        };
        if array.is_empty() {
            self.error(
                atoms,
                ".atoms",
                "inline geometry requires at least one atom",
            );
        }
        let geometry_path = std::mem::take(&mut self.path);
        for (index, atom) in array.iter().enumerate() {
            self.path = format!("{geometry_path}.atoms[{index}]");
            self.atom(atom);
        }
        self.path = geometry_path;
    }

    fn atom(&mut self, atom: &NickelValue) {
        if let Some(row) = atom.as_array() {
            if let Some(extra) = row.get(4) {
                self.error(
                    extra,
                    "",
                    "unexpected extra atom field; expected exactly: Element x y z",
                );
            } else if row.len() < 4 {
                self.error(
                    atom,
                    "",
                    "missing atom fields; expected exactly: Element x y z",
                );
            }
            if let Some(element) = row.get(0) {
                self.element(element);
            }
            for (index, coordinate) in row.iter().skip(1).take(3).enumerate() {
                self.coordinate(coordinate, index);
            }
        } else if let Some(record) = atom.as_record() {
            if let Some(element) = field(atom, "element") {
                self.element(element);
            } else {
                self.error(atom, ".element", "missing element");
            }
            if let Some(position) = field(atom, "position") {
                if let Some(coordinates) = position.as_array() {
                    if let Some(extra) = coordinates.get(3) {
                        self.error(extra, ".position", "unexpected extra coordinate; expected exactly three coordinates: x y z");
                    } else if coordinates.len() < 3 {
                        self.error(
                            position,
                            ".position",
                            "missing coordinates; expected exactly three coordinates: x y z",
                        );
                    }
                    for (index, coordinate) in coordinates.iter().take(3).enumerate() {
                        self.coordinate(coordinate, index);
                    }
                } else {
                    self.error(
                        position,
                        ".position",
                        "expected an array of three coordinates",
                    );
                }
            } else {
                self.error(atom, ".position", "missing atom position");
            }
            if let Some(record) = record.into_opt() {
                for (key, field) in &record.fields {
                    if !matches!(key.label(), "element" | "position") {
                        self.error(
                            field.value.as_ref().unwrap_or(atom),
                            &format!(".{}", key.label()),
                            "unexpected atom field; expected element and position",
                        );
                    }
                }
            }
        } else {
            self.error(
                atom,
                "",
                "expected an atom row or an element/position record",
            );
        }
    }

    fn element(&mut self, value: &NickelValue) {
        let valid_number = |number: usize| {
            number
                .checked_sub(1)
                .is_some_and(|index| Element::list().get(index).is_some())
        };
        let valid = if let Some(text) = value.as_string() {
            let text = text.as_str();
            text.parse::<usize>().map_or_else(
                |_| Element::iter().any(|element| element.symbol() == text),
                valid_number,
            )
        } else if let Some(number) = value.as_number() {
            usize::try_from(number).is_ok_and(valid_number)
        } else {
            false
        };
        if !valid {
            self.error(
                value,
                ".element",
                "invalid element; expected a known chemical symbol or atomic number",
            );
        }
    }

    fn coordinate(&mut self, value: &NickelValue, index: usize) {
        let name = ["x", "y", "z"][index];
        let problem = match value.as_number() {
            None if value.as_enum_tag().is_some_and(|tag| {
                matches!(tag.label(), "PlusInfinity" | "MinusInfinity" | "NotANumber")
            }) =>
            {
                "coordinate must be finite"
            }
            None => "expected a numeric coordinate",
            Some(number) if !number.to_f64().is_finite() => "coordinate must be finite",
            Some(number)
                if number.is_integer()
                    && (*number > Number::from(1_i64 << 53)
                        || *number < Number::from(-(1_i64 << 53))) =>
            {
                "integer coordinate is not exactly representable"
            }
            Some(_) => return,
        };
        self.error(value, &format!(".{name}"), problem);
    }

    fn error(&mut self, value: &NickelValue, suffix: &str, problem: &str) {
        let path = format!("{}{suffix}", self.path);
        let message = format!("{path}: {problem}");
        let mut details = Vec::new();
        let mut span = None;
        if let Some(position) = self.context.vm.pos_table.get(value.pos_idx()).into_opt() {
            let start = position.start.to_usize();
            let len = position.end.to_usize() - start;
            if self.context.input_id == Some(position.src_id) {
                span = Some((start, len).into());
            } else {
                let files = self.context.vm.import_resolver.sources.files();
                let name = files.name(position.src_id).to_string_lossy();
                // Do not label generated schema text instead of the user's source.
                if !name.starts_with("nickelfs:") && name != "<rustiq-schema>" {
                    details.push(NickelDiagnosticDetail {
                        message: message.clone(),
                        source_code: Some(NamedSource::new(
                            name,
                            files.source(position.src_id).to_owned(),
                        )),
                        labels: vec![LabeledSpan::new(Some(problem.to_owned()), start, len)],
                        notes: None,
                    });
                }
            }
        }
        self.errors.push(ConfigurationError {
            kind: ConfigurationErrorKind::Geometry,
            path: Some(path),
            message,
            span,
            details,
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::{parse_nickel, parse_toml};

    fn assert_atom_diagnostics(error: &miette::Report, source: &str) {
        let diagnostics: Vec<_> = error.related().expect("grouped atom errors").collect();
        assert_eq!(diagnostics.len(), 3, "{error:?}");
        for (diagnostic, (path, token)) in diagnostics.iter().zip([
            ("atoms[0].element", "\"Xx\""),
            ("atoms[0].x", "\"bad\""),
            ("atoms[1].z", "true"),
        ]) {
            assert!(diagnostic.to_string().contains(path), "{diagnostic}");
            let label = diagnostic.labels().unwrap().next().unwrap();
            assert_eq!(&source[label.offset()..label.offset() + label.len()], token);
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn nickel_reports_precise_multiple_inline_atom_errors() {
        let source = r#"{ basis.name = "sto-3g", molecule.geometry = {
            atoms = [["Xx", "bad", 0, 0], {element = 1, position = [0, 0, true]}]
        } }"#;
        let error = parse_nickel("broken.ncl", source).unwrap_err();
        assert_atom_diagnostics(&error, source);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn toml_reports_precise_multiple_inline_atom_errors() {
        let source = r#"
[basis]
name = "sto-3g"
[molecule.geometry]
atoms = [["Xx", "bad", 0, 0], {element = 1, position = [0, 0, true]}]
"#;
        let error = parse_toml("broken.toml", source).unwrap_err();
        assert_atom_diagnostics(&error, source);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn toml_reports_non_finite_coordinates_together() {
        let source = r#"
[basis]
name = "sto-3g"
[molecule.geometry]
atoms = [["H", nan, 0, inf], ["H", 0, 0, -inf]]
"#;
        let error = parse_toml("broken.toml", source).unwrap_err();
        let diagnostics: Vec<_> = error.related().expect("grouped atom errors").collect();
        assert_eq!(diagnostics.len(), 3, "{error:?}");
        for (diagnostic, token) in diagnostics.iter().zip(["nan", "inf", "-inf"]) {
            assert!(diagnostic.to_string().contains("coordinate must be finite"));
            let label = diagnostic.labels().unwrap().next().unwrap();
            assert_eq!(&source[label.offset()..label.offset() + label.len()], token);
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn inline_atom_errors_are_grouped_with_other_runfile_errors() {
        for (source, parse) in [
            (
                r#"{ basis.name = true, molecule.multiplicity = 0,
               molecule.geometry.atoms = [["Xx", "bad", 0, 0]] }"#,
                parse_nickel as fn(&str, &str) -> miette::Result<crate::Input>,
            ),
            (
                r#"[basis]
name = true
[molecule]
multiplicity = 0
[molecule.geometry]
atoms = [["Xx", "bad", 0, 0]]
"#,
                parse_toml,
            ),
        ] {
            let error = parse("mixed-input", source).unwrap_err();
            let diagnostics: Vec<_> = error.related().expect("grouped runfile errors").collect();
            assert_eq!(diagnostics.len(), 4, "{error:?}");
            let messages: Vec<_> = diagnostics.iter().map(ToString::to_string).collect();
            assert!(
                messages
                    .iter()
                    .any(|message| message.contains("basis") || message.contains("`name`")),
                "{messages:?}"
            );
            assert!(
                messages
                    .iter()
                    .any(|message| message.contains("multiplicity")),
                "{messages:?}"
            );
            for (path, token) in [("atoms[0].element", "\"Xx\""), ("atoms[0].x", "\"bad\"")] {
                let diagnostic = diagnostics
                    .iter()
                    .find(|diagnostic| diagnostic.to_string().contains(path))
                    .unwrap();
                let label = diagnostic.labels().unwrap().next().unwrap();
                assert_eq!(&source[label.offset()..label.offset() + label.len()], token);
            }
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn generated_geometry_errors_identify_calculation_and_atom() {
        let source = r#"
std.array.map (fun z => { basis.name = "sto-3g", molecule.geometry = {
    atoms = [[z, 0, 0, 0]]
} }) [1, 119]"#;
        let error = parse_nickel("scan.ncl", source).unwrap_err();
        assert!(error
            .to_string()
            .contains("calculations[1].molecule.geometry.atoms[0].element"));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn rejects_empty_geometries_and_invalid_rows() {
        for (atoms, expected) in [
            ("[]", "requires at least one atom"),
            (r#"[["H", 0, 0]]"#, "expected exactly: Element x y z"),
            (
                r#"[{element = "H", position = [0, 0]}]"#,
                "expected exactly three coordinates",
            ),
            (
                r#"[["H", 9007199254740993, 0, 0]]"#,
                "integer coordinate is not exactly representable",
            ),
        ] {
            let source =
                format!(r#"{{ basis.name = "sto-3g", molecule.geometry.atoms = {atoms} }}"#);
            let error = parse_nickel("invalid.ncl", &source).unwrap_err();
            assert!(error.to_string().contains(expected), "{error:?}");
        }
    }
}
