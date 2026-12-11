use rustiq_input::{output::Defaults, parse_nickel, parse_toml, Editable, ParsedInput};

#[test]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify round-trip semantics"
)]
fn round_trip_resolved_input() -> miette::Result<()> {
    use miette::IntoDiagnostic;
    let input = parse_toml(
        "input.toml",
        "[basis]\nname = 'sto-3g'\n[method.mp2]\nmemory_limit = '513 B'\n",
    )?;
    assert_eq!(
        parse_toml(
            "export.toml",
            &input
                .to_toml_with_defaults(Defaults::Include)
                .into_diagnostic()?
        )?,
        input
    );
    assert_eq!(
        parse_nickel("export.ncl", &input.to_nickel().into_diagnostic()?)?,
        input
    );
    Ok(())
}

#[test]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify batch order and round-trip semantics"
)]
fn round_trip_nickel_batch() -> miette::Result<()> {
    use miette::IntoDiagnostic;
    let input = parse_nickel(
        "batch.ncl",
        r#"[{ basis.name = "sto-3g" }, { basis.name = "cc-pvdz" }]"#,
    )?;
    assert_eq!(input[0].basis.name, "sto-3g");
    assert_eq!(input[1].basis.name, "cc-pvdz");
    assert!(input.single_calculation().is_err());
    let exported = input.to_nickel().into_diagnostic()?;
    assert_eq!(parse_nickel("export.ncl", &exported)?, input);
    Ok(())
}

#[test]
#[allow(
    clippy::unwrap_used,
    reason = "The fixtures and programmatic edits are expected to be valid"
)]
fn edited_guesses_and_special_paths_round_trip() {
    use rustiq_input::resolved::{Distribution, Guess, HfMethod};
    let defaults = parse_toml("input.toml", "[basis]\nname = 'sto-3g'\n[method.mp2]\n").unwrap();
    let normal = Distribution::Normal {
        mean: f64::MIN_POSITIVE,
        std_dev: 0.003,
        seed: Some(19),
    };
    let uniform = Distribution::Uniform {
        min: -0.02,
        max: 0.03,
        seed: Some(42),
    };
    for guess in [
        Guess::Zero,
        Guess::CoreHamiltonian {
            perturbation: Some(normal.clone()),
        },
        Guess::OneElectron {
            perturbation: Some(uniform.clone()),
        },
        Guess::Random {
            distribution: normal,
        },
        Guess::Random {
            distribution: uniform,
        },
    ] {
        for method in [HfMethod::Rhf, HfMethod::Uhf] {
            let mut record = defaults
                .single_calculation()
                .unwrap()
                .clone()
                .into_editable();
            record.molecule.geometry = "folder\\quoted\"%{literal}\t.xyz".into();
            record.method.hf.method = method;
            record.method.hf.guess = guess.clone();
            record.integrals.schwarz_threshold = 0.0;
            let input = ParsedInput::new(vec![record]).unwrap().validate().unwrap();
            for defaults in [Defaults::Include, Defaults::Omit] {
                assert!(
                    input.to_toml_with_defaults(defaults).is_ok(),
                    "{:?}",
                    input.to_toml_with_defaults(defaults)
                );
            }
            assert!(input.to_nickel().is_ok(), "{:?}", input.to_nickel());
        }
    }
}

#[test]
#[allow(
    clippy::unwrap_used,
    reason = "Construct valid fixtures before applying deliberately invalid edits"
)]
fn invalid_edits_do_not_validate() {
    use rustiq_input::resolved::ResolvedCalculationConfig;
    let parsed = parse_toml("input.toml", "[basis]\nname = 'sto-3g'\n[method.mp2]\n").unwrap();
    let original = parsed.single_calculation().unwrap().clone().into_editable();
    for edit in [
        (|c: &mut ResolvedCalculationConfig<Editable>| {
            c.method.hf.convergence_threshold = f64::NAN;
        }) as fn(&mut ResolvedCalculationConfig<Editable>),
        |c| c.method.hf.convergence_threshold = 0.0,
        |c| c.method.hf.diis.max_history = 1,
        |c| c.basis.name = "  ".into(),
        |c| c.molecule.geometry.clear(),
        |c| c.molecule.geometry = "bad\0path.xyz".into(),
        |c| c.method.hf.convergence_threshold = f64::INFINITY,
        |c| {
            c.method.mp2.as_mut().unwrap().memory_limit =
                rustiq_input::MemoryLimit::Fixed(bytesize::ByteSize::b(0));
        },
    ] {
        let mut record = original.clone();
        edit(&mut record);
        let input = ParsedInput::new(vec![record]).unwrap();
        assert!(input[0].validate().is_err());
        assert!(input.validate().is_err());
    }
}

