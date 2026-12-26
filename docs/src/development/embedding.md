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

After beta 3 is published, use the matching crates.io versions:

```toml
[dependencies]
rustiq-chem-core = { version = "=0.1.0-beta.3", features = ["input"] }
rustiq-chem-input = "=0.1.0-beta.3"
```

For core-only use, omit the `input` feature and the `rustiq-chem-input` dependency.
Core has no default features. Enable `direct-scf` for conventional direct HF and
MP2, and `density-fitting` for stored DF-JK. Select an appropriate explicit
auxiliary basis for DF-JK; see [integral configuration](../user-guide/configuration.md).

## Run and configure a calculation

For a standalone application, copy the [H₂ geometry](https://github.com/mveril/RustiQ/blob/develop/samples/h2/molecule.xyz)
and [STO-3G basis](https://github.com/mveril/RustiQ/blob/develop/tests/data/sto-3g.json)
to your project root as `molecule.xyz` and `sto-3g.json`. Put this code in
`src/main.rs` and run `cargo run` from the project root. It prints the
electronic HF energy and MP2 correlation energy in hartree.

```rust,ignore
use std::fs::File;

use rustiq_core::{
    basis::BasisFile,
    calculation::{CalculationBuilder, CalculationExecution},
    config::Mp2Config,
    molecules::Geometry,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let geometry = Geometry::from_file(File::open("molecule.xyz")?)?;
    let basis = BasisFile::from_reader(File::open("sto-3g.json")?)?;
    let prepared = CalculationBuilder::new(&geometry, &basis)
        .with_mp2(Mp2Config::default())
        .prepare()?;
    let result = prepared.execute()?;

    println!(
        "Electronic HF energy: {:.12} Eh",
        result.hf.summary().scf.electronic_energy
    );
    if let Some(mp2) = result.mp2 {
        println!("MP2 correlation energy: {:.12} Eh", mp2.correlation_energy);
    }
    Ok(())
}
```

To run the equivalent [checked-in example](https://github.com/mveril/RustiQ/blob/develop/crates/rustiq-core/examples/hf_calculation.rs)
with the repository fixtures, use this command from the RustiQ checkout:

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
is an example of a GUI that runs RustiQ in-process. At the linked revision,
Molchanica uses RustiQ beta 2 and its own TOML runfile parser. The application
collects settings and geometry, resolves runfile-relative geometry paths, loads
basis data, and presents progress and results in the UI.

Moving the adapter to beta 3 requires adapting it to the new APIs. The shared
input crate can parse and validate RustiQ runfiles, and `ExecutionContext` can
carry progress events and a cancellation token. Molchanica would still own path
resolution, geometry and basis acquisition, output storage and presentation.
The beta 3 workflow in Molchanica has yet to be verified.

Configure the requested integral strategy and memory budget for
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
Molchanica's beta 2 adapter used stack unwinding to cancel from preparation and
HF progress callbacks. When adapting to beta 3, use the cancellation token.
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
