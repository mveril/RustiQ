//! Resolve a Nickel study and inspect its members without running calculations.
fn main() -> miette::Result<()> {
    let source = r#"
        std.array.map
          (fun name => { basis.name = name, method.mp2 = {} })
          ["sto-3g", "cc-pvdz"]
    "#;
    let input = rustiq_input::parse_nickel("study.ncl", source)?;
    for calculation in input.calculations() {
        println!("Basis: {}", calculation.basis.name);
    }
    Ok(())
}
