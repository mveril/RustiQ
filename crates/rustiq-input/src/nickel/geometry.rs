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
            if let Some(molecule) = field(calculation, "molecule") {
                if let Some(atoms) =
                    field(molecule, "geometry").and_then(|geometry| field(geometry, "atoms"))
                {
                    validate_atoms(context, atoms, calculation_index, &mut errors);
                    validate_state(
                        context,
                        atoms,
                        field(molecule, "charge"),
                        field(molecule, "multiplicity"),
                        calculation_index,
                        &mut errors,
                    );
                }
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

fn parse_element(value: &NickelValue) -> Option<Element> {
    let by_number = |number: usize| {
        number
            .checked_sub(1)
            .and_then(|index| Element::list().get(index))
            .copied()
    };
    if let Some(text) = value.as_string() {
        let text = text.as_str();
        text.parse::<usize>().map_or_else(
            |_| Element::iter().find(|element| element.symbol() == text),
            by_number,
        )
    } else {
        value
            .as_number()
            .and_then(|number| usize::try_from(number).ok())
            .and_then(by_number)
    }
}

fn total_nuclear_charge(atoms: &NickelValue) -> Option<i32> {
    let array = atoms.as_array()?;
    if array.is_empty() {
        return None;
    }
    let mut total = 0_i32;
    for atom in array.iter() {
        let element = if let Some(row) = atom.as_array() {
            parse_element(row.get(0)?)?
        } else {
            parse_element(field(atom, "element")?)?
        };
        total = total.checked_add(i32::try_from(element.atomic_number()).ok()?)?;
    }
    Some(total)
}

// The input crate has no dependency on the scientific core. Mirror the
// invariants of Molecule::try_new here for early source-aware reporting;
// the core remains the final validation boundary, including XYZ files.
pub(super) fn validate_state(
    context: &Context,
    atoms: &NickelValue,
    charge: Option<&NickelValue>,
    multiplicity: Option<&NickelValue>,
    calculation_index: usize,
    errors: &mut Vec<ConfigurationError>,
) {
    let Some(nuclear_charge) = total_nuclear_charge(atoms) else {
        return; // A missing or unknown element makes the electron count indeterminate.
    };
    let Some(charge_value) = charge else {
        return; // A contract error already describes the invalid charge.
    };
    let Some(charge) = charge_value
        .as_number()
        .and_then(|number| i32::try_from(number).ok())
    else {
        return;
    };
    let mut validator = Validator {
        context,
        errors,
        path: format!("calculations[{calculation_index}].molecule"),
    };
    let charge_label = validator.preferred_source(&[charge_value, atoms]);
    let Some(electrons) = nuclear_charge.checked_sub(charge) else {
        validator.error(
            charge_label,
            ".charge",
            &format!("electron count is outside the supported integer range (nuclear charge {nuclear_charge}, molecular charge {charge})"),
        );
        return;
    };
    if electrons <= 0 {
        validator.error(
            charge_label,
            ".charge",
            &format!("molecular charge {charge} and nuclear charge {nuclear_charge} give {electrons} electrons; RustiQ requires at least one electron"),
        );
        return;
    }
    let Some(multiplicity_value) = multiplicity else {
        return;
    };
    let Some(multiplicity) = multiplicity_value
        .as_number()
        .and_then(|number| u8::try_from(number).ok())
        .filter(|value| *value > 0)
    else {
        return;
    };
    let unpaired = i32::from(multiplicity) - 1;
    if unpaired > electrons || (electrons - unpaired) % 2 != 0 {
        let label = validator.preferred_source(&[multiplicity_value, charge_value, atoms]);
        validator.error(
            label,
            ".multiplicity",
            &format!("spin multiplicity {multiplicity} is incompatible with {electrons} electrons (nuclear charge {nuclear_charge}, molecular charge {charge}); multiplicity must have opposite parity to the electron count and not exceed electrons + 1"),
        );
    }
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
        if parse_element(value).is_none() {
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

    fn preferred_source<'a>(&self, values: &[&'a NickelValue]) -> &'a NickelValue {
        values
            .iter()
            .copied()
            .find(|value| {
                self.context
                    .vm
                    .pos_table
                    .get(value.pos_idx())
                    .into_opt()
                    .is_some_and(|position| {
                        if self.context.input_id == Some(position.src_id) {
                            return true;
                        }
                        let files = self.context.vm.import_resolver.sources.files();
                        let name = files.name(position.src_id).to_string_lossy();
                        !name.starts_with("nickelfs:") && name != "<rustiq-schema>"
                    })
            })
            .unwrap_or(values[0])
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
    fn inline_charge_and_multiplicity_follow_electron_configuration_rules() {
        for (settings, field, reason, token) in [
            (
                "charge = 2, multiplicity = 1,",
                ".charge",
                "give 0 electrons",
                "2",
            ),
            (
                "charge = 3, multiplicity = 1,",
                ".charge",
                "give -1 electrons",
                "3",
            ),
            (
                "charge = -2147483648, multiplicity = 1,",
                ".charge",
                "outside the supported integer range",
                "-2147483648",
            ),
            (
                "charge = 1, multiplicity = 1,",
                ".multiplicity",
                "incompatible with 1 electrons",
                "1",
            ),
            (
                "charge = 0, multiplicity = 5,",
                ".multiplicity",
                "incompatible with 2 electrons",
                "5",
            ),
        ] {
            let source = format!(
                r#"{{ basis.name = "sto-3g", molecule = {{ {settings} geometry.atoms = [["He", 0, 0, 0]] }} }}"#
            );
            let error = parse_nickel("charge.ncl", &source).unwrap_err();
            assert!(error.to_string().contains(field), "{error:?}");
            assert!(error.to_string().contains(reason), "{error:?}");
            let label = error.labels().unwrap().next().unwrap();
            assert_eq!(&source[label.offset()..label.offset() + label.len()], token);
        }
        for (charge, multiplicity) in [(0, 1), (0, 3), (1, 2), (-1, 2)] {
            let source = format!(
                r#"{{ basis.name = "sto-3g", molecule = {{ charge = {charge}, multiplicity = {multiplicity}, geometry.atoms = [["He", 0, 0, 0]] }} }}"#
            );
            assert!(parse_nickel("valid.ncl", &source).is_ok(), "{source}");
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn implicit_multiplicity_errors_label_an_explicit_charge() {
        let source = r#"{ basis.name = "sto-3g", molecule = { charge = 1, geometry.atoms = [["He", 0, 0, 0]] } }"#;
        let error = parse_nickel("charge.ncl", source).unwrap_err();
        assert!(error.to_string().contains(".multiplicity"));
        let label = error.labels().unwrap().next().unwrap();
        assert_eq!(&source[label.offset()..label.offset() + label.len()], "1");
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn charge_errors_are_grouped_with_unrelated_runfile_and_coordinate_errors() {
        let source = r#"
[basis]
name = true
[molecule]
charge = 2
[molecule.geometry]
atoms = [["He", "bad", 0, 0]]
"#;
        let error = parse_toml("mixed.toml", source).unwrap_err();
        let diagnostics: Vec<_> = error.related().expect("grouped errors").collect();
        assert_eq!(diagnostics.len(), 3, "{error:?}");
        for (path, token) in [(".charge", "2"), ("atoms[0].x", "\"bad\"")] {
            let diagnostic = diagnostics
                .iter()
                .find(|diagnostic| diagnostic.to_string().contains(path))
                .unwrap();
            let label = diagnostic.labels().unwrap().next().unwrap();
            assert_eq!(&source[label.offset()..label.offset() + label.len()], token);
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn unknown_elements_do_not_produce_spurious_charge_errors() {
        let source = r#"{ basis.name = "sto-3g", molecule = { charge = 10, geometry.atoms = [["Xx", 0, 0, 0]] } }"#;
        let error = parse_nickel("unknown.ncl", source).unwrap_err();
        assert!(error.to_string().contains("atoms[0].element"));
        assert!(!error.to_string().contains(".charge"));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn generated_geometry_errors_identify_calculation_and_atom() {
        let source = r#"
std.array.map (fun z => { basis.name = "sto-3g", molecule.multiplicity = 2, molecule.geometry = {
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
            let source = format!(
                r#"{{ basis.name = "sto-3g", molecule.multiplicity = 2, molecule.geometry.atoms = {atoms} }}"#
            );
            let error = parse_nickel("invalid.ncl", &source).unwrap_err();
            assert!(error.to_string().contains(expected), "{error:?}");
        }
    }
}
