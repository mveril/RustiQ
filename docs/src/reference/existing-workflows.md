# Existing calculation workflows

For a concise catalog of shipped commands, input settings, JSON behavior, and
feature availability, see the [command-line reference](cli.md). This page
keeps the longer workflow examples.

This page preserves operational details from the former README. For the
progressive workflows, start with the [geometry](../user-guide/geometry.md),
[basis set](../user-guide/basis-sets.md),
[configuration](../user-guide/configuration.md),
[Nickel](../user-guide/nickel-studies.md),
[MP2](../user-guide/mp2.md), and
[JSON](../user-guide/json-output.md) guides. Commands below use checked-in
sample files and run from the repository root after cloning. The Cargo package
is `rustiq-chem`, and the installed executable is `rustiq`. Users with only
the release binary can run equivalent commands with their own geometry, input,
and basis JSON files; see the [first calculation](../getting-started/first-calculation.md)
and [basis-set guide](../user-guide/basis-sets.md).
Commands below use an installed `rustiq`; when working from the checkout
without installing it, prepend `cargo run --locked --` to the command
arguments, for example `cargo run --locked -- run samples/h2/sto-3g/calculation.toml`.
See the [glossary](../glossary.md) for scientific and development terms.

## Create input from an XYZ geometry

```sh
rustiq init samples/h2/molecule.xyz -o calculation.toml
rustiq init samples/h2/molecule.xyz --hf uhf --multiplicity 3 --mp2 -o triplet.toml
```

`init` references the geometry; it does not copy it. The output defaults to
`calculation.toml` in the current directory. Its parent directory must exist.
Use `--force` to replace an existing regular file; the source geometry,
directories, and symbolic links are protected from replacement.

Defaults are STO-3G, neutral charge, Angstrom coordinates, and automatic HF
selection. Without `--multiplicity`, the electron count (including charge)
selects a singlet for an even count and a doublet for an odd count. This is a
starting convention, not a prediction of the ground state. Specify the
physical state yourself. `--hf` accepts `auto`, `rhf`, or `uhf`; `--units`
accepts `angstrom` or `bohr`. Incompatible molecular states are rejected.
`--basis` and `--charge` select another basis and charge. `--mp2` adds MP2 with
no frozen orbitals. Default-valued settings are omitted from generated TOML
and restored by the authoritative [Nickel configuration](index.md).

Initialization needs neither a cached basis nor network access. Running the
calculation checks basis availability and numerical requirements.
[tests/init_cli.rs](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/tests/init_cli.rs)
checks that generated HF and MP2 inputs run; unit tests in
[init_command.rs](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/src/cli/commands/init_command.rs)
check options, paths, defaults, and overwrite protection.

Geometry paths resolve from the top-level calculation file's directory,
including geometry values supplied by Nickel imports. Nickel imports themselves
resolve from the importing file. With no input filename, `run` reads TOML from
standard input and resolves geometry from the caller's current directory.
CLI paths such as `--cache-dir` also resolve from the caller's directory.

## Basis management and storage

A basis set supplies the functions used to represent electronic orbitals.
Import the checked-in fixture for the [first calculation](../getting-started/first-calculation.md),
or manage the local store with:

```sh
rustiq basis list
rustiq basis import tests/data/sto-3g.json
rustiq basis list --online
rustiq basis download sto-3g
```

`basis import` reads a local file and works offline. Online listing and
`basis download` require the `online` Cargo feature, enabled by default for the
CLI, and network access. Offline builds retain local listing and removal.
`run --auto-download` permits downloading a missing basis;
`--no-auto-download` disables it. These flags override `RUSTIQ_AUTO_DOWNLOAD`,
which enables downloading for `1` or `true` (case-insensitive); otherwise it is
disabled. Import and store behavior are tested in
[basis_store.rs](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/crates/rustiq-core/src/basis/basis_store.rs).

The CLI uses the platform's local application data directory, then appends
`basis_sets`:

| Platform | Default basis directory                           |
| -------- | ------------------------------------------------- |
| Linux    | `~/.local/share/rustiq/basis_sets`                |
| Windows  | `%LOCALAPPDATA%\rustiq\data\basis_sets`           |
| macOS    | `~/Library/Application Support/rustiq/basis_sets` |

An absolute `XDG_DATA_HOME` replaces `~/.local/share` on Linux.
`RUSTIQ_DATA_BASIS` overrides the entire basis directory and takes precedence
over `RUSTIQ_DATA_HOME`, which selects `<root>/rustiq/basis_sets`.
Prefer absolute paths for these overrides. If the platform directory cannot be
determined, the fallback is `<system temporary directory>/rustiq/basis_sets`;
the operating system may remove its contents.

Older alpha installations used `~/.local/share/RustiQ/basis_sets` on Linux,
`%LOCALAPPDATA%\RustiQ\basis_sets` on Windows, and
`~/Library/Application Support/RustiQ/basis_sets` on macOS. There is no
automatic migration or lookup there. Copy existing bases to the current
location or set `RUSTIQ_DATA_BASIS` to the old directory. The policy and
override tests live in
[directories.rs](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/src/cli/directories.rs).
The basis store is separate from the disposable integral cache and portable
scientific bundles described under [authoritative references](index.md).

## JSON results and Nickel studies

```sh
rustiq run samples/h2/sto-3g/calculation.toml --format json
rustiq run samples/h2/sto-3g/calculation.ncl
rustiq run samples/h2/study.ncl --format json
```

