# RustiQ shared molecular and configuration types

This crate is an internal dependency of `rustiq-chem-core` and
`rustiq-chem-input`. It owns the shared molecular model, electronic-state
validation, XYZ geometry parsing, and common configuration values. It does
not depend on Nickel or the electronic-structure engine.

Use the type re-exports from the core and input crates in applications.
