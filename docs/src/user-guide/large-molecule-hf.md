# Choosing an integral strategy for larger HF calculations

A conventional calculation stores four-center atomic-orbital electron-repulsion
integrals (ERIs) by default when they fit. This storage grows rapidly with the
basis size. For a larger calculation, choose an integral **representation** and
then a **strategy**. The standard CLI supports all three choices below; the
[configuration reference](configuration.md) gives the full contract.

| Representation | Strategy | Practical trade-off |
| --- | --- | --- |
| Conventional | `stored` | Retains the AO ERIs for reuse, but their memory grows rapidly. |
| Conventional | `direct` | Computes shell integrals as needed, trading recomputation for less ERI storage. |
| Density fitting | `stored` | Fits Coulomb and exchange (DF-JK), retaining fitting factors; memory and runtime depend on both bases. |

Conventional `auto` prefers stored ERIs if their estimate fits the integral
budget and otherwise selects direct HF if its estimate fits. It does not choose
an auxiliary basis. DF-JK requires an explicitly named auxiliary basis: `auto`
and `stored` both retain the factors, and `direct` is unsupported. DF-JK is an
approximation, not a universal speedup; a converged fitted energy can differ
from conventional HF. Choose an auxiliary JK fitting basis appropriate for the
orbital basis and elements, and check its effect on results.

## Selecting conventional HF

To select conventional direct HF, add the following settings or edit your
existing `[integrals]` table. If you are switching from DF-JK, remove the
`auxiliary_basis` setting.

```toml
[integrals]
representation = "conventional"
strategy = "direct" # use "stored" to retain AO ERIs, or "auto" to select
memory_limit = "2 GiB"
```

## A small verification calculation

From the repository root, with the standard online CLI installed, download both
bases and run the checked-in H₂ example:

```sh
rustiq basis download sto-3g
rustiq basis download 6-31g
rustiq run samples/h2/sto-3g/density-fitting.toml
```

For exact reproduction using the checked-in fixtures instead of downloaded
data, import both from the repository root:

```sh
rustiq basis import tests/data/sto-3g.json
rustiq basis import tests/data/reference/RustiQ/basis_sets/6-31g.json
rustiq run samples/h2/sto-3g/density-fitting.toml --no-auto-download
```

See [basis sets](basis-sets.md) for other imports. The sample uses 6-31G as
an auxiliary basis only to verify the implementation, not as a production JK
fitting recommendation. It includes an MP2 calculation. Its integral settings
are:

```toml
{{#include ../../../samples/h2/sto-3g/density-fitting.toml:df-jk-integrals}}
```

The automated `cargo test --test json_output_cli density_fitted` comparison
checks this and an open-shell example against PySCF with the same basis data to
`1e-8` hartree for total HF and MP2 correlation energies. See the
[configuration reference](configuration.md) for reproduction and limits.
For H₂ at 0.74 Å, the PySCF 2.14 reference test expects a total HF energy of approximately `-1.121281212938173`
hartree and an MP2 correlation energy of approximately `-0.013048995930098`
hartree. Total HF includes electronic and nuclear repulsion energies; MP2
correlation is the additional correction. Terminal output is rounded. A successful calculation exits with status
zero; inspect the SCF convergence report before interpreting its energy.

## A larger example

The checked-in [chorismic-acid def2-TZVP input](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/samples/chorismic-acid/def2-tzvp/calculation.toml)
uses `def2-universal-jkfit`. In the recorded development run, the 556-function
orbital basis gave a converged DF-JK total HF energy of approximately
−833.92322641 hartree after 33 SCF iterations. The energy differed from the
matched PySCF DF-JK reference by about `9e-12` hartree in absolute value.
Relative to the separately reproduced conventional four-center HF reference,
the fitted energy is higher by about `0.000434` hartree. These are different
comparisons: the first measures numerical agreement for matched DF-JK settings,
while the second illustrates the effect of the fitting approximation for this
system. A small implementation difference does not imply that the approximation
error is equally small.
On an Intel Core i7-8700 under NixOS/WSL2 with about 11 GiB of visible RAM,
the standard release-profile CLI at commit `d8100a21` used 12 Rayon threads
and an automatic integral budget. The run took about 6 minutes 19 seconds
and peaked at about 3.36 GiB of resident memory. The
[run record](https://github.com/mveril/RustiQ/issues/312#issuecomment-8070466476)
gives the exact command, reference comparison, and measurement conditions.

From the repository root, with the online CLI installed:

```sh
rustiq basis download def2-tzvp
rustiq basis download def2-universal-jkfit
rustiq run samples/chorismic-acid/def2-tzvp/calculation.toml
```

The input's `schwarz_threshold = 1e-12` applies to conventional integrals.
DF-JK uses a separate Coulomb-metric cutoff described in the
[configuration reference](configuration.md).

The [sample instructions](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/samples/chorismic-acid/README.md)
also explain how to import PySCF's `cc-pvdz-jkfit` for the separate cc-pVDZ
case. Do not substitute an unrelated auxiliary basis. The develop-based
measurements and their reference methodology are recorded in
[#302](https://github.com/mveril/RustiQ/issues/302),
[#303](https://github.com/mveril/RustiQ/issues/303), and
[#312](https://github.com/mveril/RustiQ/issues/312); they do not constitute
qualification of a final release binary or Molchanica validation.

## Budgets, progress and troubleshooting

For either representation, set `[integrals].memory_limit` to `"auto"`, a fixed
size such as `"2 GiB"`, or an integer percentage such as `"75%"`. Auto uses half
the available memory, or 512 MiB if discovery fails. Percentages require
successful memory discovery; if it is unavailable, including in WebAssembly,
use auto or a fixed size. These are admission estimates for integral payloads
or workspaces, not limits on process RSS. Leave headroom for other allocations.
The MP2 workspace has its own budget. See
[configuration](configuration.md) for details.

The terminal report shows calculation stages and SCF iterations; AO ERI
progress appears on interactive terminals. Read the convergence status and
iteration diagnostics alongside the configured thresholds; reaching the
iteration limit without convergence is not a successful HF solution. The
[HF guide](hartree-fock.md) explains the thresholds and diagnostics.
Convergence establishes convergence of the chosen approximation, not physical
accuracy. If a memory estimate is rejected, increase the configured budget
only when physical memory has sufficient headroom. Consider
[conventional direct HF](#selecting-conventional-hf) if stored integrals or
fitting factors are too large. Switching from DF-JK to conventional HF, or
using a smaller orbital basis, can change the energy. If a basis is missing,
download or import it and check that it covers all elements. Consult
[diagnostics](diagnostic-codes.md) for errors and exit codes.

DF-JK keeps fitting factors in memory and rebuilds them for HF; portable bundles
do not persist them. MP2 following fitted HF evaluates conventional
four-center integrals on demand. Independently validate scientifically
important results; neither convergence nor a fitting approximation establishes
accuracy for an arbitrary system.
