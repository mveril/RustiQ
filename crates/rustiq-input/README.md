# RustiQ Input

RustiQ Input is the reusable runfile frontend behind [RustiQ](https://github.com/mveril/RustiQ).
It resolves TOML and Nickel inputs using the same contracts as the RustiQ CLI,
without linking the scientific engine.

The library provides validated calculation records, editable drafts, diagnostics,
and checked serialization. Applications load geometry and basis data, decide
when to prepare and run calculations, and handle output. The Cargo package is
`rustiq-chem-input`; its Rust import name is `rustiq_input`.

RustiQ is experimental. Input validation checks configuration contracts, not
scientific accuracy or the availability of the requested numerical backend.

- [API documentation](https://docs.rs/rustiq-chem-input)
- [RustiQ manual](https://mveril.github.io/RustiQ/)
- [Source, examples, and scientific validation](https://github.com/mveril/RustiQ)

RustiQ-authored source is licensed under MIT OR Apache-2.0. See the
[distribution terms](https://github.com/mveril/RustiQ/blob/main/DISTRIBUTION.md)
for third-party licensing information.

## Quick start

For RustiQ beta.3, add the following dependency to your application's
Cargo manifest:

```toml
[dependencies]
rustiq-chem-input = { version = "=0.1.0-beta.3" }
```

Parse and inspect a runfile without running a scientific calculation:

```rust
use rustiq_input::parse_toml;

fn main() {
    let source = "[basis]\nname = 'sto-3g'\n";
    let input = parse_toml("h2.toml", source).expect("valid runfile");
    let calculation = input.single_calculation().expect("single calculation");

    println!("Basis: {}", calculation.basis.name);
    println!("{}", input.to_nickel().expect("valid Nickel export"));
}
```

For trusted TOML or Nickel, use `text.parse::<rustiq_input::Input>()`.
Nickel is tried after a TOML syntax error and can read files through imports
with the process's permissions. Use the named parsing functions to select the
format or set the source origin. Nickel inputs must be trusted.

Enable the `input` feature of `rustiq-chem-core` to apply validated records to
a scientific calculation builder. The core re-exports this crate as
`rustiq_core::input`. The input crate itself does not depend on the core;
features such as `direct-scf` and `density-fitting` belong to the scientific
engine, not the runfile frontend.

From beta 4, `rustiq_input::molecules` re-exports the shared molecular model
(`Atom`, `Geometry`, `Molecule`), XYZ parsing and validation. These are the
same types exposed by the core, so no adapter or conversion is required.
The input crate does not request the shared crate's optional `rayon`
feature; the core enables it. File references in runfiles still need to
be resolved and loaded by the application.

## Edit, validate, and export

Parsing and `CalculationConfig::new(basis_name)` return read-only
`Validated` records. Call `into_editable()` before modifying a record or
reordering a batch. Editable batches support `push`, `insert`, `remove`,
`swap_remove`, `pop`, and the standard `Extend` trait, with removal operations
preserving at least one calculation. `remove` and `swap_remove` return errors
for invalid indices or attempts to remove the last calculation; `pop` returns
`None` in a singleton batch. `validate()` returns a new validated value while keeping
the draft available. Only validated inputs support checked runfile exports
and the core builder. Serde deserializes only the `Editable` state.
Use `CalculationConfig::new(basis_name)?.into_editable()` to
start an editable record. `BatchError` describes collection operations and
`config::ConversionError` describes conversions to or from scientific options.
`parse_post_scf_toml` returns a read-only `PostScfInput` and source locations.
Both validated records and batches expose `to_toml()` and `to_nickel()`
(including defaults) as well as their
`_with_defaults` variants. TOML supports a single calculation, and Nickel
exports an ordered array (including for a single record). Exported paths
are preserved as values, not relocated relative to the output file.
The generic `output::render_unvalidated_toml_fragment` formats fragments without
applying the runfile contracts.

## Examples

Run these examples from the workspace root:

- `cargo run --locked -p rustiq-chem-input --example round_trip` parses a named TOML
  source, resolves its geometry reference, and exports a semantic round trip
  through Nickel.
- `cargo run --locked -p rustiq-chem-input --example nickel_batch` evaluates a study and
  inspects the resolved calculation list without executing it.
