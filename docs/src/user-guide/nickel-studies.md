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
below, or import independently obtained local files when offline with
`rustiq basis import /path/to/sto-3g.json /path/to/6-31g.json`.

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

For a similar study, change the list of basis names or vary a numerical
setting such as `method.hf.convergence_threshold` while keeping the basis
fixed. Use the [TOML configuration guide](configuration.md) for the shared
scientific settings. Geometry paths resolve relative to the top-level
`.ncl` file. Nickel imports resolve relative to the file that imports them.

## Read each calculation outcome

A study executes sequentially. Inspect the individual outcomes and energies
before comparing the bases. A valid JSON report can contain non-converged or
failed entries. Read the report alongside the process exit status.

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

The integration coverage is in
[`tests/nickel_cli.rs`](https://github.com/mveril/RustiQ/blob/main/tests/nickel_cli.rs)
and [`tests/json_output_cli.rs`](https://github.com/mveril/RustiQ/blob/main/tests/json_output_cli.rs).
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
