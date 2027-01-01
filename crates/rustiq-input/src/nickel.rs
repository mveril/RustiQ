//! Embedded Nickel configuration frontend.
use crate::{
    config::Mp2Config,
    diagnostics::{group_nickel_errors, nickel_error, NickelDiagnosticDetail},
    output::RenderError,
    parser::configuration_report,
    Editable, Input, MemoryLimit, PostScfInput, TomlSourceMap,
};
use serde::Deserialize;
use std::io::sink;

mod geometry;

#[derive(Deserialize)]
struct PostScfConfig {
    method: PostScfMethods,
}

#[derive(Deserialize)]
struct PostScfMethods {
    mp2: Option<Mp2Config>,
}

use nickel_lang_core::{
    cache::{CacheHub, InputFormat, SourcePath},
    error::{Error, IntoDiagnostics, NullReporter},
    eval::{
        cache::CacheImpl,
        value::{Container, NickelValue},
        VirtualMachine, VmContext,
    },
    files::FileId,
    identifier::Ident,
    term::Term,
};

struct Context {
    vm: VmContext<CacheHub, CacheImpl>,
    input_id: Option<FileId>,
}

impl Context {
    fn new() -> Self {
        let mut vm = VmContext::new(CacheHub::new(), sink(), NullReporter {});
        for (name, source) in [
            ("calculation.ncl", include_str!("nickel/calculation.ncl")),
            ("mp2.ncl", include_str!("nickel/mp2.ncl")),
            ("memory-limit.ncl", include_str!("nickel/memory-limit.ncl")),
            ("resolve.ncl", include_str!("nickel/resolve.ncl")),
        ] {
            vm.import_resolver.sources.add_virtual_file(
                format!("nickelfs:{name}"),
                InputFormat::Nickel,
                source.to_owned(),
            );
        }
        Self { vm, input_id: None }
    }

    fn eval(&mut self, source: &str, deep: bool) -> Result<NickelValue, Error> {
        self.eval_source("<rustiq-schema>", source, InputFormat::Nickel, deep)
    }

    fn eval_source(
        &mut self,
        name: &str,
        source: &str,
        format: InputFormat,
        deep: bool,
    ) -> Result<NickelValue, Error> {
        let id = self
            .vm
            .import_resolver
            .sources
            .add_string(SourcePath::Path(name.into(), format), source.to_owned());
        let value = self.vm.prepare_eval(id)?;
        let mut vm = VirtualMachine::new(&mut self.vm);
        if deep {
            Ok(vm.eval_full_for_export(value)?)
        } else {
            Ok(vm.eval(value)?)
        }
    }

    fn configuration_error(&self, path: Option<String>, error: Error) -> ConfigurationError {
        let mut files = self.vm.import_resolver.sources.files().clone();
        let mut details = Vec::new();
        let mut messages = Vec::new();
        let mut span = None;
        for diagnostic in error.into_diagnostics(&mut files) {
            messages.push(diagnostic.message.clone());
            let mut sources = Vec::new();
            for label in &diagnostic.labels {
                if !sources.contains(&label.file_id) {
                    sources.push(label.file_id);
                }
                if Some(label.file_id) == self.input_id && span.is_none() {
                    span = Some((label.range.start, label.range.len()).into());
                }
            }
            if sources.is_empty() {
                details.push(NickelDiagnosticDetail {
                    message: diagnostic.message.clone(),
                    source_code: None,
                    labels: Vec::new(),
                    notes: (!diagnostic.notes.is_empty()).then(|| diagnostic.notes.join("\n")),
                });
            }
            for id in sources {
                let labels = diagnostic
                    .labels
                    .iter()
                    .filter(|label| label.file_id == id)
                    .map(|label| {
                        miette::LabeledSpan::new(
                            Some(label.message.clone()),
                            label.range.start,
                            label.range.len(),
                        )
                    })
                    .collect();
                details.push(NickelDiagnosticDetail {
                    message: diagnostic.message.clone(),
                    source_code: Some(miette::NamedSource::new(
                        files.name(id).to_string_lossy(),
                        files.source(id).to_owned(),
                    )),
                    labels,
                    notes: (!diagnostic.notes.is_empty()).then(|| diagnostic.notes.join("\n")),
                });
            }
        }
        ConfigurationError {
            kind: ConfigurationErrorKind::Contract,
            path,
            message: messages.join("\n"),
            span,
            details,
        }
    }
}

