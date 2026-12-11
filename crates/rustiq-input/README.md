# RustiQ input

Resolve TOML or Nickel runfiles using the same contracts as the RustiQ CLI.
The resulting records describe calculations and resource paths. Applications
supply the geometry and basis and decide whether to prepare and run each
calculation.

For trusted TOML or Nickel, use `text.parse::<rustiq_input::ParsedInput>()`.
Nickel is tried after a TOML syntax error and can read files through imports.
Use the named parsing functions to select the format or set the source origin.

Parsing and `ResolvedCalculationConfig::new(basis_name)` return read-only
`Validated` records. Call `into_editable()` before modifying a record or
reordering a batch. Editable batches support `push`, `insert`, `remove`,
`swap_remove`, and `pop`, with removal operations preserving at least one
calculation. `remove` and `swap_remove` return errors for invalid indices or
attempts to remove the last calculation; `pop` returns `None` in a singleton
batch. `validate()` returns a new validated value while keeping
the draft available. Only validated inputs support checked runfile exports
and the core builder. Serde deserializes only the `Editable` state.
The generic `output::render_toml_fragment` formats fragments without
applying the runfile contracts.

Run these examples from the workspace root:

- `cargo run -p rustiq-chem-input --example round_trip` parses a named TOML
  source, resolves its geometry reference, and exports a semantic round trip
  through Nickel.
- `cargo run -p rustiq-chem-input --example nickel_batch` evaluates a study and
  inspects the resolved calculation list without executing it.
