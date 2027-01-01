# Authoritative references

These documents remain the sources of truth:

- [Molecular and basis-set data sources](data-sources.md): provenance and
  reuse notes for molecular geometries and locally stored basis datasets.

- [Command-line reference](cli.md): shipped commands, principal options,
  output behavior, and availability boundaries.
- [TOML calculation configuration](../user-guide/configuration.md) and
  [Nickel studies](../user-guide/nickel-studies.md): runnable inputs linked to
  the authoritative Nickel defaults and validation below.

- [Persistence V1 specification](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/docs/persistence-format-v1.md):
  the portable ZIP/ZIP64 `.rustiq` contract.
- [Persistence V3 metadata extension](https://github.com/mveril/RustiQ/blob/main/docs/persistence-format-v3.md):
  per-calculation data-only metadata and V1 archive compatibility.
- [Calculation JSON schema](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/schemas/calculation-output-v1.schema.json)
  and [batch JSON schema](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/schemas/batch-output-v1.schema.json) (V1).
  See also [calculation V2](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/schemas/calculation-output-v2.schema.json)
  and [batch V2](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/schemas/batch-output-v2.schema.json).
  Results with user metadata use [calculation V3](https://github.com/mveril/RustiQ/blob/main/schemas/calculation-output-v3.schema.json)
  and [batch V3](https://github.com/mveril/RustiQ/blob/main/schemas/batch-output-v3.schema.json).
- Post-HF campaign JSON schemas: [V1](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/schemas/post-scf-output-v1.schema.json) and [V3 with metadata](https://github.com/mveril/RustiQ/blob/main/schemas/post-scf-output-v3.schema.json).
- Artifact inspection JSON schemas: [V1](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/schemas/artifact-inspection-v1.schema.json) and [V3 with metadata](https://github.com/mveril/RustiQ/blob/main/schemas/artifact-inspection-v3.schema.json).
- [Artifact verification JSON schema](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/schemas/artifact-verification-v1.schema.json).
- [Embedded Nickel schema](https://github.com/mveril/RustiQ/tree/v0.1.0-beta.3/crates/rustiq-input/src/nickel):
  input defaults and validation.
- [Rustdoc](../development/contributing.md): public Rust API reference.
- [CONTRIBUTING.md](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/CONTRIBUTING.md):
  contribution requirements.
- [CITATION.cff](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/CITATION.cff):
  project citation metadata.
- [ROADMAP.md](https://github.com/mveril/RustiQ/blob/main/ROADMAP.md)
  and [issues](https://github.com/mveril/RustiQ/issues): future work.

The directory-backed local AO ERI cache is disposable, machine-local storage.
A portable `.rustiq` bundle is a deliberate scientific snapshot accessed by
the CLI and Rust APIs. A cache directory is not a portable bundle.

The `rustiq-chem-input` crate resolves TOML and Nickel using the same contracts
as the CLI. Its named-source and file APIs return one or more resolved records
without loading geometry or basis data. Relative Nickel imports use the
source path and then each importing file as their origin. Resolve relative
geometry paths against the top-level input file's directory, or the working
directory for an input with no file path.

Enable the core crate's `input` feature to convert these records into
scientific options. The application supplies resources and decides which
calculations to prepare or run. From the repository root, run the builder
example with `cargo run -p rustiq-chem-core --features input --example parse_input`.

For parsing and serialization without the core, run
`cargo run -p rustiq-chem-input --example round_trip` from the repository root.
Run `cargo run -p rustiq-chem-input --example nickel_batch` to resolve and
inspect a Nickel study.

The frontend returns a `Input` containing resolved calculations.
Use `str::parse::<Input>()` for trusted in-memory TOML or Nickel.
It tries Nickel only when TOML has a syntax error. Valid TOML with invalid
configuration produces TOML diagnostics. Use the named parsers to select
a format, provide an import origin, or obtain TOML source locations. If
both syntaxes accept the text, TOML takes precedence.
`str::parse::<MemoryLimit>()` accepts the same byte sizes, whole percentages,
and `auto` setting as runfiles. `Display` writes the canonical policy, such as
`512 MiB`, `75%`, or `auto`. The core's `MemoryLimit::resolve` returns the byte
budget as a `Result`. An explicit percentage can return a
`MemoryDiscoveryError` when available memory is unknown.

A `Input<Validated>` supports iteration by value and shared reference.
Call `into_editable()` to obtain a `Input<Editable>` supporting mutable
iteration, editing and reordering while keeping the batch length fixed. Use
`TryFrom<Vec<_>>` to construct a nonempty batch or
`TryFrom<Input>` to take ownership of its only calculation. A single
resolved calculation converts into a one-item batch with `From`. Use
`str::parse::<CalculationConfig>()` to parse a single TOML or
Nickel calculation directly.

Applications using the core's optional `input` feature can access the
complete frontend as `rustiq_core::input`. This is the same API
available directly from `rustiq_input`.

The named TOML parser can also return source locations for fields that were
explicitly supplied. Offsets and lengths are in bytes. Parse errors expose
structured labels and related diagnostics through `miette::Diagnostic`.
RustiQ retains the existing span type while issue [#295] reviews that boundary.

Both record and batch types default to the `Validated` typestate. Only the
`Editable` state permits mutation or Serde deserialization. Call
`validate()` on an editable value to obtain a validated snapshot without
consuming the draft. Only validated inputs support checked runfile exports
and the scientific builder's `with_input` method. A Rust caller using density
fitting first loads the auxiliary `BasisFile`, then validates it with
`DensityFittingBasis::from_file` (infer from a declared role) or
`DensityFittingBasis::for_jk` (explicit JK, including custom files with
no fitting role). Pass the result to `CalculationBuilder::with_density_fitting`.
The canonical identifier comes from the file, and preparation checks it
against the molecule. Apply the runfile and other integral settings first:
replacing them clears any previously attached auxiliary file. Use
`clear_density_fitting()` to return to conventional integrals while keeping
the current strategy, memory limit, and screening threshold. Exports also detect
changes caused by format limits. Core
conversions independently check scientific values such as convergence
thresholds and distribution parameters. Nickel exports write editable
records and arrays and are checked by reading the generated input back.
`Defaults::Omit` keeps an explicitly requested MP2 section even if it has
no nondefault settings. The low-level `output::render_unvalidated_toml_fragment`
formats a generic Serde value without applying the runfile contracts.

The Nickel API is for trusted inputs. The embedded evaluation path uses
Nickel 0.19's filesystem resolver throughout the import graph; the source
name does not restrict filesystem access. A reliable no-import or restricted
directory mode needs a separately reviewed resolver integration
([#300]). Such a
mode would only govern imports and would not be an execution sandbox.

[#295]: https://github.com/mveril/RustiQ/issues/295

[#300]: https://github.com/mveril/RustiQ/issues/300
