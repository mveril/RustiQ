# Embedded Nickel configuration schema

The embedded Nickel schema is authoritative for TOML and native Nickel defaults
and validation, delivered in PRs #101 and #103. Nickel's native TOML import parses the in-memory source once
and preserves its locations. The source mapper walks Nickel's parsed value and
supplies spans only; it does not parse TOML or construct configuration.
Canonical rendering and `init` export TOML through Nickel. Default omission
resolves one minimal configuration through Nickel, then compares the serialized
fields with Nickel’s resolved defaults. Required basis names and explicit method
sections stay in the output.
Direct `toml` and `toml-spanner` dependencies were removed. `toml_edit` remains
only as a post-export formatting layer for canonical TOML; it is not a
configuration schema authority. It also provides a narrow parser-safety check
for non-finite TOML floats that Nickel's importer cannot represent.

The private frontend pins `nickel-lang-core` to 0.19.0 because the stable
`nickel-lang` interface does not expose native in-memory imports or structured
diagnostic locations. Core API changes must remain isolated in this frontend.

Nickel errors are adapted to miette using original TOML locations when a
contract error identifies an explicit field. Nickel-injected defaults have no
source span. After a failed export, the frontend evaluates independent fields
through Nickel field access and collects their failures as related miette
diagnostics. Native Nickel labels, source files, and notes are retained as
related miette details, including TOML syntax errors. A failed parent contract
is reported once, since its children cannot be validated until the parent is corrected. Successful inputs keep a
single evaluation pass.
`calculation.ncl` owns the intended defaults and closed contracts, `resolve.ncl`
normalizes a record or a non-empty array, and `rebuild-data.ncl` is a private
migration workaround. No external Nickel executable is needed.

The Nickel 2.2.0 / nickel-lang-core 0.18.0 migration exposed an assertion on `value.is_constant()` in
`eval/fixpoint.rs` when a nested deserialized record receives a record contract.
Recursive mapping rebuilds records and arrays into deferred computations before
contract application, avoiding the assertion without patching dependencies or
disabling debug assertions. Imported TOML compatibility tests and nested JSON
regression tests must remain while this workaround is needed. Replace it after
an upstream fix has been verified against those tests. It is not part of the
public input schema. See exploratory POC #96 for the diagnosis.

Native `.ncl` inputs use the same contracts and normalization. Input sources
are registered under their real paths and prepared with Nickel's import
resolver, retaining imported-file diagnostics. Imports resolve relative to the
importing file; runtime geometry paths resolve relative to the top-level input.
All batch entries are validated before execution. The CLI executes them in
order and continues after individual runtime errors. Scientific configuration
converted from Nickel expressions has no fabricated byte spans.

The shared `memory-limit.ncl` contract checks percentage syntax and its
1–100 range for both integrals and MP2. Rust applies the same checks when
deserializing and parses fixed byte sizes.
Source spans are attached separately after fallible conversion to core types.
An omitted HF section produces fully resolved HF defaults without source spans.

For file inputs, relative geometry paths are resolved from the directory of the
top-level input; absolute paths retain the host platform semantics. Prefer /
separators in relative paths for portability. For stdin, relative paths are
resolved from the current working directory. CLI cache-directory arguments stay
relative to the caller's working directory. The process directory is never
changed to resolve resources.

Verification:

```sh
cargo test --locked --offline --no-default-features --bin rustiq runfile::
cargo test --offline --workspace --all-targets --all-features
cargo test --offline --workspace --all-targets --no-default-features
cargo clippy --offline --workspace --all-targets --all-features -- -D warnings
```

The accepted `Random` density guess syntax remains unchanged: its distribution
must be specified explicitly, as before the Nickel migration.

Method-only TOML for `run --post-scf` reuses the MP2 contract in `mp2.ncl`.
The Post-HF frontend resolves the method table independently of the full
calculation contract.
