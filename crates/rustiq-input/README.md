# RustiQ input

Resolve TOML or Nickel runfiles using the same contracts as the RustiQ CLI.
The resulting records describe calculations and resource paths. Applications
supply the geometry and basis and decide whether to prepare and run each
calculation.

For trusted TOML or Nickel, use `text.parse::<rustiq_input::ParsedInput>()`.
Nickel is tried after a TOML syntax error and can read files through imports.
Use the named parsing functions to select the format or set the source origin.

Use `ParsedInput` as a slice to inspect, edit, or reorder calculations without
changing the batch length. Create a record with
`ResolvedCalculationConfig::new(basis_name)` to use the Nickel defaults without
writing a runfile. Call `validate()` on a record or batch to check edited
values against the frontend contracts without exporting. Checked exports
produce TOML or human-readable Nickel and verify the result against the
runfile contracts. The generic
`output::render_toml_fragment` function is for formatting fragments that
do not represent an entire runfile.

Run these examples from the workspace root:

- `cargo run -p rustiq-chem-input --example round_trip` parses a named TOML
  source, resolves its geometry reference, and exports a semantic round trip
  through Nickel.
- `cargo run -p rustiq-chem-input --example nickel_batch` evaluates a study and
  inspects the resolved calculation list without executing it.