#[test]
#[allow(
    clippy::unwrap_used,
    reason = "Verify explicit post-SCF settings and source spans"
)]
fn parse_post_scf_with_locations() {
    let source = "[method.mp2]\nmemory_limit = '513 B'\n";
    let (mp2, locations) = rustiq_input::parse_post_scf_toml("post.toml", source).unwrap();
    assert_eq!(mp2.unwrap().memory_limit.to_string(), "513 B");
    let span = locations.span(&["method", "mp2", "memory_limit"]).unwrap();
    assert_eq!(
        &source[span.offset()..span.offset() + span.len()],
        "'513 B'"
    );
}

#[test]
#[allow(
    clippy::unwrap_used,
    reason = "The test checks the offsets for a known source and error"
)]
fn structured_locations_are_byte_ranges() {
    let text = "# café\n[basis]\nname = 'sto-3g'\n";
    let (_, locations) = rustiq_input::parse_toml_with_locations("test.toml", text).unwrap();
    let span = locations.span(&["basis", "name"]).unwrap();
    assert_eq!(span.offset(), text.find("'sto-3g'").unwrap());
    assert!(locations.span(&["molecule", "geometry"]).is_none());

    let error = parse_toml("bad.toml", "[basis]\nname = 17\n").unwrap_err();
    let diagnostic: &dyn miette::Diagnostic = error.as_ref();
    assert!(diagnostic.labels().is_some() || diagnostic.related().is_some());
}

#[test]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify standard parsing traits"
)]
fn standard_string_parsing_matches_named_toml_and_memory_parsers() -> miette::Result<()> {
    use miette::IntoDiagnostic;
    use rustiq_input::MemoryLimit;

    let source = "[basis]\nname = 'sto-3g'\n[method.mp2]\nmemory_limit = '513 B'\n";
    assert_eq!(
        source.parse::<ParsedInput>()?,
        parse_toml("input.toml", source)?
    );
    let record = source.parse::<rustiq_input::resolved::ResolvedCalculationConfig>()?;
    let parsed = source.parse::<ParsedInput>()?;
    assert_eq!(&record, parsed.single_calculation().into_diagnostic()?);
    let limit = "513 B"
        .parse::<MemoryLimit>()
        .map_err(std::io::Error::other)
        .into_diagnostic()?;
    assert_eq!(limit, MemoryLimit::Fixed(bytesize::ByteSize::b(513)));
    assert_eq!(limit.to_string(), "513 B");
    assert!(MemoryLimit::try_from(bytesize::ByteSize::b(0)).is_err());
    assert!("0 B".parse::<MemoryLimit>().is_err());
    Ok(())
}

#[test]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify public collection traits"
)]
fn collection_traits_support_editing_and_owned_conversion() -> miette::Result<()> {
    use miette::IntoDiagnostic;
    use rustiq_input::resolved::{ResolutionError, ResolvedCalculationConfig};

    assert!(matches!(
        ParsedInput::<Editable>::try_from(Vec::new()),
        Err(ResolutionError::EmptyInput)
    ));
    let mut batch = parse_nickel(
        "study.ncl",
        r#"[{ basis.name = "sto-3g" }, { basis.name = "cc-pvdz" }]"#,
    )?
    .into_editable();
    assert_eq!(IntoIterator::into_iter(&batch).len(), 2);
    for calculation in &mut batch {
        calculation.molecule.charge = 1;
    }
    assert!(batch
        .as_ref()
        .iter()
        .all(|record| record.molecule.charge == 1));
    assert!(matches!(
        ResolvedCalculationConfig::<Editable>::try_from(batch.clone()),
        Err(ResolutionError::UnsupportedBatch { count: 2 })
    ));
    assert_eq!(batch.len(), 2);
    batch.swap(0, 1);
    assert_eq!(batch[0].basis.name, "cc-pvdz");
    batch[0].molecule.charge = 2;
    assert_eq!(batch[0].molecule.charge, 2);
    let records = Vec::from(batch);
    let restored = ParsedInput::try_from(records).into_diagnostic()?;
    let first = restored
        .into_iter()
        .next()
        .ok_or_else(|| miette::miette!("missing record"))?;
    let singleton = ParsedInput::from(first.clone());
    assert_eq!(
        ResolvedCalculationConfig::<Editable>::try_from(singleton).into_diagnostic()?,
        first
    );
    Ok(())
}

