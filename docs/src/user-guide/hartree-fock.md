# Hartree–Fock calculations

For hands-on examples, follow the [water RHF](examples/water.md), [hydroxyl UHF](examples/hydroxyl-radical.md), or [benzene orbital](examples/benzene.md) tutorial.

Examples in this chapter that use `samples/` or `tests/data/` require a cloned
repository and should be run from its root. Release binaries do not include
those files; the [first-calculation guide](../getting-started/first-calculation.md)
shows how to create local inputs and obtain a basis.

Hartree–Fock (HF) is RustiQ's reference method for its calculations. It
approximates each electron as moving in an average field from the others. The
result is found iteratively by updating the electron density and solving the
effective one-electron equations until the density and energy are consistent.

RHF (restricted HF) uses shared spatial orbitals for paired alpha- and
beta-spin electrons. It is appropriate for a closed-shell state. UHF
(unrestricted HF) allows alpha and beta electrons to use different spatial
orbitals, which supports open-shell states. UHF is more flexible but its
wavefunction need not have a pure total spin.

## Select a method and starting guess

With `method = "Auto"`, RustiQ selects RHF for an even electron count and
singlet multiplicity, and UHF otherwise. In Nickel/TOML values these methods
are spelled `"Rhf"` and `"Uhf"`; `"Rohf"` explicitly selects high-spin restricted open-shell HF. Explicit RHF requires an even-electron
singlet; explicit UHF can also describe a singlet. This rule uses the requested charge
and multiplicity; it is not a ground-state search. The user remains responsible
for choosing the molecular state. Explicit `Rhf` or `Uhf` can also be requested
when compatible with the electron count.

This open-shell OH example uses neutral charge and doublet
multiplicity, so `Auto` resolves to UHF:

```toml
{{#include ../../../samples/oh/sto-3g/calculation.toml}}
```

To run this same example with only the release binary, save the following
geometry as `oh.xyz` in your working directory. Create an `inputs` directory
with `mkdir inputs` if it does not already exist, and save the TOML above as `inputs/oh.toml`. Its
`../oh.xyz` path then resolves without editing the sample. Download STO-3G
and run (offline, instead import an independently obtained STO-3G JSON file
with `rustiq basis import /path/to/sto-3g.json`):

```text
{{#include ../../../samples/oh/oh.xyz}}
```

```sh
rustiq basis download sto-3g
rustiq run inputs/oh.toml
```

> [!TIP]
> With an online-enabled build and network access, `rustiq run inputs/oh.toml --auto-download` downloads
> STO-3G if it is missing, then runs the calculation. You can use this instead
> of the separate download and run commands above.

For a source checkout, run it after importing STO-3G:

```sh
rustiq basis import tests/data/sto-3g.json
rustiq run samples/oh/sto-3g/calculation.toml
```