The study runs STO-3G and 6-31G calculations sequentially. Import both fixtures
from `tests/data/reference/RustiQ/basis_sets/`, or permit automatic download.
The input extension selects TOML or Nickel; no external Nickel executable is
needed. TOML and `init` describe single calculations.

JSON is suitable for automated analysis because energies retain floating-point
precision rather than terminal display rounding. Use the existing
[single and batch schemas](index.md) as the field contracts; check
`schema_version`. UHF results include spin expectation and contamination
relative to the requested spin state; RHF results omit that spin object.
Unconverged results describe the final iteration, not a converged wavefunction.

One calculation, including an array of length one, produces the single-result
contract. Larger arrays produce the batch contract in source order, with
`success`, `non_converged`, or `error` outcomes. Configuration is validated
before execution. Recoverable runtime failures allow later entries to run; fatal
execution or output errors can stop the campaign before a complete document is
rendered. Completed campaign JSON records ordered per-entry outcomes, and a
nonzero exit code can accompany that document. Artifact publication occurs after
successful execution, so a publication failure preserves the completed JSON but
still makes the command fail. Empty arrays are rejected.

Compact JSON has no ANSI styling even with forced color. `--pretty` requires
`--format json` and can add syntax highlighting when colors are enabled;
use `--color never` when saving pretty JSON for another program.
[JSON tests](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/tests/json_output_cli.rs)
and [Nickel tests](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/tests/nickel_cli.rs)
verify these contracts and study execution.

## MP2 and its memory budget

MP2 estimates a correlation correction using converged HF orbitals; RustiQ
supports both RHF and UHF references. It refuses MP2 on unconverged HF.
The existing H₂ input is:

```toml
{{#include ../../../samples/h2/sto-3g/mp2_calculation.toml}}
```

After importing STO-3G, run:

```sh
rustiq run samples/h2/sto-3g/mp2_calculation.toml
```

`frozen_orbitals` excludes the lowest occupied orbitals from correlation;
zero correlates all occupied orbitals. For RHF, it counts spatial orbitals:
`frozen_orbitals = 1` freezes one doubly occupied orbital (two electrons).
For UHF, the same count applies separately to the alpha and beta occupied
spaces: `1` freezes the lowest occupied alpha orbital and the lowest occupied
beta orbital, also excluding two electrons. These spin orbitals can have
different spatial shapes. This configuration setting does not specify separate spin counts
or arbitrary orbital indices.

RHF requires the count to be smaller than the occupied-orbital count. UHF
requires it not to exceed either spin's occupied count; a spin channel may have
no active occupied orbitals left. Choose the frozen space explicitly when
comparing packages. Defaults and input validation belong to [Nickel](index.md);
the core also checks the reference-specific orbital partition during MP2.
The [PySCF comparisons](../scientific-scope.md#reference-comparisons)
include RHF/UHF MP2, frozen orbitals, and different workspace budgets.

`memory_limit = "auto"` resolves once before MP2 to half the available memory.
On Linux, the process's cgroup free-memory limit caps the host value when
available. If memory information is unavailable, the fallback is 512 MiB.
Explicit sizes such as `"500 MB"` (decimal units) and `"1.5 GiB"` (binary units)
are accepted. An explicit integer percentage such as `"75%"` uses the same
availability measurement and requires successful discovery. The budget covers additional matrix payloads for the blocked
transformation from atomic to molecular orbitals, including panels and
coefficient copies. The transformation stages the left virtual coefficient
transpose once per spin sector and borrows contiguous right occupied and virtual
coefficient columns across occupied blocks. Each AO panel is expanded using its
first-pair symmetry, and the transformed panel is reused for the swapped
second AO pair. Panels are still expanded again for each occupied block. The
workspace estimate remains a conservative bound on these temporary payloads.
HF data and compact atomic-orbital integrals are separate.
It does not cap total process memory, allocator overhead, or matrix-kernel
scratch storage. A budget too small for one occupied block fails before the
transformation buffers are allocated. The text report shows block size and
workspace estimates. See the tested
[resource policy](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/crates/rustiq-core/src/resources.rs)
and [blocked implementation](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/crates/rustiq-core/src/mp2/blocked.rs).

## Terminal colors

`--color` and `RUSTIQ_COLOR` accept `auto`, `always`, and `never`, in order of
precedence: CLI flag, environment setting, automatic detection. In automatic
mode, `NO_COLOR` disables styling; otherwise terminal detection is independent
for standard output (reports) and standard error (diagnostics and progress).
Explicit `always` or `never` overrides `NO_COLOR`.

```sh
rustiq --color never run samples/h2/sto-3g/calculation.toml
```

Windows output uses adaptive terminal support, including legacy consoles.
The implementation and focused checks are in
[color.rs](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/src/cli/color.rs)
and the JSON integration tests. See the JSON section above for pretty output.

`rustiq init samples/h2/molecule.xyz -o calculation.toml` creates TOML;
`rustiq init samples/h2/molecule.xyz -o calculation.ncl` creates a Nickel list containing one calculation. Run either with `rustiq run calculation.toml` or
`rustiq run calculation.ncl`, respectively. The `.ncl` extension is matched
without regard to case. Any other extension, including an unusual extension
such as `.custom`, or no extension, produces TOML. Avoid `.rustiq` for
`init` output. Although `init` writes TOML with that extension, `run`
reserves it for portable archives and matches it without regard to case.
Without `--output`, `init` creates `calculation.toml`. Prefer `.toml` or `.ncl`
to make the format explicit. The destination parent directory must exist.