pub struct ConfigurationError {
    pub kind: ConfigurationErrorKind,
    pub path: Option<String>,
    pub message: String,
    pub span: Option<miette::SourceSpan>,
    pub details: Vec<NickelDiagnosticDetail>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ConfigurationErrorKind {
    TomlSyntax,
    Contract,
    Domain,
    Geometry,
}

fn evaluate_input_with_context(
    expression: &str,
    mut context: Context,
) -> Result<Input, Vec<ConfigurationError>> {
    let source = format!(
        "let ResolveInput = import \"nickelfs:resolve.ncl\" in ResolveInput ({expression})"
    );
    let expr = context.eval(&source, true).map_err(|error| {
        // Contracts on record fields are delayed. Force each sibling separately
        // after a failed export so one invalid field does not hide other errors.
        let original = context.configuration_error(None, error);
        let mut errors = Vec::new();
        collect_errors(&mut context, &source, &mut Vec::new(), 0, &mut errors);
        if errors.is_empty() {
            errors.push(original);
        }
        errors
    })?;
    geometry::validate(&context, &expr)?;
    let json = nickel_lang_core::serialize::to_string(
        nickel_lang_core::serialize::ExportFormat::Json,
        &expr,
    )
    .map_err(|error| {
        vec![context.configuration_error(
            None,
            error.with_pos_table(context.vm.pos_table.clone()).into(),
        )]
    })?;
    serde_json::from_str::<Input<Editable>>(&json)
        .map(Input::assume_validated)
        .map_err(|error| {
            let message = error.to_string();
            let path = if message.contains("molecule.geometry") {
                Some("molecule.geometry".to_owned())
            } else if message.contains("AO ERI memory limit") {
                Some("integrals.memory_limit".to_owned())
            } else {
                (message.contains("MP2 memory limit") || message.contains("couldn't parse"))
                    .then(|| "method.mp2.memory_limit".to_owned())
            };
            vec![ConfigurationError {
                kind: ConfigurationErrorKind::Domain,
                path,
                message,
                span: None,
                details: Vec::new(),
            }]
        })
}

/// Resolves the closed Post-HF TOML contract without creating a calculation.
/// Resolve the optional MP2 settings for an existing HF calculation.
///
/// # Errors
///
/// Returns an error if the input cannot be represented or violates the contract.
pub fn parse_post_scf_toml(
    name: &str,
    toml: &str,
) -> miette::Result<(PostScfInput, TomlSourceMap)> {
    let (mut context, locations) = toml_context(name, toml)
        .map_err(|errors| configuration_report(name, toml, None, errors))?;
    let mp2 = "(import \"nickelfs:mp2.ncl\")";
    let source = format!("Input | {{ method | {{ mp2 | {mp2} | optional }} | default = {{}} }}");
    let report = |errors| configuration_report(name, toml, Some(&locations), errors);
    let expr = context
        .eval(&source, true)
        .map_err(|error| report(vec![context.configuration_error(None, error)]))?;
    let json = nickel_lang_core::serialize::to_string(
        nickel_lang_core::serialize::ExportFormat::Json,
        &expr,
    )
    .map_err(|error| {
        report(vec![context.configuration_error(
            None,
            error.with_pos_table(context.vm.pos_table.clone()).into(),
        )])
    })?;
    let config: PostScfConfig = serde_json::from_str(&json).map_err(|error| {
        report(vec![ConfigurationError {
            kind: ConfigurationErrorKind::Domain,
            path: Some("method.mp2.memory_limit".to_owned()),
            message: error.to_string(),
            span: None,
            details: Vec::new(),
        }])
    })?;
    Ok((PostScfInput::new(config.method.mp2), locations))
}

/// Nickel is also the TOML exporter, so no separate configuration parser is linked.
pub(crate) fn export_toml(json: &str) -> Result<String, RenderError> {
    let mut context = Context::new();
    let value = context
        .eval_source("<export.json>", json, InputFormat::Json, true)
        .map_err(|error| {
            RenderError::UnsupportedRepresentation(context.configuration_error(None, error).message)
        })?;
    let export = |value: &NickelValue| {
        nickel_lang_core::serialize::to_string(
            nickel_lang_core::serialize::ExportFormat::Toml,
            value,
        )
        .map_err(|error| {
            RenderError::UnsupportedRepresentation(
                context
                    .configuration_error(
                        None,
                        error.with_pos_table(context.vm.pos_table.clone()).into(),
                    )
                    .message,
            )
        })
    };
    // Preserve the CLI's section order using Nickel values, without reparsing output.
    if let Some(record) = value.as_record().and_then(Container::into_opt) {
        let sections = ["molecule", "basis", "method", "integrals", "cache"];
        if record.fields.keys().any(|key| key.label() == "basis")
            && record
                .fields
                .keys()
                .all(|key| sections.contains(&key.label()))
        {
            let mut output = String::new();
            for section_name in sections {
                let mut section = record.clone();
                section.fields.retain(|key, _| key.label() == section_name);
                if section.fields.is_empty() {
                    continue;
                }
                if !output.is_empty() {
                    output.push('\n');
                }
                output.push_str(&export(&NickelValue::record_posless(section))?);
            }
            return Ok(output);
        }
    }
    export(&value)
}

/// Resolve TOML with a default diagnostic source name.
///
/// # Errors
///
/// Returns an error if the input cannot be represented or violates the contract.
pub fn parse_toml(toml: &str) -> Result<Input, Vec<ConfigurationError>> {
    let (context, _) = toml_context("<input.toml>", toml)?;
    evaluate_input_with_context("Input", context)
}

/// Resolve Nickel with the given diagnostic name and import origin.
///
/// # Errors
///
/// Returns an error if the input cannot be represented or violates the contract.
pub fn parse_nickel(source_name: &str, source: &str) -> miette::Result<Input> {
    let mut context = Context::new();
    let id = context.vm.import_resolver.sources.add_string(
        SourcePath::Path(source_name.into(), InputFormat::Nickel),
        source.to_owned(),
    );
    context.input_id = Some(id);
    if let Err(error) = context.vm.prepare_eval(id) {
        let error = context.configuration_error(None, error);
        return Err(group_nickel_errors(vec![nickel_error(
            source_name,
            source,
            error.message,
            "invalid Nickel input".to_owned(),
            error.span,
        )
        .with_details(error.details)]));
    }
    context.vm = context.vm.with_extend_env(vec![(
        Ident::new("Input"),
        NickelValue::term_posless(Term::ResolvedImport(id)),
    )]);
    evaluate_input_with_context("Input", context).map_err(|errors| {
        group_nickel_errors(
            errors
                .into_iter()
                .map(|error| {
                    let label = if error.kind == ConfigurationErrorKind::Geometry {
                        crate::diagnostics::geometry_error_label(
                            error.path.as_deref(),
                            &error.message,
                        )
                    } else {
                        "invalid Nickel configuration"
                    }
                    .to_owned();
                    nickel_error(source_name, source, error.message, label, error.span)
                        .with_details(error.details)
                })
                .collect(),
        )
    })
}

fn toml_context(
    source_name: &str,
    toml: &str,
) -> Result<(Context, TomlSourceMap), Vec<ConfigurationError>> {
    let mut context = Context::new();
    let id = context.vm.import_resolver.sources.add_string(
        SourcePath::Path(source_name.into(), InputFormat::Toml),
        toml.to_owned(),
    );
    context.input_id = Some(id);
    if let Err(error) =
        context
            .vm
            .import_resolver
            .parse_to_term(&mut context.vm.pos_table, id, InputFormat::Toml)
    {
        let mut error = context.configuration_error(None, error.into());
        error.kind = ConfigurationErrorKind::TomlSyntax;
        return Err(vec![error]);
    }
    let value = context
        .vm
        .import_resolver
        .terms
        .get_owned(id)
        .expect("parsed input is cached");
    if let Some((path, span)) = non_finite_value(&value, &context.vm.pos_table, &mut Vec::new()) {
        return Err(vec![ConfigurationError {
            kind: ConfigurationErrorKind::Domain,
            path: Some(path.join(".")),
            message: "non-finite TOML numbers are unsupported".to_owned(),
            span,
            details: Vec::new(),
        }]);
    }
    let locations = TomlSourceMap::from_value(&value, &context.vm.pos_table);
    context.vm = context.vm.with_extend_env(vec![(
        Ident::new("Input"),
        NickelValue::term_posless(Term::ResolvedImport(id)),
    )]);
    Ok((context, locations))
}

pub fn parse_toml_with_locations(
    source_name: &str,
    toml: &str,
) -> (
    Result<Input, Vec<ConfigurationError>>,
    Option<TomlSourceMap>,
) {
    match toml_context(source_name, toml) {
        Ok((context, locations)) => (
            evaluate_input_with_context("Input", context),
            Some(locations),
        ),
        Err(errors) => (Err(errors), None),
    }
}

// Nickel's TOML importer represents non-finite floats with these enum tags.
// A TOML source cannot otherwise contain Nickel enum tags.
fn non_finite_value(
    value: &NickelValue,
    positions: &nickel_lang_core::position::PosTable,
    path: &mut Vec<String>,
) -> Option<(Vec<String>, Option<miette::SourceSpan>)> {
    if path
        .iter()
        .map(String::as_str)
        .eq(["molecule", "geometry", "atoms"])
    {
        // Inline atom validation reports all invalid coordinates together after
        // evaluating the contract, including Nickel's TOML non-finite tags.
        return None;
    }
    if let Some(Term::Closurize(inner)) = value.as_term() {
        return non_finite_value(inner, positions, path);
    }
    if value
        .as_enum_tag()
        .is_some_and(|tag| matches!(tag.label(), "PlusInfinity" | "MinusInfinity" | "NotANumber"))
    {
        let span = positions.get(value.pos_idx()).into_opt().map(|span| {
            let start = span.start.to_usize();
            (start, span.end.to_usize() - start).into()
        });
        return Some((path.clone(), span));
    }
    if let Some(record) = value.as_record().and_then(Container::into_opt) {
        for (name, field) in &record.fields {
            if let Some(value) = &field.value {
                path.push(name.label().to_owned());
                let found = non_finite_value(value, positions, path);
                path.pop();
                if found.is_some() {
                    return found;
                }
            }
        }
    }
    value.as_array().and_then(|array| {
        array
            .iter()
            .find_map(|value| non_finite_value(value, positions, path))
    })
}

#[cfg(test)]
pub(crate) fn source_locations(toml: &str) -> Result<TomlSourceMap, Vec<ConfigurationError>> {
    toml_context("<input.toml>", toml).map(|(_, locations)| locations)
}

#[cfg(test)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn missing_virtual_import_is_reported() {
    let mut context = Context::new();
    let error = context
        .eval("import \"nickelfs:missing.ncl\"", true)
        .unwrap_err();
    let diagnostic = context.configuration_error(None, error);
    assert!(diagnostic.message.contains("nickelfs:missing.ncl"));
}