#[test]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify format detection and diagnostics"
)]
fn standard_string_parsing_also_accepts_nickel() -> miette::Result<()> {
    use rustiq_input::resolved::ResolvedCalculationConfig;

    let single = r#"let name = "sto-3g" in { basis.name = name }"#;
    let batch = r#"[{ basis.name = "sto-3g" }, { basis.name = "cc-pvdz" }]"#;
    assert_eq!(
        single.parse::<ParsedInput>()?,
        parse_nickel("single.ncl", single)?
    );
    let list = batch.parse::<ParsedInput>()?;
    assert_eq!(list.as_ref().len(), 2);
    assert_eq!(
        single.parse::<ResolvedCalculationConfig>()?.basis.name,
        "sto-3g"
    );
    assert!(batch.parse::<ResolvedCalculationConfig>().is_err());

    let invalid_toml = "[basis]\nname = 17\n";
    assert_eq!(
        invalid_toml
            .parse::<ParsedInput>()
            .expect_err("invalid input must fail")
            .to_string(),
        parse_toml("<input.toml>", invalid_toml)
            .expect_err("invalid input must fail")
            .to_string(),
    );
    let invalid = "{"
        .parse::<ParsedInput>()
        .expect_err("invalid input must fail");
    let diagnostic: &dyn miette::Diagnostic = invalid.as_ref();
    assert_eq!(diagnostic.related().map(Iterator::count), Some(2));
    Ok(())
}

#[test]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify format-specific limits"
)]
fn checked_nickel_retains_large_seeds_and_mp2_intent() -> miette::Result<()> {
    use miette::IntoDiagnostic;
    let input = parse_nickel(
        "study.ncl",
        r#"[
            {
                basis.name = "sto-3g",
                method.hf.guess = {
                    type = "Random", distribution = "Normal",
                    mean = 0, std_dev = 0.01, seed = 18446744073709551615,
                },
            },
            { basis.name = "sto-3g", method.mp2 = {} },
        ]"#,
    )?;
    let compact = input
        .to_nickel_with_defaults(Defaults::Omit)
        .into_diagnostic()?;
    assert!(compact.contains("18446744073709551615"));
    assert_eq!(compact.matches("mp2 =").count(), 1);
    assert_eq!(compact.parse::<ParsedInput>()?, input);
    let single = ParsedInput::from(input[0].clone());
    assert!(single.to_toml_with_defaults(Defaults::Include).is_err());
    Ok(())
}

#[test]
fn ambiguous_syntax_prefers_toml() {
    // Nickel parses this as an array expression; TOML parses it as a table.
    let source = "[basis]";
    let expected = parse_toml("<input.toml>", source).expect_err("missing basis name");
    assert_eq!(
        source
            .parse::<ParsedInput>()
            .expect_err("missing basis name")
            .to_string(),
        expected.to_string(),
    );
    assert!(parse_nickel("input.ncl", source).is_err());
    assert!(parse_toml("input.toml", "{ basis.name = \"sto-3g\" }").is_err());
}

#[test]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify escaping across the control-character range"
)]
fn nickel_strings_round_trip_for_control_characters() -> miette::Result<()> {
    use miette::IntoDiagnostic;
    let sample = parse_toml("input.toml", "[basis]\nname = 'sto-3g'\n")?;
    let original = sample.single_calculation().into_diagnostic()?;
    // Check the whole C0 and C1 range in one batch to keep evaluator cost low.
    let calculations = (0..=0x9f)
        .filter_map(char::from_u32)
        .filter(|value| value.is_control())
        .map(|control| {
            let mut record = original.clone().into_editable();
            record.basis.name = format!("雪\\\"%{{literal}}{control}end");
            record
        })
        .collect::<Vec<_>>();
    let input = ParsedInput::try_from(calculations)
        .into_diagnostic()?
        .validate()?;
    let output = input.to_nickel().into_diagnostic()?;
    assert_eq!(parse_nickel("control-characters.ncl", &output)?, input);
    Ok(())
}

