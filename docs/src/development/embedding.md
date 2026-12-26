# Embedding RustiQ in a Rust application

RustiQ separates the `rustiq-chem` CLI from two reusable packages:
`rustiq-chem-core` (imported as `rustiq_core`) is the scientific engine;
`rustiq-chem-input` (imported as `rustiq_input`) parses or evaluates and validates
TOML and Nickel. The core `input` feature re-exports this crate as
`rustiq_core::input`. Nickel inputs must be trusted: imports can read files with
the process permissions. Core can be used without the input crate or Nickel. Enable core's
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

To parse input and apply it through core, enable its `input` feature:

```toml
[dependencies]
rustiq-chem-core = { path = "/path/to/RustiQ/crates/rustiq-core", features = ["input"] }
```

After beta 3 is published, use the matching crates.io versions:

```toml
[dependencies]
rustiq-chem-core = { version = "=0.1.0-beta.3", features = ["input"] }
```

For core without input parsing, omit the `input` feature. To validate or convert
runfiles without linking the scientific engine, depend on the input crate alone:

```toml
[dependencies]
rustiq-chem-input = { version = "=0.1.0-beta.3" }
```

Before publication, use the corresponding local path, `crates/rustiq-input`,
instead. The [standalone input example](https://github.com/mveril/RustiQ/blob/develop/crates/rustiq-input/examples/round_trip.rs)
parses TOML, inspects the resolved calculation, and exports Nickel. Run it from
this repository with `cargo run --locked -p rustiq-chem-input --example round_trip`.

Core has no default features. Enable `direct-scf` for conventional direct HF and
MP2, and `density-fitting` for stored DF-JK. Select an appropriate explicit
auxiliary basis for DF-JK; see [integral configuration](../user-guide/configuration.md).

## Run and configure a calculation

This example takes an XYZ geometry in ångströms and a basis JSON path for a
neutral singlet. XYZ does not convey coordinate units; the core defaults to
bohr, so set `MoleculeConfig::units` explicitly for these inputs. It prints
the electronic and total HF energies and the MP2 correlation energy in hartree.
Total HF includes nuclear repulsion; MP2 correlation is an additional correction.

```rust,ignore
{{#include ../../../crates/rustiq-core/examples/embedding.rs}}
```

Run it from the RustiQ repository root with the checked-in H₂ and STO-3G inputs.

```sh
cargo run --locked -p rustiq-chem-core --example embedding -- \
  samples/h2/molecule.xyz tests/data/sto-3g.json
```

For the checked-in H₂ geometry (0.74 Å) and STO-3G basis, the total conventional
HF energy is approximately `-1.116759307506` Eh and the MP2 correlation energy
is approximately `-0.013138073590` Eh. The
[public API regression](https://github.com/mveril/RustiQ/blob/develop/crates/rustiq-core/tests/public_api.rs)
checks the same energies with an absolute tolerance of `1e-10` Eh. See the
[first calculation](../getting-started/first-calculation.md) for interpretation.

For a standalone application, copy the [H₂ geometry](https://github.com/mveril/RustiQ/blob/develop/samples/h2/molecule.xyz)
and [STO-3G basis](https://github.com/mveril/RustiQ/blob/develop/tests/data/sto-3g.json)
to your project root as `molecule.xyz` and `sto-3g.json`. Put the example in
`src/main.rs` and run the following command from the project root.

```sh
cargo run -- molecule.xyz sto-3g.json
```

To resolve a conventional input, use the re-exported input crate and select a
single calculation:

```rust,ignore
let input: rustiq_core::input::Input = source.parse()?;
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

### Applying a density-fitted input

Enable the core's `input` and `density-fitting` features for fitted HF. If the
input also requests MP2, enable `direct-scf` as well: MP2 after DF-JK HF uses
conventional four-center integrals on demand, not density-fitted MP2. For a
DF-JK input,
`with_input(config)` sets the representation and requested auxiliary name, but
it does not attach an auxiliary basis file. Load the requested auxiliary basis
through your application's resource loader, just as for the orbital basis,
and attach it **after** applying the input. Otherwise `prepare()` reports
`MissingAuxiliaryBasis`.

The following fragment assumes `config` is a validated DF-JK configuration,
`geometry` and `basis` are the application-loaded orbital inputs, and
`auxiliary_file` is the loaded `BasisFile`. Confirm its normalized identity
and declared fitting role instead of silently substituting another basis:

```rust,ignore
use rustiq_core::{
    basis::{BasisId, DensityFittingBasis},
    calculation::CalculationBuilder,
};

let requested = config.integrals.auxiliary_basis.as_deref()
    .ok_or("missing auxiliary basis name")?;
let auxiliary = DensityFittingBasis::for_jk(&auxiliary_file)?;
if auxiliary.id() != &BasisId::new(requested.trim())? {
    return Err("auxiliary basis does not match the input".into());
}
let prepared = CalculationBuilder::new(&geometry, &basis)
    .with_input(config)?
    .with_density_fitting(auxiliary)
    .prepare()?;
```

`for_jk` rejects roles incompatible with JK fitting and explicitly permits a
custom file without a fitting role. For a catalog file with a declared JK role,
`DensityFittingBasis::from_file` can infer it. Matching the name and role does
not establish that the auxiliary basis is scientifically suitable; check its
coverage and source data. See [integral configuration](../user-guide/configuration.md).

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

### Cancel after a timeout

A time limit is another application policy. In a native application, one
scoped controller thread can wait for the calculation to complete or request
cancellation when the wait expires. There is no async runtime or external
dependency. The example uses `std::thread`, `std::sync::mpsc`, and a
`std::time::Duration` named `timeout`:

```rust,ignore
{{#include ../../../crates/rustiq-core/examples/cancel_on_timeout.rs:timeout}}
```

Run the [complete example](https://github.com/mveril/RustiQ/blob/develop/crates/rustiq-core/examples/cancel_on_timeout.rs)
with a timeout in milliseconds (default: 5000):

```sh
cargo run -p rustiq-chem-core --example cancel_on_timeout
cargo run -p rustiq-chem-core --example cancel_on_timeout -- 0
```

The small H₂ calculation normally finishes before the default timeout. A
zero-millisecond timeout demonstrates a cancellation request, though completion
can race with the controller. The first example above demonstrates deterministic
cancellation. `recv_timeout` lets the controller finish as soon as the calculation
returns, rather than always waiting for the full delay. Cancellation remains
cooperative: the deadline requests cancellation, not a hard interruption of an
individual operation.

The [detailed Rust API guide](contributing.md) explains lifecycle, events and
cancellation. Core and input tests exercise WebAssembly in Node and Chrome;
this is not a public JavaScript binding or browser application. Native-only
facilities and platform limits are described in [platforms](platforms.md).
Scientific results should be independently validated as described in the
[scientific scope](../scientific-scope.md).
