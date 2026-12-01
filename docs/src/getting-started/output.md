# Interpreting output

The excerpts below come from running `rustiq run calculation.toml` for
the [first H₂ calculation](first-calculation.md). Intermediate lines are
omitted. Start by checking that RustiQ ran the calculation you intended.

## Check the requested and resolved inputs

`Requested calculation (canonical TOML)` shows the parsed settings,
including defaults. `Requested geometry (canonical XYZ, Angstrom)` shows
the input coordinates. These are normalized views. In the canonical TOML
RustiQ shows a standardized geometry name. Use the `Geometry` line in
the resolved summary to identify the original file (`h2.xyz` here).

```text
Calculation
  Geometry      h2.xyz
  Atoms         2
  Charge        0
  Multiplicity  1
  Coordinates   Bohr (input: Angstrom)
  HF            RHF (requested: Auto)
  Basis         STO-3G (2 functions)
```

Charge zero and multiplicity one specify neutral singlet H₂. `Auto` selected
RHF for this state. The input coordinates were in Angstrom and RustiQ
converted them to Bohr. The basis count is the number of functions built
before checking for linear dependencies.

## Read the SCF diagnostics and energies

```text
SCF converged after 2 iterations.
SCF delta energy: 0.000000e0 Hartree
SCF residual norm: 0.000000e0
Total SCF Energy (without nuclear repulsion): -1.831864 Hartree
Nuclear Repulsion Energy: 0.715104 Hartree
Total Energy (including nuclear repulsion): -1.116759 Hartree
Overlap effective rank: 2/2 (0 discarded, relative threshold 1.000e-8)
```

- **Convergence and iteration count.** Read the final status and the
  iteration history. Both the absolute change in electronic energy
  (`delta_E`, in Hartree) and the AO commutator residual norm (`residual`)
  must fall below the configured threshold, `1e-8` by default. The
  residual measures how close the Fock matrix and density are to
  self-consistency. RustiQ also checks final orbital-density consistency.
- **Effective overlap rank.** Here both basis directions were retained.
  A lower numerator means near-dependent directions were removed from the
  orbital space, which can affect HF and MP2 comparisons.
- **Energy components.** The electronic HF energy includes electron kinetic
  energy, nuclear attraction, and electron repulsion. Add the repulsion
  between the fixed nuclei to obtain the total HF energy. Use
  [result JSON](../user-guide/json-output.md) for comparisons at full
  reported precision because rounded terminal components can sum to a
  different last digit.
- **UHF spin diagnostics.** In an unrestricted run, compare `<S^2>` with
  the ideal `S(S+1)` for the specified multiplicity. Their difference is
  the reported spin contamination. Interpret it alongside the energy and
  the intended electronic state, as in the
  [hydroxyl radical tutorial](../user-guide/examples/hydroxyl-radical.md).
- **MP2 energies.** When requested and successful, MP2 reports the
  correlation correction, the corrected electronic energy, and the
  corrected total energy. The last equals total HF energy plus the MP2
  correlation energy. This H₂ run requested HF only.
- **Timings.** The `Timings` block gives wall-clock durations for operations
  such as integral preparation and SCF iterations. These vary with the
  machine and run.

See [SCF convergence and overlap handling](../user-guide/hartree-fock.md#iterations-and-convergence)
and [MP2 calculations](../user-guide/mp2.md) for details.

## Decide whether to use the result

1. **Numerical convergence.** Confirm the SCF status and check the final
   energy change and residual. Different initial guesses can converge to
   different HF solutions, so convergence alone gives no assurance of the
   lowest-energy solution.
2. **Internal consistency.** Check the resolved geometry, state, method,
   basis size and retained rank. Verify energy sums at adequate precision.
   For UHF, inspect the spin diagnostics. If you requested MP2, check that
   its correction and total were reported.
3. **Independent agreement.** Compare against an established package using
   the same coordinates, charge, spin, HF reference, basis conventions,
   and frozen-orbital treatment. Choose a tolerance for the quantity and
   question being studied. See the
   [validated reference cases](../scientific-scope.md#reference-comparisons).
4. **Basis quality.** Assess whether the basis has enough flexibility for
   the quantity you need. Agreement between codes in STO-3G establishes
   agreement for that basis.
5. **Physical validity.** Decide whether the chosen state and a
   single-determinant reference describe the chemistry. A large MP2
   correction or substantial spin contamination warrants investigation.
   See [physical limits of HF and MP2](../scientific-scope.md#physical-limits-of-hf-and-mp2).

Continue with [running your own molecule](own-molecule.md). If the run
failed, start with [error messages and exit codes](../user-guide/diagnostic-codes.md).
