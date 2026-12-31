# Nickel studies

To compare Gaussian basis sets, hold the geometry, charge, spin state, and
HF settings fixed while changing the basis. To test convergence thresholds
or compare initial guesses, hold the scientific model fixed and vary a
numerical setting. In either case, shared settings help you see which
change accounts for differences across related calculations.

TOML is sufficient for an [individual calculation](../getting-started/own-molecule.md).
Nickel is an optional configuration language for generating a series of
related calculations from one file. It records the shared inputs and the
parameters you varied, so you can rerun the same comparison without
maintaining several nearly identical files. RustiQ includes the Nickel
support it needs, so there is no separate Nickel installation.

## Compare two basis sets at a fixed geometry

The H₂ study below varies the basis while keeping the geometry and HF
settings shared. Each name in `bases` produces one calculation. The
`std.array.map` expression applies the same configuration to each name.

<a id="example-study"></a>

```nickel
{{#include ../../../samples/h2/study.ncl}}
```

To run this study with only the release binary, save the H₂ geometry below as
`molecule.xyz` and save the study above as `study.ncl` in the same working
directory. Geometry paths may be relative or absolute using the host platform syntax;
prefer relative paths with `/` separators for portability.
Absolute paths are used directly. The study's
`molecule.geometry = "molecule.xyz"` path is relative
to that file. Both STO-3G and 6-31G must be available. Download them as shown
below, or use the [offline basis files and import commands](examples.md#shared-setup).

<a id="example-xyz"></a>

```text
{{#include ../../../samples/h2/molecule.xyz}}
```

```sh
rustiq basis download sto-3g
rustiq basis download 6-31g
rustiq run study.ncl
```

> [!TIP]
> With an online-enabled build and network access, `rustiq run study.ncl --auto-download` fetches any
> missing bases required by the study instead of downloading them separately.

To reproduce the checked-in study from a source checkout, run the following
commands from the repository root.

```sh
rustiq basis import tests/data/sto-3g.json
rustiq basis import tests/data/reference/RustiQ/basis_sets/6-31g.json
rustiq run samples/h2/study.ncl
```

When both calculations succeed, selected output excerpts are:

```text
Calculation 1/2
Calculation 2/2
2 succeeded, 0 non-converged, 0 failed
```

The following results were obtained with the checked-in geometry and basis
fixtures using the commands above. The total HF energy includes nuclear
repulsion. Values are rounded here to 12 decimal places; a reproduction should
agree within 0.000000001 Hartree (1e-9), allowing for numerical differences.

| Basis | Basis functions | Effective overlap rank | SCF converged | Total HF energy (Hartree) |
| --- | ---: | ---: | --- | ---: |
| STO-3G | 2 | 2 | yes | -1.116759307506 |
| 6-31G | 4 | 4 | yes | -1.126755313457 |

From the full-precision JSON values, 6-31G is lower by **0.009996005951
Hartree**. The effective overlap rank counts the retained independent basis
function directions after the linear-dependence check; neither calculation
lost a direction here.

The fixed geometry, charge and multiplicity keep the molecular Hamiltonian
and electronic state consistent, while the fixed HF method keeps the
approximation consistent. Changing the basis changes the space in which the
molecular orbitals are expanded. For H₂, 6-31G provides additional radial
flexibility compared with the minimal STO-3G basis, allowing a more flexible
HF description and, in this calculation, a lower energy.

The HF variational principle guarantees that the global minimum energy cannot
increase when the orbital space is enlarged **and contains the original
space**, for the same Hamiltonian and HF constraints. SCF convergence alone
does not establish that a global minimum was found. Arbitrary basis sets need
not be nested: their exponents and contractions can differ, as in STO-3G and
6-31G. Therefore, simply counting more functions does not universally guarantee
a lower HF energy. A lower HF energy also does not establish adequate accuracy
for a particular property: basis-set convergence of that property and the
limitations of HF, including missing electron correlation, require separate
assessment. See the [Hartree–Fock review by Echenique and Alonso](https://arxiv.org/abs/0705.0337)
for the variational method and basis expansions, and [scientific scope](../scientific-scope.md)
for RustiQ validation limits.

For a similar study, change the list of basis names or vary a numerical
setting such as `method.hf.convergence_threshold` while keeping the basis
fixed. Use the [TOML configuration guide](configuration.md) for the shared
scientific settings. Geometry paths resolve relative to the top-level
`.ncl` file. Nickel imports resolve relative to the file that imports them.

## Read each calculation outcome

A study executes sequentially. Inspect the individual outcomes and energies
before comparing the bases. A valid JSON report can contain non-converged or
failed entries. Read the report alongside the process exit status.

From the study working directory, generate a machine-readable report with:

```sh
rustiq run study.ncl --format json --pretty > results.json
```

With default automatic color handling, redirected JSON contains no terminal
color codes. The batch document's `calculations` array contains outcomes in
study order. Each entry has a `status`; successful entries contain
`result.calculation.hf.converged`, `result.calculation.hf.total_energy`, and
`result.calculation.hf.orthogonalization` (including `ao_basis_dimension` and
`effective_rank`). Metadata is included when a calculation defines it;
otherwise associate entries with the ordered `bases` list in `study.ncl`
(STO-3G first, 6-31G second), and retain that input alongside the report. For
example, with `jq`:

```sh
jq '.calculations | to_entries[] | {index: .key, status: .value.status, hf: .value.result.calculation.hf}' results.json
```

Indices are zero-based. Check every status and convergence flag before
comparing energies; failed entries may lack a result. A valid batch JSON file
alone does not mean that every calculation succeeded.

RustiQ validates all study entries before it starts running them. Calculations
then run in source order. A calculation that has a recoverable runtime error
or does not converge is recorded for that entry, and later entries are still
attempted. Fatal infrastructure errors stop the batch.
The batch returns an unsuccessful process status if any entry fails or does
not converge, while retaining per-calculation results: `4` for partial success,
`3` when every entry stops because HF did not converge, or `1` when no entry
succeeds and at least one has another error. Fatal infrastructure errors return
`1` regardless of earlier successes. A configuration error prevents execution
of the batch and returns `1`. See the [CLI exit-code contract](../reference/cli.md).

## H₂ dissociation with RHF and UHF

<a id="h2-dissociation-rhf-uhf"></a>

The checked-in scan in
[`samples/h2/dissociation/rhf-uhf.ncl`](https://github.com/mveril/RustiQ/blob/main/samples/h2/dissociation/rhf-uhf.ncl)
generates 51 H–H distances from 0.50 to 3.00 Å and evaluates both RHF and UHF
at each geometry. The geometry is built in Nickel from the bond length, so the
study uses no generated XYZ files. Compact atom rows accept symbols and atomic
numbers; the example uses both forms for hydrogen. Each calculation carries
the distance, method, basis, units, and a display label in its `metadata`
dictionary. `metadata.label` is an optional presentation convention, not a
unique calculation identifier.

```nickel
{{#include ../../../samples/h2/dissociation/rhf-uhf.ncl}}
```

The first `fun` defines a function from a scan index to a bond length, and
`std.array.generate` takes that function first and the number of points second.
`make_geometry` turns one distance into two positions at ±r/2 on the z axis.
The nested `std.array.flat_map` and `std.array.map` compose one calculation
for each method and distance. Nickel strings interpolate values with `%{...}`.
Nickel records are recursive: a field name can refer to itself, so the sample
uses `make_geometry r` and `bond_length = r` instead of reusing the field names
as local variables.

Restricted Hartree–Fock (RHF) uses the same spatial orbital for alpha and beta
electrons; unrestricted Hartree–Fock (UHF) optimizes separate alpha and beta
orbitals. The UHF initial density uses a seeded one-electron perturbation. A
symmetric initial guess can leave UHF on the RHF-like solution after the
symmetry-broken branch becomes lower in energy. DIIS and an increased iteration
limit are set to help the scan converge near the Coulson–Fischer bifurcation.

Install STO-3G in an online-enabled installation with:

```sh
rustiq basis download sto-3g
```

For an offline installation, import the checked-in basis fixture from the
repository root:

```sh
rustiq basis import tests/data/sto-3g.json
```

The tested run produced 102 entries with one non-converged UHF point at
1.20 Å. The CLI reports this partial batch with exit status 4 while retaining
the other results. The following command writes JSON and the archive from one
run; run it from the repository root:

```sh
rustiq run samples/h2/dissociation/rhf-uhf.ncl --format json --pretty --artifact h2-rhf-uhf.rustiq --no-auto-download > h2-rhf-uhf.json
python samples/h2/dissociation/plot.py h2-rhf-uhf.json --output h2-rhf-uhf.png
rustiq artifact inspect h2-rhf-uhf.rustiq --format json > h2-rhf-uhf-archive.json
```

The Python script requires Python 3.10 or newer and Matplotlib. Install
Matplotlib with `python -m pip install matplotlib` if it is not already
available.

The plotting script reads the batch output schema and takes distance and method
from each result's metadata. It plots converged total HF energies, including
nuclear repulsion, and UHF \\(\\langle S^2\\rangle\\). Non-converged and failed
entries are reported; gaps in the scan are drawn as separate line segments, so
the plot does not interpolate across a missing point. Archived calculation
entries retain the same metadata, which `artifact inspect --format json`
reports without rerunning the calculation.

In this STO-3G run, RHF and UHF agree near equilibrium. At 1.50 Å, RHF and UHF
total energies are −0.9108735553823 and −0.9577067948877 Hartree; the UHF
\\(\\langle S^2\\rangle\\) is 0.694894. At 3.00 Å, the UHF energy is
−0.9332846599726 Hartree and \\(\\langle S^2\\rangle\\) is 0.998591. In this finite
basis, the UHF solution approaches two separated hydrogen atoms represented in
STO-3G, while the restricted solution remains too high. The Coulson–Fischer
point is an instability and bifurcation of the restricted solution. The UHF
spin-squared expectation value \\(\\langle S^2\\rangle\\), in units of \\(\\hbar^2\\),
grows above the pure singlet target of zero. The UHF
curve is a single-determinant approximation with spin contamination, not an
exact singlet dissociation curve. The Coulson–Fischer instability and the
qualitative RHF/UHF contrast are discussed in this [H₂/STO-3G Hartree–Fock
analysis](https://pubs.acs.org/doi/10.1021/ct5007696) and this [review of SCF
methods in finite basis sets](https://pmc.ncbi.nlm.nih.gov/articles/PMC7179435/).

For an independent implementation check, the repository includes
[`pyscf_reference.py`](https://github.com/mveril/RustiQ/blob/main/samples/h2/dissociation/pyscf_reference.py).
It uses PySCF 2.14.0, STO-3G, and a tighter SCF threshold of 1e-10 Hartree.
Run it with `python samples/h2/dissociation/pyscf_reference.py` after installing
PySCF and NumPy. Its selected total energies and UHF spin values are:

| Distance (Å) | PySCF RHF (Hartree) | PySCF UHF (Hartree) | PySCF UHF \\(\\langle S^2\\rangle\\) |
| ---: | ---: | ---: | ---: |
| 0.75 | -1.116151448939 | -1.116151448939 | 0.000000000 |
| 1.50 | -0.910873554594 | -0.957706793406 | 0.694893774 |
| 3.00 | -0.656048251146 | -0.933284658334 | 0.998590725 |

Against these full-precision values, RustiQ differs by less than 1.5e-9
Hartree in total energy and 2.1e-7 in \\(\\langle S^2\\rangle\\). This checks
these three STO-3G RHF/UHF points only; it does not validate the rest of the
curve, basis-set accuracy, or the physical adequacy of a single determinant.

The scan records one non-converged UHF point near the bifurcation under the
documented controls. Treat that point as missing data and
inspect its status before interpreting the curve. Agreement of converged HF
energies with another implementation validates the implementation comparison,
not basis-set accuracy or the physical adequacy of HF for a strongly stretched
bond.

The integration coverage is in
[`tests/nickel_cli.rs`](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/tests/nickel_cli.rs)
and [`tests/json_output_cli.rs`](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/tests/json_output_cli.rs).
For structured outcomes, see [JSON output](json-output.md).
To save a study's calculation entries and reusable AO ERIs in one portable
bundle, see [portable calculation bundles](portable-bundles.md).
See the [glossary](../glossary.md) for Nickel and calculation terminology.

## Generate a starting Nickel file

`rustiq init molecule.xyz -o calculation.toml` creates TOML;
`rustiq init molecule.xyz -o calculation.ncl` creates a Nickel list containing one calculation. Run either with `rustiq run calculation.toml` or
`rustiq run calculation.ncl`, respectively. The `.ncl` extension is matched
without regard to case. Any other extension, including an unusual extension
such as `.custom`, or no extension, produces TOML. Avoid `.rustiq` for
`init` output. Although `init` writes TOML with that extension, `run`
reserves it for portable archives and matches it without regard to case.
Without `--output`, `init` creates `calculation.toml`. Prefer `.toml` or `.ncl`
to make the format explicit. The destination parent directory must exist.