#[cfg(test)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn toml_non_finite_numbers_keep_paths_and_spans() {
    for (source, path, literal) in [
        (
            "[method.hf]\nconvergence_threshold = nan\n",
            "method.hf.convergence_threshold",
            "nan",
        ),
        (
            "[method.hf]\nconvergence_threshold = inf\n",
            "method.hf.convergence_threshold",
            "inf",
        ),
        (
            "method = { hf = { convergence_threshold = +inf } }\n",
            "method.hf.convergence_threshold",
            "+inf",
        ),
        (
            "[unexpected]\nvalues = [1, { inner = -inf }]\n",
            "unexpected.values.inner",
            "-inf",
        ),
        ("[[unexpected]]\nvalue = nan\n", "unexpected.value", "nan"),
    ] {
        let Err(errors) = toml_context("input.toml", source) else {
            panic!("expected a non-finite value to be rejected");
        };
        assert_eq!(errors.len(), 1);
        let error = &errors[0];
        assert!(matches!(error.kind, ConfigurationErrorKind::Domain));
        assert_eq!(error.path.as_deref(), Some(path));
        let span = error.span.expect("the non-finite number has a source span");
        assert_eq!(&source[span.offset()..span.offset() + span.len()], literal);
    }
    assert!(toml_context("input.toml", "[basis]\nname = 'nan'\n").is_ok());
    assert!(toml_context("input.toml", "[method.hf]\nconvergence_threshold = 1e309\n").is_err());
}

