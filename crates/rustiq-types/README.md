# RustiQ shared molecular and configuration types

This crate is an internal dependency of `rustiq-chem-core` and
`rustiq-chem-input`. It owns the shared molecular model, electronic-state
validation, XYZ geometry parsing, and common configuration values. It does
not depend on Nickel or the electronic-structure engine.

Use the type re-exports from the core and input crates in applications.
They refer to the same Rust types, not separate representations.

## Cargo features

No features are enabled by default.

- `rayon`: enables `IntoParallelIterator` for owned `Geometry`, consuming
  its atoms in parallel. The scientific core enables this feature, while
  the standalone input crate does not request it.

XYZ parsing, molecular validation, coordinate transformations and nuclear
repulsion do not require Rayon. Cargo can unify the feature when both
libraries are used in the same dependency graph.

## Verification

From the repository root:

```sh
cargo test --locked -p rustiq-chem-types --no-default-features
cargo test --locked -p rustiq-chem-types --features rayon
```

See the [RustiQ manual](https://mveril.github.io/RustiQ/) and the
[API documentation](https://docs.rs/rustiq-chem-types).
