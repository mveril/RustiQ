# Implement an SCF method: high-spin ROHF

RustiQ’s high-spin restricted open-shell Hartree–Fock (ROHF) uses one set of spatial orbitals to
describe a high-spin determinant with paired and unpaired electrons. Adding it
to RustiQ meant defining a new orbital update and a new solution profile while
keeping the existing self-consistent field (SCF) driver. Read the
[calculation lifecycle](contributing.md#architecture-and-calculation-lifecycle)
for the role of SCF in a calculation. The [high-spin ROHF user guide](../user-guide/hartree-fock.md#high-spin-rohf)
shows how to request the method.

## Choose a path through this chapter

This chapter is for contributors implementing a mean-field method in RustiQ.
It assumes familiarity with Hartree–Fock densities and basic Rust traits; it
explains the ROHF choices as they arise. You do not need to be an expert in
both fields to use it:

- To run a calculation or choose a reference, start with the
  [Hartree–Fock user guide](../user-guide/hartree-fock.md). This chapter is
  not required to use ROHF.
- If you know the chemistry, begin with the trait contract below, then follow
  the scientific state and checkpoints. The integration sections identify
  the Rust interfaces and tests.
- If you know Rust, begin with the trait contract and the update trace. The
  [Hartree–Fock guide](../user-guide/hartree-fock.md) introduces orbitals,
  occupations, and the references used here; the equations below explain
  how ROHF supplies the model state.
- If you are learning to implement SCF, work through the checkpoints in
  order: build a density and energy, check the orbital residual, converge
  without DIIS, compare an independent reference, and then connect consumers.

The general route is configuration → prepared inputs → method model and
shared SCF driver → typed solution → reports and other consumers. The driver
owns iteration and convergence accounting; the model owns the scientific
state and defines how it changes. The scientific equations and block choices
below are the ROHF example, not requirements for every possible SCF method.

## The model contract at a glance

The driver calls this internal trait; it is not a public extension API. This
is the actual declaration from the source, including its associated types and
method signatures:

```rust,ignore
{{#include ../../../crates/rustiq-core/src/scf/driver.rs:mean_field_model}}
```

A *density* describes the occupied electronic state; an *operator* is the
matrix the model diagonalizes to propose new orbitals. A *residual* measures
the method's departure from its stationarity condition. The model defines
these quantities and keeps the accepted density, physical operator, energy,
and residual consistent. The driver initializes the model, requests steps,
checks their metrics, and verifies a candidate converged state. The model
must return finite electronic energies and finite nonnegative residual norms;
the driver checks these values. Nuclear repulsion is added later when the HF
result is assembled.

In the declaration, `pub(super)` limits visibility to the parent module;
`Self::Density` and `Self::Error` name the implementation's associated types.
`&mut self` allows a hook to change model state, while `&self` only borrows it.
The cancellation token lets expensive work stop when requested.

The following walkthrough explains how to implement each hook. The order is
useful for building the model; the driver call sequence is shown in the
[update trace](#trace-one-update-before-enabling-diis).

## A method-specific update in Rust

ROHF's update coordinates the scientific work in one method. It picks a trial operator, fills
shared orbitals through diagonalization and rebuilds the physical state.
The method-specific equations live in `diagonalize` and `accept_density`.
The [shared SCF driver](scf-driver.md) supplies iteration counting,
convergence tests, progress reporting and canonical verification.

```rust,ignore
{{#include ../../../crates/rustiq-core/src/scf/hf/rohf.rs:rohf_step}}
```

For the first numerical test, leave DIIS disabled. The update then takes
the current effective operator, diagonalizes it and accepts the resulting
density. Once that test passes, the [DIIS adapter](scf-diis.md) can supply an
extrapolated operator through the same update path.

## Plan the first implementation

You should be able to build a Hartree–Fock density from occupied orbital
columns, read a symmetric eigensystem and implement a Rust trait with an
associated type. The [Hartree–Fock user guide](../user-guide/hartree-fock.md)
introduces the references and [the calculation lifecycle](contributing.md#architecture-and-calculation-lifecycle)
shows where the core owns prepared inputs and results.

| Reference | Spatial orbital coefficients | Occupation rule |
| --- | --- | --- |
| RHF | One shared matrix | Both spins occupy the same columns |
| UHF | Separate alpha and beta matrices | Each spin fills its own columns |
| High-spin ROHF | One shared matrix | Both spins fill the closed columns, then alpha fills the open columns |


Assume you already have AO integrals and a real, finite-basis mean-field
model. Write down its admissible occupations, independent orbital variables,
density representation, energy functional, and stationarity condition.
Decide which cases the first implementation will accept and which ones
preparation must reject. For ROHF, the independent variables are rotations
of one shared set of spatial orbitals. Its densities and physical Focks
still come in spin pairs.

Build the scientific model first. Start with the core Hamiltonian guess,
one supported Fock backend, and acceleration disabled. Make a tiny test
call the model with prepared inputs before wiring in the CLI. Keep
the configuration, result layout, and consumer changes for the point
when the model can produce a converged reference through the core builder.

### Choose two checkpoints

Start with the hydrogen molecular cation in STO-3G. Use the checked-in
`samples/h2/molecule.xyz` geometry (0.740 Å separation), charge +1 and
multiplicity 2. Expect one alpha electron and zero beta electrons. For
that one-electron density, the Coulomb and exchange matrices have equal
expectation values in the occupied orbital. The converged electronic
energy for the lowest orbital therefore equals the lowest eigenvalue of
the projected core Hamiltonian. For comparison with the molecular test,
add nuclear repulsion to obtain the total HF energy.

| Geometry | Charge and multiplicity | Alpha and beta counts | Reference total (hartree) | Absolute tolerance (hartree) |
| --- | --- | --- | --- | --- |
| `samples/h2/molecule.xyz` | +1, 2 | 1, 0 | −0.538205448345 | 1e-8 |
| `samples/oh/oh.xyz` (0.970 Å) | 0, 2 | 5, 4 | −74.361561957933 | 5e-8 |

Both use the checked-in STO-3G fixture. OH exercises closed–open,
closed–virtual and open–virtual rotations together. Try it without
acceleration first, then use the existing core tests below to check the
public builder and repeat OH with DIIS enabled.

## Resolve the method and prepare the shared inputs

Start in `crates/rustiq-core/src/config/hf.rs`. Add the user-facing choice to
`HfMethod` and the executable choice to `ResolvedHfMethod`. ROHF is an explicit
selection. `Auto` still chooses RHF for a closed-shell singlet and UHF otherwise.
The molecule supplies validated charge and multiplicity, from which
`alpha_beta_occupied_orbitals` derives the spin populations. For \\(N_e\\)
electrons and multiplicity \\(M=2S+1\\), where \\(S\\) is the spin quantum
number, the high-spin determinant has
\\(N_\\alpha=(N_e+M-1)/2\\) and \\(N_\\beta=(N_e-M+1)/2\\).
The \\(M-1\\) singly occupied orbitals all carry alpha spin.

Follow `HfCalculation::new_with_progress_and_cache` in `calculation.rs`.
It resolves the method and tells `prepare_configured_scf_setup` how many
orbital directions must survive overlap orthogonalization. For ROHF that
number is the larger spin population, since both spins use the same orbitals.
The setup produces the one-electron integrals, the orthogonalizer for the
retained space, and the configured Fock backend. The dispatch arm passes this
`PreparedScfSetup` to `scf::hf::rohf::Model::new` and maps a guess failure to a setup
error with the input location.

The public builder converts the configured geometry units during
preparation. When calling the low-level routines directly in a model
test, construct the validated molecule with its source units and call
`molecule.convert_to(Units::Bohr)` before building the basis or computing
integrals and nuclear repulsion. Parsing an XYZ into a `Geometry` alone
does not convert the coordinates. See the [geometry guide](../user-guide/geometry.md)
for the unit convention. For H₂⁺, a quick check is that the 0.740 Å
separation becomes approximately 1.3984 bohr.


## Define the scientific state and the orbital update

In `scf/hf/rohf.rs`, the model works with real orbitals. Let \\(S_\\mathrm{AO}\\)
be the atomic-orbital (AO) overlap matrix and \\(X\\) the orthogonalizer, with
\\(X^\\mathsf{T} S_\\mathrm{AO} X=I\\). The matrix \\(X\\) can be rectangular
when setup discards nearly dependent directions. For \\(n_\\mathrm{AO}\\)
AO functions and retained rank \\(r\\), \\(X\\) and \\(C\\) have shape
\\(n_\\mathrm{AO}\\times r\\). The AO densities and physical Focks are
\\(n_\\mathrm{AO}\\times n_\\mathrm{AO}\\), and the operators used in the
symmetric eigensolver and DIIS are \\(r\\times r\\). Diagonalize the effective
operator in this retained orthonormal space and let \\(U\\) contain its
eigenvectors in ascending eigenvalue order. The AO coefficients are
\\(C=XU\\), so \\(C^\\mathsf{T} S_\\mathrm{AO} C=I\\).
For each spin \\(\\sigma\\), take the first \\(N_\\sigma\\) columns of \\(C\\)
as \\(C_\\sigma\\) and form \\(P_\\sigma=C_\\sigma C_\\sigma^\\mathsf{T}\\).
Then \\(\\operatorname{tr}(P_\\sigma S_\\mathrm{AO})=N_\\sigma\\).
Both spins occupy the closed orbitals. Alpha electrons also occupy the open
orbitals, and the virtual orbitals are empty. The following excerpt from `Model::diagonalize` builds
both densities from one coefficient matrix.

```rust,ignore
let coefficients = &self.x * &self.orbitals;
Ok(self.occupations.map(|n| {
    let occupied = coefficients.columns(0, n);
    occupied * occupied.transpose()
}))
```

In `accept_density`, call `FockBackend::spin_resolved` with the new AO densities
to obtain the physical spin Fock matrices \\(F_\\alpha\\) and \\(F_\\beta\\).
With real AO functions and electron-repulsion integrals in chemists'
notation, define the Coulomb and exchange contractions of an AO density
\\(P\\) as follows.

\\[
\\begin{aligned}
J[P]&#95;{\\mu\\nu}&=\\sum_{\\lambda\\kappa}P_{\\lambda\\kappa}
 (\\mu\\nu|\\lambda\\kappa),\\\\
K[P]&#95;{\\mu\\nu}&=\\sum_{\\lambda\\kappa}P_{\\lambda\\kappa}
 (\\mu\\lambda|\\nu\\kappa),\\\\
F_\\sigma&=H+J[P_\\alpha+P_\\beta]-K[P_\\sigma].
\\end{aligned}
\\]

The spin densities count one electron per occupied spin orbital. Both
spins contribute to Coulomb, and each spin exchanges only with itself.
Here \\(H\\) contains kinetic energy and nuclear attraction. Reuse the
backend for these contractions when the new method needs the same operator.

Use them with the core Hamiltonian \\(H\\) to compute the electronic energy
in hartree. Add nuclear repulsion separately to obtain the total HF energy.
A method with a different functional must supply its own energy expression
and account for double counting according to that functional.

\\[
E_\\mathrm{elec} = \\tfrac12\\sum_{\\sigma\\in\\{\\alpha,\\beta\\}}
\\operatorname{tr}\\!\\left[P_\\sigma(H+F_\\sigma)\\right].
\\]

Transform each spin Fock to the current molecular orbital (MO) basis with
\\(C^\\mathsf{T} F_\\sigma C\\). Combine the resulting blocks into a single
symmetric effective operator \\(F_\\mathrm{eff}\\) using the table below.
For this block construction, see PySCF's implementation of the Roothaan effective Fock.
[PySCF ROHF source](https://pyscf.org/_modules/pyscf/scf/rohf.html#get_roothaan_fock)

| MO block | Spin Fock contribution |
| --- | --- |
| Closed–open | Beta |
| Open–virtual | Alpha |
| Closed–virtual and all blocks within a subspace | Average of alpha and beta |

The stationarity condition constrains rotations between differently occupied
subspaces. The block table is a particular Roothaan effective-operator
construction that represents those conditions; the within-subspace average
is a choice, not an additional stationarity equation. Effective orbital eigenvalues depend
on this convention; they are not uniquely defined by ROHF stationarity alone.
See [Tsuchimochi and Scuseria](https://doi.org/10.1063/1.3503173) for the
ambiguity of ROHF orbital energies. RustiQ fills the closed block using the lowest effective eigenvalues.
After the first physical alpha Fock is available, it selects open orbitals
from the remaining candidates by their alpha Fock expectation values.
Effective eigenvalues break ties and order orbitals within each block.
The occupation-weighted residual measures stationarity across these blocks.
The linked PySCF source supports the block construction;
it should not be read as a claim that every orbital-selection detail is
identical.

To derive the interspace blocks, rotate the shared orbitals
\\(C\\mapsto C\\exp(tA)\\) with real antisymmetric \\(A\\). For a diagonal
spin occupation matrix \\(D_\\sigma\\) with entries 0 or 1, the first-order
AO density change is \\(C[A,D_\\sigma]C^\\mathsf{T}\\), where
\\([A,D]=AD-DA\\). The first derivative of the electronic energy is
the sum of the contractions of these density changes with their physical
spin Focks. For example, a closed orbital has occupations \\((1,1)\\) and an open
orbital has \\((1,0)\\): their alpha occupations agree, so their rotation
changes only the beta density to first order.
In an open–virtual rotation only alpha occupation changes. In a
closed–virtual rotation both change, so the two Fock elements add.
The effective operator divides this sum by the total occupation
difference for each interspace pair. Within a subspace the derivative
vanishes, and the spin average there is a choice of effective operator.
With the rotation convention above and the residual \\(G\\) defined below,
the directional derivative is \\(-2\\sum_{i<j}G_{ij}A_{ij}\\).

With occupations \\(n_i\\) equal to 2, 1, or 0, the model uses the orbital
rotation residual \\(G_{ij}=(n_i-n_j)(F_\\mathrm{eff})_{ij}\\). In a
closed–virtual block the difference of two turns the spin average into the
spin sum. Blocks within an occupation subspace vanish. The full commutator
matrix is antisymmetric. Its Frobenius norm, the square root of the sum of
squared entries, includes both triangular halves.

This excerpt from `Model::accept_density` shows how the occupation sum
selects the spin Fock block and how the occupation difference weights the
residual. The final two assignments express both matrices in the same fixed
orthonormal basis for comparison and extrapolation across iterations.

Here `self.orbitals` is the current eigenvector matrix in the retained
orthonormal basis. To express the MO effective operator in the fixed
basis, multiply it on the left by that eigenvector matrix and on the
right by its transpose. Apply the same transformation to the residual.
Its Frobenius norm is invariant under this orthogonal transformation.
DIIS uses the residual matrices themselves, so the history needs that
common basis. The next diagonalization replaces the eigenvector matrix.

```mermaid
flowchart LR
    AO["Physical alpha and beta Focks in the AO basis"] --> Rotate["Transform both Focks to the current MO basis"]
    Rotate --> Blocks["Build the effective Fock and occupation-weighted residual"]
    Blocks --> Fixed["Rotate both matrices to the fixed orthonormal basis"]
    Fixed --> Trial["Choose the next trial operator"]
```


```rust,ignore
{{#include ../../../crates/rustiq-core/src/scf/hf/rohf.rs:rohf_effective_fock}}
```

## Implement the SCF driver hooks

The declaration above is the contract. The following pieces describe what
each hook receives, changes, and returns in the ROHF implementation in
`crates/rustiq-core/src/scf/hf/rohf.rs`. Implement the model inside the core
crate; the trait is internal and its scientific state is method-specific.

### 1. Choose the associated types

Set `Density` to the owned representation of a candidate density and `Error`
to the error returned by fallible model operations. ROHF uses
`SpinMatrices`, containing alpha and beta AO matrices, and `NumericalError`.
A different method may need a different density representation or error type.

```rust,ignore
impl MeanFieldModel for Model<'_> {
    type Density = SpinMatrices;
    type Error = NumericalError;
    // Implement the methods below inside this block.
}
```

### 2. Initialize the starting operator

`initialize_operator` initializes the model from its guess and returns `Result<(),
Self::Error>`. The driver calls it once before the first reported step, passing
the cancellation token. The ROHF constructor projects a Fock-like guess into the retained space.
The hook takes that stored guess once, diagonalizes it, and accepts its density.
With the zero guess, the hook does nothing; the constructor has already stored
the projected core Hamiltonian for the first step. The
initial physical build for a Fock-like guess is not a reported iteration:

```rust,ignore
if let Some(initial) = self.initial.take() {
    let density = self.diagonalize(initial)?;
    self.accept_density(density, token)?;
}
Ok(())
```

### 3. Build and accept a physical state

Implement the method-specific diagonalization helper before `accept_density`.
In ROHF, `diagonalize` reorders eigenvalues and eigenvectors together using
`occupation_order`, saves the
orbitals and energies, and returns the two densities constructed from their
occupied columns. It does not rebuild the physical Focks.

`accept_density` takes ownership of a candidate and the cancellation token. It
must install the density, rebuild the physical operator and return a `ScfStep`
with the electronic energy, residual norm, and whether the accepted density
matches the current orbitals and occupations. ROHF builds the spin Focks,
energy, effective operator, and residual as described above, then stores the
density. Its flag is `true` because its candidate is constructed from the
current orbitals. A different model must set the flag according to its own
state rather than assume it is true. The driver can call this hook both from
a step and after a failed final verification. ROHF returns its metrics after
the rebuild:

```rust,ignore
self.density = density;
Ok(ScfStep {
    electronic_energy: self.energy,
    residual_norm: self.gradient.norm(),
    density_matches_orbitals: true,
})
```

### 4. Implement one update

`step` takes the cancellation token and returns the `ScfStep` for the newly
accepted physical state. ROHF selects its current effective operator, or a
DIIS-extrapolated trial operator when available, diagonalizes it, and passes
the density to `accept_density`. The complete implementation is shown in
[the opening example](#a-method-specific-update-in-rust). Start with DIIS
disabled, then connect the [DIIS adapter](scf-diis.md#connect-the-hf-adapter).
The extrapolated trial operator does not replace the physical Fock build.

### 5. Propose and compare a canonical density

After energy change and residual pass their thresholds and the consistency
flag is true, the driver calls `canonical_density`. This hook prepares
orbitals and occupations from the current physical operator and returns their
candidate density. It may update the stored orbitals and orbital energies,
but must leave the accepted physical density, operator, energy, and residual
unchanged. ROHF diagonalizes the latest unextrapolated effective operator:

```rust,ignore
token.check()?;
self.diagonalize(self.effective.clone())
```

`density_change` borrows that candidate and returns its distance from the
accepted physical density. ROHF combines the alpha and beta Frobenius norms
with `hypot`, the square root of the sum of the two squared norms:

```rust,ignore
(&candidate.alpha - &self.density.alpha)
    .norm()
    .hypot((&candidate.beta - &self.density.beta).norm())
```

The driver requires a finite nonnegative distance below the same
threshold. If verification fails, the driver accepts the candidate, rebuilds
the physical state, and checks again; that rebuild consumes an update.

### 6. Run through the shared driver

Call `run_iterations_cancellable` with the model, controls, observer, and
cancellation token. Forward the token to expensive model and backend work.
The driver checks the absolute electronic-energy change and residual against
the threshold using strict `<`, reports iterations, and performs the final
verification. It returns an iteration report; the ROHF model's `run` method
then combines that report with its energy, spin, and timing data into an
`ScfOutcome`. See the [driver contract](scf-driver.md#the-model-contract)
for the complete lifecycle.

```rust,ignore
{{#include ../../../crates/rustiq-core/src/scf/hf/rohf.rs:rohf_driver}}
```

## Trace one update before enabling DIIS

For a core Hamiltonian start, the initial operator is \\(X^\\mathsf{T}HX\\).
Follow these state changes with DIIS disabled before comparing to an
accelerated run.

| Phase | Orbital and physical state | Driver accounting |
| --- | --- | --- |
| Initialize from a Fock-like guess, including the core Hamiltonian | Diagonalize the projected guess, fill the occupations, and build the initial physical Focks, energy and residual. | The initialization build occurs before the first reported update. |
| Initialize from the zero guess | Keep the projected core Hamiltonian as the trial operator for the first step. | The first physical build occurs in the first reported update. |
| Take a step | Diagonalize the current effective operator, apply the occupation ordering to the eigenpairs, and accept the new density. Rebuild the physical Focks, energy and residual. | The first reported energy change uses zero as its baseline. Later steps compare with the previous reported energy. |
| Verify candidate convergence | When the energy change and residual pass and the density matches the orbitals, diagonalize the latest physical effective operator. Update the trial orbitals and corresponding effective eigenvalues, then measure the combined spin-density distance from the accepted state. | Verification uses the same threshold and consumes no update. If the check passes, keep the canonical orbitals and report the accepted physical energy and residual. |
| Rebuild after a failed verification | Accept the candidate density, rebuild its physical state and check again. | The rebuild consumes an update. The driver reports a finalization error if the budget is exhausted. |

For an intermediate check with fixed trial Focks, take three orthonormal orbitals ordered
closed, open, virtual, and work in their MO basis. Assign upper
triangular closed–open, closed–virtual, and open–virtual entries
of \\((0.08,-0.04,0.06)\\) to the alpha Fock and
\\((0.02,0.10,-0.08)\\) to the beta Fock, in hartree. Reflect the
entries to make both matrices symmetric. With this synthetic input,
the same entries of the effective operator should be
\\((0.02,0.03,0.06)\\), and those of the residual should be
\\((0.02,0.06,0.06)\\). The lower residual entries have the opposite
sign and the diagonal is zero. Its norm is
\\(\\sqrt{2(0.02^2+0.06^2+0.06^2)}\\) hartree. This check isolates
block selection and residual weighting from the integral backend.

When adding a method, check the orbital overlap and spin populations
after diagonalization. To verify a new residual independently, rotate
an occupied and a differently occupied orbital by small positive and
negative angles, rebuild the two densities and energies, and compare
the centered difference \\([E(+h)-E(-h)]/(2h)\\) with the analytic derivative.
For a concrete sign check, set \\(A_{ij}=1\\), \\(A_{ji}=-1\\), and all
other entries to zero; hold occupations fixed while rotating. The centered
difference should approach \\(-2G_{ij}\\). A small residual and a successful
canonical density check show numerical self-consistency within the chosen
ansatz; they do not establish a local minimum or the lowest-energy state.
Then test a converged calculation against an independent reference using
the same geometry, basis, electronic state, and energy definition.

## Expose the result and connect its consumers

Define the orbital layout in `scf/hf/reference.rs`. `RestrictedOpenShell`
specifies one coefficient matrix, one vector of effective orbital eigenvalues,
and `Spin<usize>` occupation counts. `AnyHfSolution::from_state` moves these
data from the model into a `RohfSolution` in the `RestrictedOpenShell`
variant. The generic `HfSolution` API then serves the typed solution in either
convergence state. Carry the basis and integral backend through the existing
solution construction so later consumers can use them.

```rust,ignore
{{#include ../../../crates/rustiq-core/src/scf/hf/reference.rs:rohf_reference}}
```

```rust,ignore
{{#include ../../../crates/rustiq-core/src/calculation/solution/any_hf_solution.rs:rohf_solution_dispatch}}
```

### Connect the core builder and result

A runfile is resolved into core configuration, which selects a model at
preparation time. After execution, the model moves its owned orbital data
into the solution used by reports, exporters, and post-SCF consumers.

The paths in this list are relative to `crates/rustiq-core/src/`. Follow
the ROHF arms at each boundary when adding a method.

1. In `config/hf.rs`, add the requested and resolved methods, decide how
   each resolves for a valid molecule, and update display and typed
   configuration conversions. Test explicit selection and any changed
   automatic selection. In `scf/hf/mod.rs`, register the new model module.
2. In `calculation.rs`, add the model to `HfState`. Update the required
   occupied rank, the constructor dispatch, the resolved method, and the
   execution dispatch. Pass the prepared integrals and Fock backend into
   the model. Forward the observer and cancellation token to the shared
   driver, and map setup and driver failures to the calculation errors.
   In `calculation/prepared_calculation.rs`, update the mapping from the
   resolved method back to the requested configuration used by prepared
   calculations.
3. In `scf/hf/reference.rs`, choose a reference profile that represents the
   method's coefficient matrices, orbital energies, and occupations.
   ROHF needs a new profile because it combines shared coefficients with
   separate spin counts. In `calculation/solution/any_hf_solution.rs`,
   update `from_state` to turn the finished model into an owned solution.
   Preserve the summary, basis, backend, and available integral data.
   Update typed access and mismatch handling for a new profile, and expose
   its public types through the calculation exports and prelude as needed.
   The reference trait is sealed, so define new profiles inside the core crate.

At this point the core builder should resolve the method, run HF, and
return the right typed outcome. Verify that both converged and unconverged
outcomes report the intended reference and carry the expected data.

### Connect input, output, and reusable results

Add the consumers your method supports. For each existing dispatch that
can receive the new method, handle the new case explicitly, including
returning the corresponding typed error for unsupported operations.

| Boundary | Where to connect the method | What to verify |
| --- | --- | --- |
| TOML and Nickel | Add the input enum and Nickel contract in `crates/rustiq-input/src/config/hf.rs` and `crates/rustiq-input/src/nickel/calculation.ncl`. Update the core conversion in `crates/rustiq-core/src/input_conversions.rs` and the CLI mappings in `src/runfile/hf.rs` and `src/runfile/adapter.rs`. | Both formats resolve the same explicit method. The input frontend tests exercise the contract. |
| Reports | Update `src/cli/ux/calculation_presentation.rs` and `src/cli/ux/json_output.rs`, including both versioned calculation-output schemas when the method adds an allowed value or result shape. | A checked-in sample reports the correct method, diagnostics, and energies in `tests/json_output_cli.rs`. |
| Portable bundles | Under `crates/rustiq-core/src/persistence/`, update the method mappings in `calculation.rs` and `request.rs` and the orbital artifact and restore logic in `data/hf_artifact.rs` and `data/hf_artifact/restore.rs`. Reuse shared payload encoding. ROHF stores one orbital channel and both spin occupations. | Restore a saved converged reference and check its method, dimensions, occupations, and orbital data. |
| Molden export | Update `persistence/export/molden.rs` in the core crate when the profile introduces a new orbital layout. | ROHF exports one orbital set with occupations 2, 1, and 0, derived from the spin counts. |
| Post-SCF methods | In the core crate, check dispatch in `calculation.rs`, `calculation/solution/hf_solution.rs`, and `persistence/post_scf.rs`. Define which references and integral backends each consumer accepts. | A supported consumer works on both a fresh and a restored reference. Unsupported combinations return a typed error. |

RustiQ implements `Mp2Calculation` for
`HfSolution<RestrictedOpenShell, Converged>` and wires the same correlation
kernel into the combined calculation and archived post-SCF paths.
[ROHF-MBPT(2)](../user-guide/mp2.md#mp2-on-a-rohf-reference) needs the core
Hamiltonian and the conventional stored AO integral backend. Its kernel rebuilds
the physical spin Focks for the perturbation theory partition. The effective
SCF eigenvalues alone do not supply that information.

## Run the public API example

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

## Verify the method through its entry points

Run these commands from the workspace root. The tests use checked-in STO-3G
basis data.

```sh
cargo test --locked -p rustiq-chem-core --no-default-features --lib rohf
cargo test --locked --test json_output_cli json_rohf_reports_the_open_shell_reference
uv run --locked pytest tools/reference/test_rohf.py
```

Use the ROHF test helper `reference_case` in `scf/hf/rohf/tests.rs` as a template
for a new method's first core integration test. It loads a checked-in
geometry and basis, selects the method explicitly in `HfConfig`, sets
charge and multiplicity, and follows this chain.

```text
CalculationBuilder → prepare → run_hf → into_converged → typed solution
```

Assert the occupation counts and total energy from the typed solution.
Then run a representative case with DIIS enabled to test the transition
from unaccelerated updates to extrapolated trial operators.

The core tests cover the one-electron hydrogen molecular cation with DIIS off
and the hydroxyl radical with DIIS on. They require a converged typed solution,
check the spin occupations, and compare total HF energies including nuclear
repulsion against stored PySCF references to absolute tolerances of
`1e-8` and `5e-8` hartree, respectively. The bundle test checks the shared arrays and occupations after
restoration. The CLI test runs `samples/oh/sto-3g/rohf.toml` through JSON output
and checks both method labels, the spin expectation, and the HF and
correlation energies. To reproduce the OH reference with PySCF and NumPy,
run `uv run --locked python tools/reference/rohf_mbpt2.py`. These comparisons
measure numerical agreement for the two geometries in the STO-3G basis.
See the [scientific scope](../scientific-scope.md) for the limits of using HF
and MP2 to draw conclusions about other systems.

Continue with [Implement a post-SCF method](implement-post-scf-method.md).
