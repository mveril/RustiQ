# Introduction

RustiQ is an experimental quantum chemistry program for computing molecular
electronic energies at fixed nuclear geometries. Use it to obtain a
Hartree–Fock energy and molecular orbitals, compare basis sets or SCF
settings at a common geometry, or calculate an MP2 correlation correction
to a converged Hartree–Fock reference.

You supply an XYZ geometry, its coordinate units, the molecular charge and
spin multiplicity, and a choice of Gaussian basis set. A calculation
configuration records these choices and the requested methods. A TOML file
is sufficient for one calculation. Optional [Nickel studies](user-guide/nickel-studies.md)
generate related configurations from shared settings.

## What you can calculate

- **Restricted and unrestricted Hartree–Fock (RHF and UHF).** Inspect the
  electronic and total HF energies, SCF convergence, retained overlap rank,
  and, for UHF, spin diagnostics.
- **Second-order Møller–Plesset perturbation theory (MP2).** Compute a
  correlation energy and an MP2 total energy from converged RHF or UHF.
- **Orbital visualization.** Export molecular orbitals from a saved HF
  solution to Molden format for use in a compatible viewer.

RustiQ can write a terminal report or machine-readable result JSON. You can
also save a **portable calculation bundle**, a `.rustiq` file containing
scientific inputs and reusable data such as atomic-orbital electron-repulsion
integrals and a converged HF solution. This lets you take inputs to another
machine, reuse compatible integrals in a new HF calculation, or restore the
saved HF reference for MP2 or orbital export. Keep the numerical report
alongside the bundle to preserve the results you intend to analyze.

## Scientific scope

The model uses a nonrelativistic electronic Hamiltonian with clamped nuclei.
The current program provides fixed-geometry HF and MP2 energies. DFT,
geometry optimization, vibrational frequencies, and excited-state methods
are unavailable. Basis support excludes effective core potentials and
spherical functions above d. See [scientific scope and limitations](scientific-scope.md)
for the supported model and the range of independent comparisons.

Before drawing research conclusions, compare the quantities you need against
an established implementation under matched conventions and assess the
suitability of the basis, electronic state, and method for your question.

## Where should I start?

- **For calculations** follow [installation](getting-started/installation.md),
  [the workflow](getting-started/workflow.md),
  [the first H₂ calculation](getting-started/first-calculation.md),
  [output interpretation](getting-started/output.md), and
  [running your own molecule](getting-started/own-molecule.md).
  The [water, hydroxyl radical, and benzene tutorials](user-guide/examples.md)
  then show how to reuse an HF reference, assess an open-shell result, and
  export orbitals.
- **For software contributions** see [development environments](development/environments.md),
  [contributing and the Rust API](development/contributing.md), and
  [documentation checks](development/documentation.md).

The [glossary](glossary.md) defines terms used throughout the manual.
