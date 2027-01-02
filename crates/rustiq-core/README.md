# RustiQ Core

RustiQ Core is the reusable scientific library behind [RustiQ](https://github.com/mveril/RustiQ).
It explores how Rust's strong typing, memory safety, and modularity can support
quantum chemistry software, alongside numerical validation and performance.

The library provides molecular and basis data, scientific configuration,
calculation execution, and persistence. The optional `input` feature exposes
runfile parsing through `rustiq_core::input`; terminal output stays
with the application. The Cargo package is `rustiq-chem-core`;
its Rust import name is `rustiq_core`.

From beta 4, the molecular model and common configuration types are shared
with the input crate through `rustiq-chem-types`. Use the existing
`rustiq_core::molecules` and `rustiq_core::config` imports as before.
The core enables the shared crate's optional `rayon` feature, preserving
parallel iteration over owned geometry atoms.

RustiQ is experimental. Independently validate results against established
quantum chemistry packages before using them for research conclusions.

- [API documentation](https://docs.rs/rustiq-chem-core)
- [RustiQ manual](https://mveril.github.io/RustiQ/)
- [Source, examples, and scientific validation](https://github.com/mveril/RustiQ)

RustiQ-authored source is licensed under MIT OR Apache-2.0. See the
[distribution terms](https://github.com/mveril/RustiQ/blob/main/DISTRIBUTION.md)
for third-party licensing information.

Enable the optional `input` feature to build a calculation from resolved
runfile settings. Run `cargo run -p rustiq-chem-core --features input --example
parse_input` from the workspace root. The example uses geometry and basis
fixtures included in the core package and prepares a calculation without
executing it. Use `CalculationBuilder::with_input(&record)` (or the mutable
`input` setter) to apply a validated resolved record in one step. The host still loads
the geometry and basis and controls the cache and execution.