#[cfg(test)]
fn evaluate_input(expression: &str) -> Result<Input, Vec<ConfigurationError>> {
    evaluate_input_with_context(expression, Context::new())
}

fn collect_errors(
    context: &mut Context,
    expression: &str,
    path: &mut Vec<String>,
    calculation_index: usize,
    errors: &mut Vec<ConfigurationError>,
) {
    // Atom-domain errors are not Nickel contract failures. Collect them alongside
    // independent configuration errors using the same sibling traversal.
    if path
        .iter()
        .map(String::as_str)
        .eq(["calculations", "molecule", "geometry", "atoms"])
    {
        if let Ok(atoms) = context.eval(expression, true) {
            geometry::validate_atoms(context, &atoms, calculation_index, errors);
            return;
        }
    }
    match context.eval(expression, false) {
        Ok(value) => {
            if path
                .iter()
                .map(String::as_str)
                .eq(["calculations", "molecule"])
            {
                if let Ok(atoms) = context.eval(&format!("({expression}).geometry.atoms"), true) {
                    let charge = context.eval(&format!("({expression}).charge"), true).ok();
                    let multiplicity = context
                        .eval(&format!("({expression}).multiplicity"), true)
                        .ok();
                    geometry::validate_state(
                        context,
                        &atoms,
                        charge.as_ref(),
                        multiplicity.as_ref(),
                        calculation_index,
                        errors,
                    );
                }
            }
            if path
                .iter()
                .map(String::as_str)
                .eq(["calculations", "method", "mp2", "memory_limit"])
            {
                if let Some(text) = value.as_string().map(|text| text.as_str()) {
                    if let Err(message) = text.parse::<MemoryLimit>() {
                        errors.push(ConfigurationError {
                            kind: ConfigurationErrorKind::Domain,
                            path: Some("method.mp2.memory_limit".to_owned()),
                            message,
                            span: None,
                            details: Vec::new(),
                        });
                    }
                }
            }
            if let Some(record) = value.as_record().and_then(Container::into_opt) {
                for name in record.fields.keys() {
                    let name = name.label();
                    let key =
                        serde_json::to_string(name).expect("serializing a string cannot fail");
                    path.push(name.to_owned());
                    collect_errors(
                        context,
                        &format!("({expression}).{key}"),
                        path,
                        calculation_index,
                        errors,
                    );
                    path.pop();
                }
            } else if let Some(array) = value.as_array() {
                let is_calculation_array = path.iter().map(String::as_str).eq(["calculations"]);
                for index in 0..array.len() {
                    collect_errors(
                        context,
                        &format!("std.array.at {index} ({expression})"),
                        path,
                        if is_calculation_array {
                            index
                        } else {
                            calculation_index
                        },
                        errors,
                    );
                }
            }
        }
        Err(error) => {
            let configuration_path = path
                .strip_prefix(&["calculations".to_owned()])
                .unwrap_or(path);
            errors.push(context.configuration_error(
                (!configuration_path.is_empty()).then(|| configuration_path.join(".")),
                error,
            ));
        }
    }
}

