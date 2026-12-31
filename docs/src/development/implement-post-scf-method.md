# Implement a post-SCF method: MP2 and ROHF-MBPT(2)

A post-SCF method consumes an existing reference, rather than changing the
SCF convergence loop. Read [implement an SCF method](implement-scf-method.md)
and the [MP2 user guide](../user-guide/mp2.md) first.

## 1. Identify the capability and scientific data

The reference must be converged. `HfSolution<Restricted, Converged>`,
`HfSolution<Unrestricted, Converged>` and
`HfSolution<RestrictedOpenShell, Converged>` have different orbital layouts.
The public `Mp2Calculation` trait is an explicit capability with a typed
configuration, result and execution error. An external implementation may
implement this public capability; it is not an extension point for the
internal SCF driver or automatic CLI registration.

RHF and UHF use their canonical spin orbital energies and occupied/virtual
subspaces. The high-spin ROHF MBPT(2) partition in `mp2/rohf.rs` instead
reconstructs the physical alpha and beta Focks from the reference density
and the stored conventional integrals. Diagonalize each spin's frozen,
active occupied and virtual blocks separately, retaining the selected
frozen subspace. The correction contains both singles (nonzero
occupied–virtual Fock couplings) and doubles. The doubles reuse the UHF
blocked contraction. See the [Psi4 method documentation](https://psi4.github.io/psi4docs/master/dfmp2.html)
for the partition; do not identify it with every restricted open-shell
MP2 formulation.

## 2. Implement and guard the numerical kernel

Use the smallest reference-specific adapter and reuse the validated kernel.
The ROHF adapter checks the frozen count against the closed orbital count,
the memory budget before preparing semicanonical matrices, and numerical
denominators. It also checks the token before each major phase, including
the orbital rotations and singles loop. The memory planner in `mp2/blocked.rs`
limits the contraction workspace, not total process RSS. The retained
semicanonical coefficient matrices and energy vectors for both spins count
against the overall budget; the blocked planner receives the remaining bytes. Resident input
matrices and AO ERIs, allocator overhead and temporary solver buffers
need separate consideration. Never silently substitute an approximation
or another reference when a capability is unavailable. The production
adapter below shows where it reuses the blocked UHF contraction instead of
implementing another integral transformation:

```rust,ignore
{{#include ../../../crates/rustiq-core/src/mp2/rohf.rs:rohf_mbpt2_contraction}}
```

`semicanonicalize` is specific to the ROHF perturbation partition; `input`
borrows the resulting coefficients and energies. The common doubles kernel
receives two spin inputs, the same source, the remaining memory budget and the cancellation
token. Singles are added exactly once, and the final finite-value check
rejects numerical failure.

The method implementation in `calculation/solution/hf_solution.rs` is
only available on converged ROHF. It rejects direct and density-fitted
reference backends for this particular post-SCF implementation. Its
`mp2_with_context` sends plan and completion events, observes cancellation
and preserves HF in a calculation execution error if the correction fails.
The actual capability implementation is:

```rust,ignore
{{#include ../../../crates/rustiq-core/src/calculation/solution/hf_solution.rs:rohf_mp2_capability}}
```

Implement this pattern on the appropriate converged solution type: split
the execution context, route memory-plan reports into events, propagate
the typed error, and emit the completion event only after success. The
private `mp2_with_report` validates the backend and resolves the memory
budget, calls the numerical adapter, and attaches the existing reference
to an execution error using `finish_mp2`. No front-end rendering belongs
inside the numerical kernel.

## 3. Use the independent capability

After obtaining the typed solution in the [SCF example](implement-scf-method.md),
evaluate the correction without rerunning HF:

```rust,ignore
{{#include ../../../crates/rustiq-core/examples/rohf.rs:mbpt2}}
```

Run the complete offline executable from the source checkout:

```sh
cargo run -p rustiq-chem-core --no-default-features --example rohf
```

The OH correlation energy rounds to `-0.016576` Hartree. The correction is
added to the electronic energy; add nuclear repulsion once to report
the total molecular energy. The independent script reports singles and
doubles separately, which makes the perturbation convention inspectable:

```sh
uv run --locked python tools/reference/rohf_mbpt2.py
uv run --locked pytest tools/reference/test_rohf.py
```

When integrating a built-in post-SCF method, also update the calculation
dispatcher, JSON result, batch and saved-reference execution, and the
portable format if new scientific information is required. A restored
ROHF solution retains its shared orbitals; compatible stored AO ERIs must
be available to evaluate MBPT(2), and the code reconstructs the physical
Focks rather than using effective ROHF orbital energies as spin eigenvalues.

Validate the frozen-core convention, insufficient memory, cancellation,
near-zero denominators, unsupported references, and a persisted
reference. An MP2 energy comparison alone cannot establish that the
orbital partition or method is suitable for the chemical system.

Back: [implement an SCF method](implement-scf-method.md).
