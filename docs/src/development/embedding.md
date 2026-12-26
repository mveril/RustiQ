# Embedding RustiQ in a Rust application

RustiQ separates the `rustiq-chem` CLI from two reusable packages:
`rustiq-chem-core` (imported as `rustiq_core`) is the scientific engine;
`rustiq-chem-input` (imported as `rustiq_input`) parses or evaluates and validates TOML
and Nickel. Nickel inputs must be trusted: imports can read files with the process
permissions. Core can be used without the input crate or Nickel. Enable core's
`input` feature to apply a validated input to a calculation builder. The CLI
owns terminal presentation and input-resource handling.

## Add dependencies

The beta 3 development checkout uses `0.1.0-beta.3.dev` for all three packages.
For an external project while developing against this checkout, substitute its
absolute path in the manifest:

```toml
[dependencies]
rustiq-chem-core = { path = "/path/to/RustiQ/crates/rustiq-core" }
```

To parse input and apply it through core, use matching packages from the same
checkout:

```toml
[dependencies]
rustiq-chem-core = { path = "/path/to/RustiQ/crates/rustiq-core", features = ["input"] }
rustiq-chem-input = { path = "/path/to/RustiQ/crates/rustiq-input" }
```

After beta 3 is published, use the matching published package versions instead.
These paths are examples, not a promise that a release has been published.
Core has no default features. Enable `direct-scf` for conventional direct HF and
MP2, and `density-fitting` for stored DF-JK. Select an appropriate explicit
auxiliary basis for DF-JK; see [integral configuration](../user-guide/configuration.md).

## Run and configure a calculation

The checked-in [HF and MP2 example](https://github.com/mveril/RustiQ/blob/develop/crates/rustiq-core/examples/hf_calculation.rs)
loads the H₂ geometry and STO-3G basis, builds a calculation, calls `prepare`
and `execute`, and prints electronic HF and MP2 correlation energies in
hartree. This example uses a `common` helper for its checked-in fixtures; copy
that helper from the examples directory or supply your own `Geometry` and
`BasisFile`:

```rust,ignore
{{#include ../../../crates/rustiq-core/examples/hf_calculation.rs}}
```

From a repository checkout run:

```sh
cargo run -p rustiq-chem-core --example hf_calculation
```

To resolve an input, parse it using the standalone input crate and select a
single calculation:

```rust,ignore
let input: rustiq_input::Input = source.parse()?;
let config = input.single_calculation()?;
let builder = rustiq_core::calculation::CalculationBuilder::new(&geometry, &basis)
    .with_input(config)?;
let prepared = builder.prepare()?;
```

The application supplies `source`, `geometry` and `basis`. `with_input` applies
validated scientific options; it does not load geometry or basis data, resolve
resource paths, choose a cache policy or execute the calculation. The runnable
[parse_input example](https://github.com/mveril/RustiQ/blob/develop/crates/rustiq-core/examples/parse_input.rs)
provides these resources from checked-in fixtures:

```sh
cargo run -p rustiq-chem-core --features input --example parse_input
```

## Integrating with an application UI

[Molchanica's RustiQ adapter](https://github.com/David-OConnor/molchanica/blob/9c2f94247ad7a6058227aa8b1b39c06abfaf0bbe/src/quantum_chem/rustiq.rs)
by David O'Connor provided practical inspiration for this guide. It illustrates
an in-process application workflow: collect settings and geometry,
resolve runfile-relative paths in the application, load basis data, execute the
scientific calculation, and present results and progress in the UI. Its adapter
at that revision uses its own runfile parser and beta 2 APIs. It is an example
of integration needs, not a validation of beta 3 or a drop-in beta 3 example.

For a new integration, the input crate provides shared TOML/Nickel parsing and
validation instead of maintaining a separate runfile schema. The application
still owns path resolution, geometry and basis acquisition, output storage and
presentation. Configure the requested integral strategy and memory budget for
the available resources; the beta 3 direct and DF-JK features can help with
larger systems when enabled and appropriately configured. A GUI should execute
the calculation away from its UI thread and forward event data through its own
messaging mechanism. Manage the calculation's lifetime and return success,
cancellation and errors to the UI explicitly.

## Progress and cancellation

Create a `CancellationTokenSource` in the controller, pass its token and an
event callback to `ExecutionContext`, and execute the calculation with that
context. Events are delivered synchronously on the calling thread and their
borrowed data lasts only during the callback; keep UI and reporting in the
application. A controller can request cancellation through the source;
cancellation is cooperative at engine checkpoints, not immediate interruption.
Check `CalculationExecutionError::is_cancelled()` before handling other errors.
Use the token-based mechanism for beta 3 cooperative cancellation instead of
unwinding a progress callback, as the older adapter did.
The runnable [cancellation example](https://github.com/mveril/RustiQ/blob/develop/crates/rustiq-core/examples/cancel_calculation.rs)
shows a controller thread, an SCF iteration observer and typed cancellation.
The following pattern assumes an existing `calculation` and a controller that
retains `source` and can call `source.cancel()`:

```rust,ignore
use rustiq_core::prelude::*;

let source = CancellationTokenSource::new();
let result = calculation.execute_with_context(
    ExecutionContext::builder()
        .with_token(source.token())
        .with_event(|event| {
            if let CalculationEvent::ScfIteration(iteration) = event {
                // Send iteration information to the application here.
                let _ = iteration;
            }
        })
        .build(),
);
match result {
    Err(error) if error.is_cancelled() => println!("Cancelled"),
    Err(error) => return Err(error.into()),
    Ok(result) => { let _ = result; }
}
```

Run the complete example from a checkout:

```sh
cargo run -p rustiq-chem-core --example cancel_calculation
```

The [detailed Rust API guide](contributing.md) explains lifecycle, events and
cancellation. Core and input tests exercise WebAssembly in Node and Chrome;
this is not a public JavaScript binding or browser application. Native-only
facilities and platform limits are described in [platforms](platforms.md).
Scientific results should be independently validated as described in the
[scientific scope](../scientific-scope.md).
