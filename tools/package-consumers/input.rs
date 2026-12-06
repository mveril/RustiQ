use rustiq_input::{output::Defaults, ParsedInput};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"[{ basis.name = "sto-3g" }, { basis.name = "cc-pvdz" }]"#;
    let mut input: ParsedInput = source.parse()?;
    input.swap(0, 1);
    input[0].molecule.charge = 1;
    let nickel = input.to_nickel_with_defaults(Defaults::Omit)?;
    assert_eq!(nickel.parse::<ParsedInput>()?, input);
    Ok(())
}