#[cfg(test)]
fn evaluate(expression: &str) -> Result<Input, String> {
    evaluate_input(expression).map_err(|errors| {
        errors
            .into_iter()
            .map(|error| error.message)
            .collect::<Vec<_>>()
            .join("\n")
    })
}

#[cfg(test)]
#[cfg_attr(
    all(target_arch = "wasm32", target_os = "unknown"),
    ignore = "The test enumerates fixtures through the native filesystem"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn nickel_rejects_invalid_contracts() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/nickel/invalid");
    for entry in std::fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        let source = std::fs::read_to_string(&path).unwrap();
        let error = evaluate(&source).expect_err(&format!("{} must fail", path.display()));
        assert!(
            error.contains("contract") || error.contains("missing definition"),
            "{}: {error}",
            path.display()
        );
    }
}

#[cfg(test)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn nickel_defaults_and_batches_are_resolved() {
    let result = evaluate(r#"[{ basis.name = "sto-3g", method.hf.guess = { type = "OneElectron", perturbation = {seed = 42} } }, { basis.name = "6-31g", method.mp2 = {} }]"#).unwrap();
    assert_eq!(result.len(), 2);
    assert_eq!(result[0].basis.name, "sto-3g");
    assert_eq!(result[1].basis.name, "6-31g");
    assert!(result[0].method.mp2.is_none());
    assert!(result[1].method.mp2.is_some());
    assert!(evaluate("[]").is_err());
}

