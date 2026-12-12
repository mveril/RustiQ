//! Resolve named input, inspect its geometry reference, and export it as Nickel.
use rustiq_input::{output::Defaults, parse_nickel, parse_toml};

fn main() -> miette::Result<()> {
    use miette::IntoDiagnostic;
    let input = parse_toml(
        "cases/h2.toml",
        "[basis]\nname = 'sto-3g'\n[method.mp2]\nmemory_limit = '64 MiB'\n",
    )?;
    let calculation = input.single_calculation().into_diagnostic()?;
    if let Some(mp2) = &calculation.method.mp2 {
        println!("MP2 memory: {}", mp2.memory_limit);
    }
    let geometry = calculation.resource_path(Some(std::path::Path::new("cases/h2.toml")));
    println!("Geometry reference: {}", geometry.display());
    let nickel = input.to_nickel().into_diagnostic()?;
    let recovered = parse_nickel("export.ncl", &nickel)?;
    println!(
        "{}",
        recovered
            .to_toml_with_defaults(Defaults::Omit)
            .into_diagnostic()?
    );
    Ok(())
}
