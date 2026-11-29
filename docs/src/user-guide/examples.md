# Examples

After [running your own molecule](../getting-started/own-molecule.md), use these
tutorials to practice saved-reference MP2, open-shell analysis, and orbital export.

## Shared setup

Use the installed `rustiq` executable and save the inputs from each tutorial in a
working directory of your choice. All three tutorials use STO-3G. Download
the complete basis once with an online build.

```sh
rustiq basis download sto-3g
```

For offline use, save the linked <a id="offline-sto-3g" href="../basis-data/sto-3g.json" download="sto-3g.json">STO-3G JSON</a>
and, for the Nickel study, <a id="offline-6-31g" href="../basis-data/6-31g.json" download="6-31g.json">6-31G JSON</a>.
Save them as `sto-3g.json` and `6-31g.json` in the directory where you run the
import commands. These are the repository's versioned Basis Set Exchange snapshots. STO-3G
includes hydrogen, carbon, and oxygen, and 6-31G includes hydrogen. The
[attribution and data terms](../reference/data-sources.md) describe their origin.
A partial basis supports only the elements listed in its JSON. Keep an existing
complete basis in your regular store. If trying a partial file, import into a
separate store selected with [RUSTIQ_DATA_BASIS](../reference/existing-workflows.md#basis-management-and-storage).

```sh
rustiq basis import sto-3g.json
rustiq basis import 6-31g.json
```

On repeat runs, choose fresh output paths or add `--force` to replace
existing bundles and Molden files. Shell redirection with `>` truncates an
existing report, so choose a new JSON filename if you want to keep it.
For failures, see [basis setup](basis-sets.md) and
[error messages and exit codes](diagnostic-codes.md).

## Example index

| Example and objective | Basis | Guide and prerequisites |
| --- | --- | --- |
| <a id="water--run-mp2-from-saved-rhf-orbitals"></a>Water / RHF and MP2 | STO-3G | [Reuse a saved RHF reference](examples/water.md). |
| <a id="benzene--export-molecular-orbitals"></a><a id="render-the-frontier-orbitals-in-jmol"></a><a id="optional-orbital-slice-with-pyscf"></a>Benzene / RHF | STO-3G | [Export molecular orbitals](examples/benzene.md) and [render them in Jmol](examples/benzene.md#render-the-frontier-orbitals-in-jmol). |
| H₂ / RHF: first calculation | STO-3G | [First calculation](../getting-started/first-calculation.md); create the XYZ file and obtain the basis. |
| <a id="hydroxyl-radical--inspect-an-unrestricted-solution"></a>OH / UHF: open-shell calculation | STO-3G | [Inspect an unrestricted solution](examples/hydroxyl-radical.md). |
| H₂ / RHF-MP2: electron correlation | STO-3G | [MP2](mp2.md); first create H₂ as in the first calculation. |
| OH / UHF-MP2: open-shell correlation | STO-3G | [Open-shell MP2](mp2.md#open-shell-uhf-mp2-example); create OH as in the HF guide. |
| Inspect and transform XYZ geometry | None | [Geometry](geometry.md); create an XYZ file. |
| Parameterized and batch studies | STO-3G and 6-31G | [Nickel studies](nickel-studies.md); obtain both bases. No separate Nickel executable is needed. |
| Create, inspect, verify and rerun bundles; reuse AO ERIs | STO-3G | [Portable bundles](portable-bundles.md); first prepare the H₂ input and basis. |

## Contributor reproduction and reference checks

From a source checkout, you can use the files in `samples/h2o`,
`samples/oh`, and `samples/benzene` directly. The method-only input is
`samples/h2/sto-3g/postscf.toml`. Use the installed executable or substitute
`cargo run --locked --` from the repository root.

The split-run integration test checks that fresh and restored water
STO-3G MP2 energies agree within 10⁻¹² Hartree. Separate PySCF checks cover
water STO-3G RHF (3 × 10⁻⁸ Hartree), water MP2 with 6-31G and cc-pVDZ,
and OH STO-3G UHF (5 × 10⁻⁸ Hartree for total energy and 2 × 10⁻⁵
for ⟨S²⟩). The reference suite does not include water STO-3G MP2 or
benzene.

```sh
cargo test --locked --test artifact_cli post_scf_split_run_matches_full_mp2_calculation
uv run --locked pytest tools/reference/test_compare_pyscf.py -k 'h2o or oh-sto-3g-uhf'
```

Report scientific discrepancies through the [issue tracker](https://github.com/mveril/RustiQ/issues).
Include the RustiQ version, input and geometry, basis source, observed and
expected results, comparison method, and units. Use the same tracker for
feature requests and workflow feedback.