#[cfg(test)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn rebuilt_nested_json_preserves_values_and_validation() {
    let valid = r#"[{"basis":{"name":"sto-3g"},"method":{"hf":{"diis":{"enabled":true,"max_history":8},"guess":{"type":"Random","distribution":"Normal","mean":0,"std_dev":1,"seed":42}}}}]"#;
    let input = evaluate(&format!(
        "std.deserialize 'Json {}",
        serde_json::to_string(valid).unwrap()
    ))
    .unwrap();
    assert!(input[0].method.hf.diis.enabled);
    assert_eq!(input[0].method.hf.diis.max_history, 8);
    for invalid in [
        valid.replace("\"max_history\":8", "\"max_history\":\"wrong\""),
        valid.replace("\"enabled\":true", "\"enabled\":true,\"unknown\":1"),
    ] {
        assert!(evaluate(&format!(
            "std.deserialize 'Json {}",
            serde_json::to_string(&invalid).unwrap()
        ))
        .is_err());
    }
}

#[cfg(test)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn production_toml_frontend_accepts_tagged_and_optional_settings() {
    for settings in [
        "",
        "[method.mp2]\nmemory_limit = '513 B'\nfrozen_orbitals = 2\n",
        "[method.hf.guess]\ntype = 'Zero'\n",

        "[method.hf.guess]\ntype = 'CoreHamiltonian'\n[method.hf.guess.perturbation]\nseed = 42\n",
        "[method.hf.guess]\ntype = 'OneElectron'\n[method.hf.guess.perturbation]\ndistribution = 'Uniform'\nmin = -0.01\nmax = 0.02\n",
        "[method.hf.guess]\ntype = 'Random'\ndistribution = 'Normal'\nmean = 0.5\nstd_dev = 0.01\nseed = 42\n",
        "[integrals]\nschwarz_threshold = 0\n[cache]\nenabled = true\n",
        "[molecule]\nunits = 'Bohr'\ncharge = -1\nmultiplicity = 2\n",
    ] {
        let source = format!("[basis]\nname = 'sto-3g'\n{settings}");
        crate::parse_toml("parity.toml", &source).unwrap();
    }
}

