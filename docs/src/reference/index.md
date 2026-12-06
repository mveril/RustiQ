# Authoritative references

These documents remain the sources of truth:

- [Molecular and basis-set data sources](data-sources.md): provenance and
  reuse notes for molecular geometries and locally stored basis datasets.

- [Command-line reference](cli.md): shipped commands, principal options,
  output behavior, and availability boundaries.
- [TOML calculation configuration](../user-guide/configuration.md) and
  [Nickel studies](../user-guide/nickel-studies.md): runnable inputs linked to
  the authoritative Nickel defaults and validation below.

- [Persistence V1 specification](https://github.com/mveril/RustiQ/blob/main/docs/persistence-format-v1.md):
  the portable ZIP/ZIP64 `.rustiq` contract.
- [Calculation JSON schema](https://github.com/mveril/RustiQ/blob/main/schemas/calculation-output-v1.schema.json)
  and [batch JSON schema](https://github.com/mveril/RustiQ/blob/main/schemas/batch-output-v1.schema.json).
- [Post-HF campaign JSON schema](https://github.com/mveril/RustiQ/blob/main/schemas/post-scf-output-v1.schema.json).
- [Artifact inspection JSON schema](https://github.com/mveril/RustiQ/blob/main/schemas/artifact-inspection-v1.schema.json).
- [Artifact verification JSON schema](https://github.com/mveril/RustiQ/blob/main/schemas/artifact-verification-v1.schema.json).
- [Embedded Nickel schema](https://github.com/mveril/RustiQ/tree/main/crates/rustiq-input/src/nickel):
  input defaults and validation.
- [Rustdoc](../development/contributing.md): public Rust API reference.
- [CONTRIBUTING.md](https://github.com/mveril/RustiQ/blob/main/CONTRIBUTING.md):
  contribution requirements.
- [CITATION.cff](https://github.com/mveril/RustiQ/blob/main/CITATION.cff):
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
