# Implement an SCF method: high-spin ROHF

This guide is for contributors who know the scientific equation but are new
to RustiQ. The shared driver is an in-tree implementation contract, not a
public plugin API. Start with the [architecture overview](contributing.md)
and [Hartree–Fock guide](../user-guide/hartree-fock.md#high-spin-rohf).
Work from a source checkout and run commands from its root.

## 1. Define the scientific state and reference

Start with the electron count and allowed multiplicity. For high-spin ROHF,
the two spin channels share the same spatial orbital matrix. The beta
occupied subspace is contained in the alpha occupied subspace. Closed,
open, and virtual orbitals form contiguous blocks.

In `crates/rustiq-core/src/scf/hf/reference.rs`, the sealed
`RestrictedOpenShell` implements `HfReference` with one shared matrix,
one orbital-energy vector and `Spin<usize>` occupations. These associated
types specify which data a reference may own, without duplicating buffers.
The `RohfMethod` marker distinguishes it from RHF and UHF. Here is the
actual reference implementation (not an independent example type):

```rust,ignore
{{#include ../../../crates/rustiq-core/src/scf/hf/reference.rs:rohf_reference}}
```

For a new method, choose the coefficient, energy and occupation layouts
first. A shared coefficient component (`T`) is generated once; use
`Spin<T>` only when the scientific reference needs separate components.
Register the method identity in configuration and validation; the sealed
trait is intentionally limited to the engine.

The model in `scf/hf/rohf.rs` owns the current orbital matrix, two densities,
the physical spin Fock information, the effective Fock and gradient. Build
both densities from their occupied prefixes. Evaluate electronic energy from
the ordinary spin trace; keep nuclear repulsion separate. Use the
[Roothaan effective Fock convention](https://pyscf.org/_modules/pyscf/scf/rohf.html):
closed–open coupling is the beta Fock, open–virtual coupling the alpha
Fock, and the other blocks the average. Select closed orbitals by effective
energy, then open orbitals by the alpha Fock expectation value.

## 2. Implement the driver contract

Read `scf/driver.rs` and the production `MeanFieldModel` implementation in
`scf/hf/rohf.rs`. Its five operations have distinct responsibilities:

| Operation | ROHF responsibility |
| --- | --- |
| `initialize_operator` | Build the initial determinant and physical operator. |
| `step` | Extrapolate the effective Fock with Pulay DIIS, diagonalize, then accept the density. |
| `canonical_density` | Check orbitals against the unextrapolated physical operator. |
| `density_change` | Compare the two spin-density matrices. |
| `accept_density` | Recompute Focks, trace energy and stationarity residual from the accepted state. |

The gradient is the effective Fock weighted by occupation differences in
the retained orthonormal space. Closed–virtual terms contain contributions
from both spin channels. DO NOT use an unconstrained UHF commutator
as a substitute for this constrained ROHF residual. DIIS reuses the Pulay
history and weights, not the UHF density damping policy. The production
ROHF code constructs the effective Fock and gradient here:

```rust,ignore
{{#include ../../../crates/rustiq-core/src/scf/hf/rohf.rs:rohf_effective_fock}}
```

`accept_density` first evaluates the physical spin Focks and trace energy,
then rotates these blocks into the shared orbital basis. The resulting
`gradient` and `effective` matrices are transformed back to the retained
orthonormal space before being stored. A new model must define its own
stationarity condition, not copy this ROHF-specific occupation formula.

Return a `ScfStep` with finite energy, residual norm, and an orbital/density
consistency flag. The shared `run_iterations_cancellable` owns the loop,
convergence threshold, canonical-density verification, iteration budget,
cancellation and event dispatch. Model operations receive the same token;
check it before expensive operations. The reusable DIIS adapter makes a
single production step short:

```rust,ignore
{{#include ../../../crates/rustiq-core/src/scf/hf/rohf.rs:rohf_step}}
```

`diagonalize` is method-specific: it selects occupations and constructs
candidate densities. `accept_density` evaluates the physical operator
again for the accepted determinant. The `run` method then delegates the
iteration loop to the same driver as RHF and UHF:

```rust,ignore
{{#include ../../../crates/rustiq-core/src/scf/hf/rohf.rs:rohf_driver}}
```

Do not copy the loop to add a method. Use its termination report when
constructing the method's final summary and timing information.

## 3. Expose a typed result and integrate the frontends

The `HfCalculation` runtime dispatch prepares common integrals, basis and
orthogonalization, then constructs the correct model. On completion,
`AnyHfSolution::from_state` moves owned reference-specific data into a
`ScfSolution` with an `HfMethodDescriptor`. The `RohfSolution` alias
specializes this typed solution. Convergence typestate prevents calling
post-SCF capabilities on an unconverged result. This actual match arm
shows how the model is converted into the public owned solution without
cloning the coefficient matrix or swapping in a different HF reference:

```rust,ignore
{{#include ../../../crates/rustiq-core/src/calculation/solution/any_hf_solution.rs:rohf_solution_dispatch}}
```

Notice the retained core Hamiltonian and optional stored AO ERIs:
the former is scientific input for the ROHF post-SCF adapter.

The public core builder is independent of CLI/Nickel. The example below
uses the actual API, with an in-memory geometry and local STO-3G basis
fixture. The input crate and CLI merely select the method.

```rust,ignore
{{#include ../../../crates/rustiq-core/examples/rohf.rs:rohf}}
```

Run it with:

```sh
cargo run -p rustiq-chem-core --no-default-features --example rohf
```

The example verifies the same OH reference as the native regression: HF
total energy approximately `-74.361562` Hartree, five alpha and four beta
occupied orbitals. This comparison does not establish universal stability.

A production method must also extend TOML/Nickel validation, JSON output,
reference-specific bundle serialization and restoration. Define occupations
and payload shape explicitly rather than mapping an unfamiliar reference
to RHF/UHF. Unsupported exporters and post-SCF capabilities should return
typed errors. See [portable bundles](../user-guide/portable-bundles.md).

## 4. Validate the implementation

For a new built-in method, review these integration boundaries in order:

- Scientific reference identity, orbital layout and configuration validation.
- Common setup/backend dispatch, then a model implementing the shared driver.
- Typed converged/unconverged solution, summary, errors and event semantics.
- Post-SCF capability admission, serialization/restore, TOML/Nickel and CLI/JSON.
- Independent scientific fixtures, negative cases, portability and regression tests.

The excerpts above come from the production implementation and are included
from source so that the manual changes with it. They are contextual excerpts,
not separate runnable programs; the complete offline executable above exercises
the finished public integration.

Run the tests and independent comparisons separately:

```sh
cargo test -p rustiq-chem-core --no-default-features --lib rohf
uv run --locked pytest tools/reference/test_rohf.py
```

Check energy, alpha/beta populations, overlap orthonormality, nested
occupied projectors, and physical stationarity. Compare projectors rather
than individual coefficients: arbitrary phases and rotations inside
degenerate occupied subspaces do not change the determinant. Check the
closed-shell limit, invalid electron counts, iteration exhaustion and
cancellation. Use the same portable unit test attribute as existing core
tests so Node and Chromium execute the numerical path. Run ordinary
RHF/UHF references as regression checks.

Next: [implement a post-SCF method](implement-post-scf-method.md).