#[cfg(unix)]
#[test]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify that invalid path encoding is not lost"
)]
fn validation_rejects_non_utf8_paths() -> miette::Result<()> {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};

    let mut input = parse_toml("input.toml", "[basis]\nname = 'sto-3g'\n")?.into_editable();
    input[0].molecule.geometry = OsString::from_vec(b"invalid-\xff.xyz".to_vec()).into();
    assert!(input.validate().is_err());
    Ok(())
}

#[test]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify defaults and edited configuration validation"
)]
fn construct_and_validate_editable_records() -> miette::Result<()> {
    use miette::IntoDiagnostic;
    use rustiq_input::resolved::ResolvedCalculationConfig;

    let first = ResolvedCalculationConfig::new("sto-3g")?;
    let expected: ResolvedCalculationConfig = "[basis]\nname = 'sto-3g'\n".parse()?;
    assert_eq!(first, expected);
    assert!(ResolvedCalculationConfig::new("  ").is_err());

    let name = "quoted\"\\%{not_code}雪";
    let second = ResolvedCalculationConfig::new(name)?;
    assert_eq!(second.basis.name, name);

    let history = second.method.hf.diis.max_history;
    let mut batch = ParsedInput::new(vec![first, second])
        .into_diagnostic()?
        .into_editable();
    let validated = batch.validate()?;
    batch[1].method.hf.diis.max_history = 1;
    assert_eq!(validated[1].method.hf.diis.max_history, history);
    assert!(batch.validate().is_err());
    batch[1].method.hf.diis.max_history = history;
    assert_eq!(batch.validate()?, validated);
    Ok(())
}

#[test]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify transport and typestate transitions"
)]
fn serde_transport_requires_validation() -> Result<(), Box<dyn std::error::Error>> {
    use rustiq_input::resolved::ResolvedCalculationConfig;

    let validated = ResolvedCalculationConfig::new("sto-3g")?;
    let encoded = serde_json::to_string(&validated)?;
    let mut editable: ResolvedCalculationConfig<Editable> = serde_json::from_str(&encoded)?;
    assert_eq!(editable.validate()?, validated);
    editable.method.hf.convergence_threshold = -1.0;
    assert!(editable.validate().is_err());

    let batch = ParsedInput::from(validated);
    let encoded = serde_json::to_string(&batch)?;
    let editable: ParsedInput<Editable> = serde_json::from_str(&encoded)?;
    assert_eq!(editable.validate()?, batch);
    Ok(())
}

#[test]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify editable batch operations and their invariants"
)]
fn editable_batch_supports_vec_like_operations() -> miette::Result<()> {
    use miette::IntoDiagnostic;
    use rustiq_input::resolved::{ResolutionError, ResolvedCalculationConfig};

    let record =
        |name| ResolvedCalculationConfig::new(name).map(ResolvedCalculationConfig::into_editable);
    let mut batch = ParsedInput::from(record("sto-3g")?);
    let initial = batch.clone();
    assert!(matches!(batch.remove(0), Err(ResolutionError::EmptyInput)));
    assert!(matches!(
        batch.swap_remove(0),
        Err(ResolutionError::EmptyInput)
    ));
    assert!(batch.pop().is_none());
    assert!(matches!(
        batch.remove(1),
        Err(ResolutionError::IndexOutOfBounds { index: 1, len: 1 })
    ));
    assert!(matches!(
        batch.swap_remove(usize::MAX),
        Err(ResolutionError::IndexOutOfBounds {
            index: usize::MAX,
            len: 1
        })
    ));
    assert!(matches!(
        batch.insert(2, record("invalid-index")?),
        Err(ResolutionError::IndexOutOfBounds { index: 2, len: 1 })
    ));
    assert_eq!(batch, initial);

    batch.push(record("cc-pvdz")?);
    batch.insert(1, record("6-31g")?).into_diagnostic()?;
    batch.insert(3, record("cc-pvtz")?).into_diagnostic()?;
    let names = |batch: &ParsedInput<Editable>| {
        batch
            .iter()
            .map(|record| record.basis.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&batch), ["sto-3g", "6-31g", "cc-pvdz", "cc-pvtz"]);
    assert_eq!(batch.remove(1).into_diagnostic()?.basis.name, "6-31g");
    assert_eq!(names(&batch), ["sto-3g", "cc-pvdz", "cc-pvtz"]);
    assert_eq!(batch.swap_remove(0).into_diagnostic()?.basis.name, "sto-3g");
    assert_eq!(names(&batch), ["cc-pvtz", "cc-pvdz"]);
    assert_eq!(
        batch
            .pop()
            .map(|record| record.basis.name.clone())
            .as_deref(),
        Some("cc-pvdz")
    );
    assert!(batch.pop().is_none());
    assert_eq!(batch.validate()?[0].basis.name, "cc-pvtz");
    Ok(())
}