#[cfg(test)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn geometry_paths_accept_relative_and_native_absolute_forms() {
    for path in ["molecule.xyz", "../data/molecule.xyz", "data/molecule.xyz"] {
        let toml = format!("[basis]\nname = 'sto-3g'\n[molecule]\ngeometry = '{path}'\n");
        assert!(crate::parse_toml("input.toml", &toml).is_ok(), "{path}");
        let nickel = format!(
            "{{ basis.name = \"sto-3g\", molecule.geometry = {} }}",
            serde_json::to_string(path).unwrap()
        );
        assert!(evaluate(&nickel).is_ok(), "{path}");
    }
    for path in [
        "/tmp/molecule.xyz",
        r"C:\data\molecule.xyz",
        "C:/data/molecule.xyz",
        r"data\molecule.xyz",
        "//server/share/molecule.xyz",
        r"\\server\share\molecule.xyz",
    ] {
        let toml = format!("[basis]\nname = 'sto-3g'\n[molecule]\ngeometry = '{path}'\n");
        assert!(crate::parse_toml("input.toml", &toml).is_ok(), "{path}");
        let nickel = format!(
            "{{ basis.name = \"sto-3g\", molecule.geometry = {} }}",
            serde_json::to_string(path).unwrap()
        );
        assert!(evaluate(&nickel).is_ok(), "{path}");
    }
}

#[cfg(test)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn inline_geometries_and_metadata_are_preserved() {
    let source = r#"
        let distances = [0.74, 1.5] in
        std.array.map (fun r => {
          molecule = {
            units = "Angstrom",
            geometry = {
              comment = "H2",
              atoms = [["H", 0, 0, -r / 2], { element = 1, position = [0, 0, r / 2] }],
            },
          },
          basis.name = "sto-3g",
          metadata = { label = "H2", bond_length = r },
        }) distances
    "#;
    let input = evaluate_input_with_context(source, Context::new()).unwrap_or_else(|errors| {
        panic!(
            "{}",
            errors
                .iter()
                .map(|error| error.message.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        )
    });
    assert_eq!(input.len(), 2);
    assert!(matches!(
        input[0].molecule.geometry,
        crate::config::GeometryInput::Inline(_)
    ));
    assert_eq!(input[0].metadata.as_map()["label"], "H2");
    assert_eq!(input[1].metadata.as_map()["bond_length"], 1.5);
    for calculation in &input {
        let toml = calculation.to_toml().unwrap();
        assert_eq!(
            crate::parse_toml("round-trip.toml", &toml).unwrap()[0],
            *calculation
        );
    }
    let nickel = input.to_nickel().unwrap();
    assert_eq!(
        crate::parse_nickel("round-trip.ncl", &nickel).unwrap(),
        input
    );
}

#[cfg(test)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn nickel_rejects_nested_types_ranges_and_tags() {
    for field in [
        "molecule.geometry = 1",
        "molecule.charge = 2147483648",
        "molecule.multiplicity = 256",
        "molecule.units = \"Unknown\"",
        "basis.name = true",
        "method.hf.max_iterations = 0",
        "method.hf.max_iterations = 1.5",
        "method.hf.convergence_threshold = 0",
        "method.hf.orthogonalization.linear_dependency_threshold = -1",
        "method.mp2.frozen_orbitals = -1",
        "method.mp2.memory_limit = 512",
        "method.hf.diis.enabled = 1",
        "output.scf = \"Normal\"",
        "cache.extra = true",
        "method.hf.guess = {type = \"Random\", distribution = \"Unknown\"}",
        "method.hf.guess = {type = \"Random\"}",
    ] {
        assert!(
            evaluate(&format!("{{ basis.name = \"sto-3g\", {field} }}")).is_err(),
            "{field}"
        );
    }
}

#[cfg(test)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn native_contract_notes_are_preserved() {
    let mut context = Context::new();
    let error = context.eval(r#"0 | std.contract.custom (fun _ _ => 'Error { message = "invalid setting", notes = ["native contract advice"] })"#, true).unwrap_err();
    let error = context.configuration_error(None, error);
    assert!(error.details.iter().any(|detail| detail
        .notes
        .as_deref()
        .is_some_and(|notes| notes.contains("native contract advice"))));
}
