use rustiq_input::{output::Defaults, parse_nickel, parse_toml};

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
            &input.to_toml(Defaults::Include).into_diagnostic()?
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
    assert_eq!(input.calculations()[0].basis.name, "sto-3g");
    assert_eq!(input.calculations()[1].basis.name, "cc-pvdz");
    assert!(input.single_calculation().is_err());
    let exported = input.to_nickel().into_diagnostic()?;
    assert_eq!(parse_nickel("export.ncl", &exported)?, input);
    Ok(())
}