The converged total HF energy is approximately `-74.362669 Hartree`.
The open-shell CLI test and PySCF comparison are linked in
[scientific scope](../scientific-scope.md#reference-comparisons).

The checked-in H₂ input uses a core-Hamiltonian guess and resolves to RHF:

```toml
{{#include ../../../samples/h2/sto-3g/calculation.toml}}
```

An initial density guess starts the self-consistent iterations. Available
choices include core-Hamiltonian, one-electron, random, and zero guesses; the
default is core-Hamiltonian. A guess affects the starting path, not the
definition of the converged equations. Different guesses can lead to different
solutions in difficult cases.

## Iterations and convergence

SCF means self-consistent field, the repeated process of building a Fock
matrix (the effective one-electron operator) from the current density matrix,
solving for orbitals, then rebuilding the density. The atomic-orbital (AO)
basis consists of functions centered on atoms; molecular orbitals are
combinations of these functions. DIIS (direct inversion in
the iterative subspace) can extrapolate Fock matrices from previous iterations
to accelerate convergence. It is disabled by default; it changes the numerical
route, not the HF model.
The DIIS method is associated with Pulay's extrapolation approach
([Pulay, 1982](https://onlinelibrary.wiley.com/doi/10.1002/jcc.540030413)).

The default maximum is 100 iterations. The default `convergence_threshold` is
\\(10^{-8}\\). Both the absolute change in electronic energy between iterations
and the Frobenius norm of the AO commutator residual must fall below this
threshold. The energy change is in Hartree; the residual is \\(FPS-SPF\\). For
UHF, alpha and beta residual norms combine as
\\(\\sqrt{r_\\alpha^2+r_\\beta^2}\\). This threshold is not a bound on final
energy error.

If SCF reaches its iteration limit, inspect the energy and residual history, then try enabling DIIS or a different initial guess. First confirm geometry units, charge, multiplicity, and basis. Treat numerical errors separately from iteration-limit outcomes, and do not interpret an unconverged result as a valid solution.

Enabling DIIS also enables an energy safeguard in RHF and UHF. Once the
density has the required electron populations, a step that raises the
electronic energy beyond a roundoff allowance clears the DIIS history and
triggers optimal damping. This includes ordinary SCF steps when DIIS has too
little usable history to extrapolate: diagonalizing the physical Fock matrix
minimizes a linearized energy, and can still raise the full HF energy.
For a rejected DIIS extrapolation, the candidate is first recomputed from the
physical Fock operator. An ordinary step already supplies that candidate.
The `Zero` guess is a startup sentinel without the required electrons, so its
first step is not damped; occupied orbitals establish the electron populations.

Optimal damping minimizes the HF energy along a density segment. For spin
channel \\(\sigma\\), let \\(P_\\sigma^{(0)}\\) be the density before the step and
\\(P_\\sigma^{(1)}\\) the density obtained by diagonalizing the physical Fock
operator. The damped density is

\\[ P_\\sigma(t) = (1-t)P_\\sigma^{(0)} + tP_\\sigma^{(1)},
   \\qquad 0 \\le t \\le 1. \\]

Because each Hartree-Fock Fock matrix is affine in the densities, the energy
along this segment is quadratic:

\\[ E(t) - E(0) = \\mathrm{slope}\\, t + \\mathrm{curvature}\\, t^2. \\]

\\[ \\mathrm{slope} = \\sum_\\sigma \\operatorname{Tr}
   [\\Delta P_\\sigma F_\\sigma^{(0)}], \\qquad
   \\mathrm{curvature} = \\frac{1}{2}\\sum_\\sigma \\operatorname{Tr}
   [\\Delta P_\\sigma \\Delta F_\\sigma], \\]

Here \\(F_\\sigma^{(k)}\\) is the physical Fock operator built from the
endpoint densities; each UHF Fock operator depends on both spin channels.
Also, \\(\\Delta P_\\sigma=P_\\sigma^{(1)}-P_\\sigma^{(0)}\\) and
\\(\\Delta F_\\sigma=F_\\sigma^{(1)}-F_\\sigma^{(0)}\\). For RHF, the
sum has one spin-summed density and its Fock matrix; for UHF, it runs over
\\(\\sigma\\in\\{\\alpha,\\beta\\}\\). The UHF terms use one shared
\\(t\\), so \\(\\mathrm{curvature}\\) includes the Coulomb coupling between the spin channels.
The implementation chooses \\(t\\) that minimizes \\(E(t)\\) on this common
segment, \\([0,1]\\), rather than varying the two spin fractions independently.
Electron populations in the AO basis are \\(N_\\sigma=\\operatorname{Tr}(P_\\sigma S)\\),
or \\(N=\\operatorname{Tr}(PS)\\) for the RHF spin-summed density.
When both endpoint densities have the required electron populations, their
mixture preserves those populations, though it need not represent a single
determinant. Convergence and determinant spin diagnostics require the stored
density to be represented by the current orbitals. An interior mixture generally
does not represent the candidate determinant. If damping retains the previous endpoint
(\\(t=0\\)), its density also need not match the newly computed orbitals;
spin diagnostics are omitted in that case too. The undamped candidate
(\\(t=1\\)) retains its orbital representation. These safeguards do not
guarantee the global HF minimum or stability
against spin symmetry breaking.
For background on UHF damping, see
[Yamamoto and Mochizuki (2014)](https://doi.org/10.1273/cbij.14.14).

The AO basis functions overlap. RustiQ diagonalizes their overlap matrix and
discards directions whose eigenvalues are at or below the configured relative
cutoff (default \\(10^{-8}\\) times the largest eigenvalue). The retained rank
reports the effective dimension used by HF. Rank reduction can change results;
inspect it when comparing calculations.

## Read the result carefully

The electronic HF energy includes electronic kinetic, electron–nuclear, and
electron–electron terms. Total HF energy adds nuclear repulsion. Energies are
in Hartree; input Angstrom coordinates are converted to Bohr internally.
Terminal energies are rounded for display. The H₂/STO-3G example is checked
against a PySCF 2.15.0 reference in the project comparison suite with an
absolute energy tolerance of \\(2\times10^{-10}\\) Hartree; the CLI test checks
the rounded value. See [reference comparison coverage](../scientific-scope.md#reference-comparisons)
and the [output guide](../getting-started/output.md).

When determinant spin diagnostics are available, UHF output includes
\\(\langle S^2\rangle\\) and its deviation from the
requested spin state's ideal value. A nonzero deviation is called spin
contamination. For a requested spin \\(S=(M-1)/2\\), where \\(M\\) is
multiplicity, the ideal expectation is \\(S(S+1)\\) in units of \\(\hbar^2\\).
For a doublet this is 0.75. Contamination is a diagnostic, not a correction
and not proof that UHF found the right state. A converged SCF solution can
still be a poor physical model or a local solution. HF uses one Slater
determinant and omits electron correlation beyond exchange;
small bases and strongly correlated systems need particular care. Read the
[scientific limitations](../scientific-scope.md) before interpreting results.
See the [glossary](../glossary.md) for shared terms.

The shared SCF iteration and convergence logic lives in
[`driver.rs`](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/crates/rustiq-core/src/scf/driver.rs).
The restricted and unrestricted HF models are implemented in
[`rhf.rs`](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/crates/rustiq-core/src/scf/hf/rhf.rs) and
[`uhf.rs`](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/crates/rustiq-core/src/scf/hf/uhf.rs), respectively.
Overlap rank handling is shared in
[`orthogonalization.rs`](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/crates/rustiq-core/src/scf/hf/orthogonalization.rs).
The checked-in H₂ and OH CLI/reference cases provide reproducible examples.

Next: [MP2](mp2.md).

For integral choices and memory budgets on larger systems, see [Choosing an integral strategy for larger HF calculations](large-molecule-hf.md).

## High-spin ROHF

Select `method = "Rohf"` under `[method.hf]` in TOML, or set
`method.hf.method = "Rohf"` in Nickel. In Rust, set
`HfConfig::method` to `HfMethod::Rohf` and prepare the calculation with
`CalculationBuilder`. The converged case of `HfOutcome` carries a
`RohfSolution` in its `RestrictedOpenShell` variant. The solution uses
the same `HfSolution` API as RHF and UHF. Call `as_scf()` or
`into_scf()` to access the generic `ScfSolution`. ROHF exposes one coefficient matrix,
one set of effective orbital energies and separate alpha and beta
occupations. Portable bundles store the shared orbitals and both
occupation counts. Add an empty `[method.mp2]` section to request
conventional [ROHF-MBPT(2)](mp2.md#mp2-on-a-rohf-reference)
after stored, integral-direct, or DF-JK HF.

Run the hydroxyl radical example from the repository root with
`cargo run -- run samples/oh/sto-3g/rohf.toml`. Its total HF energy
rounds to `-74.361562` hartree and the MP2 correlation correction
rounds to `-0.016576` hartree.

ROHF places beta electrons in the closed subspace and fills the open subspace
with alpha electrons. Both spin densities contribute to the ordinary
Hartree–Fock trace energy, reported in hartree. The effective Fock uses the
average of the two spin Focks except for closed–open couplings, which use
the beta Fock, and open–virtual couplings, which use the alpha Fock. This
follows the [PySCF Roothaan convention](https://pyscf.org/_modules/pyscf/scf/rohf.html).

Closed orbitals are selected by effective Fock energy. Among the remaining
columns, the open orbitals are selected by the physical alpha Fock expectation
value; the starting guess uses its own spectrum until a physical Fock is available.
The stored columns are grouped closed, open, and virtual, each ordered by
effective energy. ROHF uses Pulay DIIS without density damping. For difficult cases enable
`[method.hf.diis].enabled = true` (or its Nickel equivalent). The CN doublet
at 1.17 Angstrom in STO-3G is a regression case: plain iteration can fail to
converge within 100 iterations, while DIIS with history 6 converges to the
independent PySCF reference. A converged
stationary determinant is not a guarantee of the globally lowest-energy solution.

The residual is the Frobenius norm of the effective Fock commutator with
the total density in the orthonormal retained space. Each intersubspace
element is weighted by the difference in occupations, giving the sum of
the spin Focks for closed–virtual rotations. These elements represent
the allowed orbital rotation gradients up to the common factor from
varying both sides of each real density matrix. DIIS extrapolates the
effective Fock in that fixed orthonormal space. Final orbital energies
are eigenvalues of the effective operator and depend on its convention.

From the repository root, run
`cargo test -p rustiq-chem-core --lib scf::hf::rohf::tests` to check the
STO-3G hydrogen molecular cation, hydroxyl radical, H, Li, CH₃, triplet O₂, quartet N, and the water closed-shell limit. The tests check energies, occupations, overlap orthonormality, nested occupied projectors, residuals and spin diagnostics. The independent Python comparisons run with `uv run --locked pytest tools/reference/test_rohf.py` from the repository root. The OH test
uses the geometry in `samples/oh/oh.xyz` and compares its total energy
against PySCF ROHF within \\(5\\times10^{-8}\\) hartree.