#[test]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify strict Serde decoding without changing the wire format"
)]
fn guess_serde_rejects_unknown_fields() -> Result<(), Box<dyn std::error::Error>> {
    use rustiq_input::resolved::Guess;
    use serde_json::json;

    for value in [
        json!({"type": "Zero"}),
        json!({"type": "CoreHamiltonian", "perturbation": null}),
        json!({"type": "OneElectron", "perturbation": {
            "distribution": "Normal", "mean": 0.0, "std_dev": 0.01, "seed": 42
        }}),
        json!({"type": "Random", "distribution": "Normal", "mean": 0.0,
            "std_dev": 1.0, "seed": u64::MAX}),
        json!({"type": "Random", "distribution": "Uniform", "min": -1.0,
            "max": 1.0, "seed": null}),
    ] {
        let guess: Guess = serde_json::from_value(value.clone())?;
        assert_eq!(serde_json::to_value(&guess)?, value);

        let mut unknown = value;
        unknown["unexpected_parameter"] = json!(42);
        assert!(serde_json::from_value::<Guess>(unknown).is_err());
    }
    for value in [
        json!({"type": "Zero", "perturbation": null}),
        json!({"type": "CoreHamiltonian", "distribution": "Normal"}),
        json!({"type": "OneElectron", "perturbation": {
            "distribution": "Normal", "mean": 0.0, "std_dev": 1.0, "min": 0.0
        }}),
        json!({"type": "Random", "distribution": "Normal", "mean": 0.0,
            "std_dev": 1.0, "min": -1.0}),
        json!({"type": "Random", "distribution": "Uniform", "min": -1.0,
            "max": 1.0, "mean": 0.0}),
    ] {
        assert!(serde_json::from_value::<Guess>(value).is_err());
    }
    Ok(())
}

#[test]
#[allow(
    clippy::panic_in_result_fn,
    reason = "Assertions verify public export and construction APIs"
)]
fn single_record_exports_match_batch_exports() -> miette::Result<()> {
    use miette::IntoDiagnostic;
    use rustiq_input::{
        output::RenderError,
        resolved::{ResolutionError, ResolvedCalculationConfig},
    };

    let editable = ResolvedCalculationConfig::<Editable>::with_defaults("sto-3g")?;
    let record = editable.validate()?;
    let mut batch = ParsedInput::from(record.clone());
    assert_eq!(
        record.to_toml().into_diagnostic()?,
        batch.to_toml().into_diagnostic()?
    );
    assert_eq!(
        record.to_nickel().into_diagnostic()?,
        batch.to_nickel().into_diagnostic()?
    );
    for defaults in [Defaults::Include, Defaults::Omit] {
        assert_eq!(
            record.to_toml_with_defaults(defaults).into_diagnostic()?,
            batch.to_toml_with_defaults(defaults).into_diagnostic()?
        );
        assert_eq!(
            record.to_nickel_with_defaults(defaults).into_diagnostic()?,
            batch.to_nickel_with_defaults(defaults).into_diagnostic()?
        );
    }

    let mut draft = batch.into_editable();
    draft.extend(std::iter::empty());
    assert_eq!(draft.len(), 1);
    draft.extend([
        ResolvedCalculationConfig::<Editable>::with_defaults("cc-pvdz")?,
        ResolvedCalculationConfig::<Editable>::with_defaults("cc-pvtz")?,
    ]);
    batch = draft.validate()?;
    assert_eq!(batch[1].basis.name, "cc-pvdz");
    assert_eq!(batch[2].basis.name, "cc-pvtz");
    assert!(matches!(
        batch.to_toml(),
        Err(RenderError::Resolution(ResolutionError::UnsupportedBatch {
            count: 3
        }))
    ));
    Ok(())
}
