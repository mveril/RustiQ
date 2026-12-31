# The shared SCF driver

A self-consistent field (SCF) model builds a density from its orbitals and
occupations, then builds an operator from that density. A self-consistent
solution reproduces its density when the orbitals are regenerated. The
[RustiQ architecture overview](contributing.md#architecture-and-calculation-lifecycle)
shows where this loop fits in a calculation. PySCF's developer guide provides
another example of a shared loop driven by method-specific operations.
[PySCF SCF developer guide](https://pyscf.org/contributor/scf_developer.html)

## The model contract

This internal trait lives in `crates/rustiq-core/src/scf/driver.rs`.
Read `Density` as the model's representation of a density. For ROHF it
contains an alpha matrix and a beta matrix. Each fallible operation
receives the calculation's cancellation token.

```rust,ignore
{{#include ../../../crates/rustiq-core/src/scf/driver.rs:mean_field_model}}
```

`step` updates the accepted physical state and returns a `ScfStep`
containing its electronic energy, residual norm and orbital–density
consistency flag. The model controls the trial operator, eigensolver
and occupations. The driver validates the metrics, publishes progress
and owns the convergence tests and iteration budget. A model can
[accelerate its next trial operator with DIIS](scf-diis.md).

## Regular updates and canonical verification

The colors identify the driver (blue) and model implementation (green).

```mermaid
flowchart TD
    Start["Initialize the model on the first iteration"] --> Step["Call step to update the physical state"]
    Step --> Check{"Energy change, residual and consistency pass?"}
    Check -->|No| Budget{"Regular update budget available?"}
    Budget -->|Yes| Step
    Budget -->|No| Unconverged["Return unconverged"]
    Check -->|Yes| Trial["Build the canonical candidate density"]
    Trial --> Verify{"Density distance and physical metrics pass?"}
    Verify -->|Yes| Done["Return converged"]
    Verify -->|No| Remaining{"Rebuild budget available?"}
    Remaining -->|No| Error["Return finalization error"]
    Remaining -->|Yes| Accept["Accept density and rebuild the physical state"]
    Accept --> Trial
    classDef driver fill:#dbeafe,stroke:#1d4ed8,color:#111827
    classDef model fill:#dcfce7,stroke:#15803d,color:#111827
    class Start,Check,Budget,Unconverged,Verify,Done,Remaining,Error driver
    class Step,Trial,Accept model
```

The first reported energy change uses a zero baseline. Subsequent
updates compare with the previous reported electronic energy.
Both the energy change and residual norm must fall below the
configured threshold, and the model must report orbital–density
consistency before the driver checks canonicalization.

`canonical_density` can update trial orbitals and occupations while
retaining the accepted density, physical operator and metrics.
`density_change` measures the distance between the candidate and the
accepted density. Verification can succeed at the iteration limit
because it consumes no update. If verification fails,
`accept_density` rebuilds from the candidate and consumes one update.
The driver checks the rebuilt metrics and density distance again in
the finalization loop.

The [ROHF walkthrough](implement-scf-method.md#trace-one-update-before-enabling-diis)
shows how the core Hamiltonian and zero guesses enter this loop.
