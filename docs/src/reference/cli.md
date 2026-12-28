# Command-line reference

Run these commands from any working directory with the installed `rustiq`
binary. In a source checkout without an installed executable, replace the
`rustiq` command prefix with `cargo run --locked --`.
`rustiq --help` and `rustiq <command> --help` show the
options supported by the installed build.

## Manual

`rustiq docs` opens the offline HTML manual bundled with a release archive or
Nix package. Cargo-only installations open the online manual. Use `--web` to
force the online version, or `--print-path` to print the local index path or
online URL without launching a browser. See
[installation](../getting-started/installation.md#consult-the-manual) for
relocation, headless use, browser selection, and incomplete-installation errors.
PDF export is not implemented.

## Binary version and build details

`rustiq --version` (or `rustiq -V`) prints the package version on one line.
Use `rustiq --version --verbose` (or `rustiq -V -v`) for grouped build details;
the two flags can also appear in reverse order. These requests return exit code
zero and write plain text to standard output. The top-level `--verbose` flag
requires `--version`; `basis list --verbose` retains its existing meaning.

The detailed output groups source, compiler, CPU target, and build
configuration metadata.
It includes the full Git commit and status, compilation
target, Rust compiler and LLVM versions, Cargo optimization level, exact
profile when supplied by the build, declared debug-information, LTO,
codegen-unit, debug-assertion, and integer overflow-check settings, target
architecture and explicitly requested target CPU
when available, enabled target features, and enabled Cargo features. The
architecture is displayed whenever Cargo provides it, independently of
whether a target CPU was explicitly requested. No named ISA classification
is inferred from the features.
Cargo's synthetic `default` feature marker is omitted. Values that Cargo or
the build system cannot establish are generally omitted from text output.
The integer overflow-check row explicitly shows `unknown` when unavailable;
without a declared value, debug assertions are read from the CLI's compiled
`cfg(debug_assertions)`. Cargo's
`PROFILE` variable does not identify custom profiles reliably, so the profile
is shown only when the build supplies its exact name. Release artifacts built
by `cargo-dist` declare `dist` in their workflow; Nix package builds declare
`release`.

Configuration declared in the selected package profile in `Cargo.toml` is
labeled as declared. Profile inheritance is followed. Cargo does not expose
effective LTO, codegen-unit, overflow-check, debug-assertion, or
debug-information settings to build scripts. Declared values are reported when
the selected profile declares them; debug assertions otherwise use the
compiled cfg value and integer overflow checks show `unknown`. Cargo's optimization value is supplied to
build scripts; a separate compiler flag can override it. Target CPU is
populated only from an explicit RustiQ build override or a recognized
`target-cpu` option in Cargo's encoded rustflags or `RUSTFLAGS`. The target
feature list comes from Cargo's target cfg for the final target; it does not
describe runtime CPU support. Observed rustflags are not a complete record of
compiler arguments or Cargo configuration.

LTO and codegen units are labeled as declared because Cargo does not expose
their effective compiler values to build scripts. Target features describe
compile-time target settings, not instructions supported by the machine at
runtime. The architecture and globally enabled features come from Cargo's
final compilation target, including during cross-compilation. The display
does not hard-code CPU families, instruction sets, ISA levels, or reference
feature lists. This allows the same code to report targets supported by
different compiler toolchains without assuming their naming conventions.
Rust's target cfg does not establish the minimum compatible processor for
the entire linked executable, particularly if native dependencies or
specialized kernels use additional instructions. RustiQ does not guess
the concrete build-host CPU.

For example, the grouped output has this shape (unknown optional fields are
omitted and the values depend on the build):

```text
rustiq 0.1.0-beta.1

SOURCE
  Git commit          <full commit hash>
  Status              dirty

COMPILER
  Rust                <compiler version>
  Channel             <stable, beta, nightly, or dev>
  Rust commit         <full hash, only for nightly when available>
  LLVM                <LLVM version>
  Target              <target triple>

CPU TARGET
  Architecture        <target architecture, when available>
  Target CPU          <explicit CPU request, when available>
  Target features     <features enabled for the compilation target, when available>

BUILD CONFIGURATION
  Profile             <exact profile, if supplied>
  Optimization        <Cargo value>
  Debug information   <profile value, if declared>
  LTO                 <profile value (declared)>
  Codegen units       <profile value (declared)>
  Debug assertions    <profile value (declared), or compiled cfg value>
  Integer overflow checks <profile value (declared), or unknown>
  Cargo features      <enabled features, excluding the default marker>

NUMERICAL LIBRARIES
  Linear algebra      nalgebra <version>
  Parallelism         rayon <version>
  Special functions   special <version>

CHEMICAL DATA
  Periodic table      mendeleev <version>
  Bohr radius         CODATA 2018
```

The numerical libraries section identifies nalgebra for linear algebra,
Rayon for parallelism, and special for special functions used by the Boys
function implementation. Their versions are read at build time from `Cargo.lock`
when it contains a single distinct version of each crate; otherwise the
corresponding version is shown as `version unknown`. When terminal hyperlinks
are enabled, each backend name and version links to that exact version on
crates.io. Unknown versions have no link. The parallelism row does not report
the active thread count.

The chemical data section identifies the `mendeleev` crate used for
chemical element properties; its resolved version is read from `Cargo.lock`
during the build, using the same fallback and crates.io hyperlink behavior
as the numerical libraries. The Bohr-to-ångström conversion factor in the
core uses the **CODATA 2018** Bohr radius from NIST. Its revision and NIST
reference URL are defined alongside the conversion constant in
`rustiq-core`, not duplicated in the CLI. With terminal hyperlinks enabled,
the revision links to the [NIST CODATA 2018 table](https://physics.nist.gov/cuu/pdf/all_2018.pdf).
This does **not** claim that all chemical constants, atomic masses, or basis
sets use CODATA 2018. Basis sets and their own revisions are specific to
individual calculations and are not reported in this binary-version output.

Integer overflow checks concern integer arithmetic, not floating-point NaN,
infinity, or SCF convergence.

Text calculation banners show a 12-character commit abbreviation and its
source state. When Git provenance is unknown, they show `Build: unknown`.
OSC 8 links, when enabled, target the complete commit hash. JSON calculation
output remains free of banners and retains its existing schema.

All fields are embedded during compilation and remain available when the
executable is copied elsewhere, without Git or Rust installed. The source
state is `clean` or `dirty` according to changes to tracked files at build
time; untracked files do not affect this Git dirty flag. The `Status` row
displays `clean`, `dirty`, or `unknown`; a missing commit is displayed as
`unknown`, as can happen when compiling an unpacked source archive without Git
metadata. When stdout is a terminal that supports hyperlinks, the Git commit
hash links to that commit in the RustiQ repository.
The target feature list links to the Rust Reference's explanation and tables
of processor features.
Redirected output stays plain text unless `FORCE_HYPERLINK` explicitly enables
links.
These fields describe build provenance, not a cryptographic identity of the
executable or proof that two builds are identical. The compiler commit is shown
only for nightly toolchains, when available; stable, beta, and dev builds still
show their compiler channel.

Packagers may set `RUSTIQ_BUILD_GIT_COMMIT` to a full Git hash (or `unknown`)
and `RUSTIQ_BUILD_GIT_STATE` to `clean`, `dirty`, or `unknown` **at compilation
time** to override Git discovery. An injected commit without an injected state
uses state `unknown`. `RUSTIQ_BUILD_PROFILE`, `RUSTIQ_BUILD_SYSTEM`, and
`RUSTIQ_BUILD_TARGET_CPU` can supply exact build-system metadata when known;
the profile, system name, and CPU values are validated before embedding. Nix
supplies its profile, build-system name, and flake revision, while the
cargo-dist release workflow supplies its profile and build-system name. The
Nix source revision is the Git revision passed by the flake, not a Nix store
path. Setting these variables when running an already built binary has no
effect.

## Commands

### Manual pages and shell completions

Cargo builds enable the independent `manpages` and `completions` features by
default. They provide these commands:

```sh
rustiq manpages ./manpages
rustiq completions > current-shell-completion
rustiq completions bash > rustiq.bash
rustiq completions zsh > _rustiq
rustiq completions fish > rustiq.fish
rustiq completions elvish > rustiq.elv
rustiq completions powershell > rustiq.ps1
rustiq completions nushell > rustiq.nu
```

`manpages` creates its destination directory and replaces existing generated
pages. When switching between standalone and packaging modes in the same
directory, obsolete `rustiq-manpages.1` and `rustiq-completions.1` pages are
removed. Use a fresh directory for a completely clean generated set if other
commands have changed between RustiQ versions. It writes `rustiq.1` and pages
for the subcommands, including nested
commands such as `rustiq-artifact-inspect.1`. Each page includes the
[online manual](https://mveril.github.io/RustiQ/) in its SEE ALSO section.
`completions` writes only the script to standard output; generation errors go
to standard error and return a failing exit status. Its shell argument is
optional: RustiQ recognizes the calling process's shell first, then falls back
to the `SHELL` environment variable. This includes `nu` for Nushell and `pwsh`
or `powershell` for PowerShell. If neither identifies a supported shell, the
command asks you to provide one explicitly. Supply the argument when running
through a launcher that obscures the calling shell.
Both generators reflect the commands and options enabled in the current
build. For example, offline builds omit online-only basis commands. By
default, generated files also include `manpages` and `completions` when those
features are enabled. Set
`RUSTIQ_PACKAGING=true` (or `1`) to omit `manpages` and `completions` from
both manuals and shell completion scripts; `false`, `0`, or an unset variable
keeps them. Other packagers can use this setting when installing generated
files alongside a binary built without the generator features. Values other
than `true`, `false`, `1`, and `0` produce an error.

Load the generated file in the matching shell: `source ./rustiq.bash` in Bash,
`source ./rustiq.fish` in Fish, or `source ./rustiq.elv` in Elvish. For Zsh,
place `_rustiq` in a directory on `$fpath` before running `autoload -Uz compinit;
compinit`. In PowerShell, dot-source the script with `. ./rustiq.ps1`; it
registers native argument completion without adding a command wrapper or
`Get-Help` integration. In Nushell, load it with `use ./rustiq.nu *`.
Add the appropriate loading command to your shell configuration to retain it
in future sessions.

To select features explicitly from a checkout, use, for example:

```sh
cargo run --locked --no-default-features --features manpages -- manpages ./manpages
cargo run --locked --no-default-features --features completions -- completions nushell
```

These examples omit `online`; add it to the feature list if needed. A build
without a generator's feature omits that command and its dependency. The
[Nix package](../development/nix-packages.md#installed-manual-and-completions)
installs the generated assets but disables both generators in its executable.

### Application commands

| Command                                                                 | Purpose                                                                                                                                                  |
| ----------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `rustiq init <XYZ>`                                                     | Create a TOML calculation input that refers to an XYZ geometry.                                                                                          |
| `rustiq run [INPUT]`                                                    | Run TOML or Nickel input, or rerun calculations from a `.rustiq` bundle. With no path, read TOML from standard input. Multi-entry inputs run as batches. |
| `rustiq basis import <PATH>...`                                         | Import basis JSON files into the local basis store.                                                                                                      |
| `rustiq basis list [--online] [--verbose]`                              | List locally stored bases; online listing is available in builds with the `online` feature.                                                              |
| `rustiq basis download <NAME>`                                          | Download a basis in builds with the `online` feature.                                                                                                    |
| `rustiq basis remove <NAME>...` / `--all`                               | Remove selected bases or the local basis store contents.                                                                                                 |
| `rustiq cache list [--cache-dir DIR]`                                   | Inspect AO ERI cache entries and their validation status.                                                                                                |
| `rustiq cache remove <NAME-OR-FINGERPRINT> [--cache-dir DIR]` / `--all` | Remove selected or all AO ERI cache entries.                                                                                                             |
| `rustiq artifact inspect <PATH> [--format FORMAT]`                      | Inspect portable `.rustiq` calculation snapshots and artifact metadata.                                                                                  |
| `rustiq artifact verify <PATH> [--strict] [--format text\|json]`                           | Check hashes and validate supported numerical payloads in a portable `.rustiq` bundle.                                                                     |
| `rustiq artifact export <PATH> --format <molden\|molden-extended> [--calculation INDEX] [-o FILE]` | Export one calculation's saved converged HF orbitals in Molden format; `molden-extended` also accepts spherical h shells. |
| `rustiq geometry info [XYZ]`                                            | Print basic geometry information; read XYZ from standard input when no path is given.                                                                    |
| `rustiq geometry rotate`, `translate`, `center`, `oriente`, `isometry`  | Transform a geometry and write the result; each subcommand has its own help.                                                                             |

The geometry tools and basis storage are utilities around a calculation; they
do not create a `.rustiq` portable artifact. See the
[geometry guide](../user-guide/geometry.md) and [existing workflows](existing-workflows.md)
for examples of geometry, `init`, and basis management commands.

`init` options include `--output` (`calculation.toml` by default), `--force`,
`--basis` (`sto-3g`), `--charge` (zero), `--multiplicity`, `--units`
(`angstrom` by default, or `bohr`), `--hf` (`auto`, `rhf`, or `uhf`), and
`--mp2`. Without an explicit multiplicity, it selects singlet for an even
electron count and doublet for an odd count. This is a starting convention;
choose the physical state appropriate to the molecule. The [existing
workflows](existing-workflows.md) documents path and overwrite behavior.

## `run` options and input selection

The input filename extension selects TOML, Nickel (`.ncl`), or a portable
`.rustiq` bundle. TOML describes a single calculation. Nickel can describe one
calculation or an ordered array; an array of one uses the single-calculation
output contract, while a larger array uses the batch contract. A `.rustiq`
input reconstructs and reruns its archived resolved calculation(s); multi-entry
bundles use the batch contract. Nickel imports resolve relative to the importing
file. Geometry paths resolve relative to the top-level input file; for TOML
read from standard input, they resolve from the current working directory.
Direct archive reruns cannot be combined with `--reuse`, `--artifact`,
`--cache-dir`, `--auto-download`, or `--no-auto-download`; the source bundle is
read-only and provides its resolved basis and inputs. Archive reruns do not use
the local ERI cache or basis-download settings. Text output shows SCF progress;
JSON output suppresses progress and writes only the result document.

For a fresh build of atomic-orbital electron repulsion integrals (AO ERIs),
an interactive standard error stream shows the percentage and count of
processed work. For conventional integrals, the count tracks unique logical
entries, including those resolved by Schwarz screening. For density fitting,
it tracks orbital shell pairs as their fitting factors are built. The display ends at 100% on success and clears on interruption.
Cache hits, portable bundle reuse, JSON mode, and non-interactive standard error
omit the live display. Redirecting standard output alone leaves the progress bar
visible when standard error is still attached to a terminal.

Important options:

| Option                                        | Behavior                                                                                                                                                                                                                                                         |
| --------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `--format FORMAT` (`text` or `json`)          | Select text output (default) or versioned JSON. JSON result data is written to standard output.                                                                                                                                                                  |
| `--pretty`                                    | Pretty-print JSON. Single-calculation and ordinary batch reports can use syntax highlighting. Requires `--format json`.                                                                                                                                                    |
| `--color MODE` (`auto`, `always`, or `never`) | Control ANSI colors globally; also accepts `RUSTIQ_COLOR`. Use `--color never` when redirecting pretty JSON.                                                                                                                                                     |
| `--auto-download` / `--no-auto-download`      | In online builds, allow or disable fetching a missing basis for this run. These override `RUSTIQ_AUTO_DOWNLOAD`; without either flag, `1` or `true` (case-insensitive) enables it and other or missing values disable it. Offline builds always use local bases. |
| `--cache-dir DIR`                             | Choose the AO ERI cache root for this run. The input must also set `[cache].enabled = true`; this option does not enable caching.                                                                                                                                |
| `--reuse PATH`                                | Read a portable `.rustiq` bundle and reuse the first compatible AO ERI for each calculation.                                                                                                                                                                     |
| `--artifact PATH`                             | Write a portable `.rustiq` bundle with AO ERIs and converged HF data for the current calculation or batch.                                                                                                                                                     |
| `--post-scf TOML` | Run Post-HF methods using converged HF references in the input `.rustiq` bundle. The TOML accepts only configured Post-HF method tables such as `[method.mp2]`. |
| `--calculation INDEX` | With `--post-scf`, select one calculation by its zero-based manifest index. Defaults to all entries in manifest order. |
| `--method METHOD` | With `--post-scf`, select a method explicitly configured in the TOML. Repeat to select several methods. Defaults to all configured methods. MP2 is currently supported. |

MP2 energies appear in the campaign report. The exported snapshots record the applied settings.

With `--post-scf`, the CLI uses the archived converged orbitals and AO ERIs,
and rejects HF, geometry and basis overrides in the TOML. The archive rerun
option restrictions above also apply, with one exception. `--artifact PATH`
writes successful post-SCF entries with the archived HF inputs and applied
MP2 settings to a new bundle. Text and JSON both send diagnostics to
stderr. The [Post-HF JSON schema](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/schemas/post-scf-output-v1.schema.json)
defines independent `succeeded`, `skipped` and `failed` outcomes under each
calculation's original `source_index`. Use `--format json --pretty` for
indented output. See the [bundle example](../user-guide/portable-bundles.md#run-mp2-from-saved-hartreefock).

Output presentation is selected exclusively by the CLI `--format text|json` option.
The TOML and Nickel calculation contracts do not accept an `output` section.
Scientific execution emits a completion event after all requested stages complete.
An HF-only result can be unconverged and still be a completed execution.
The CLI consumes it to retain a lightweight summary, then selects text or JSON
presentation after execution. JSON retains its single versioned result document
(including the existing batch envelope), without streaming intermediate events.
The campaign runner returns ordered outcomes directly; recoverable failures remain
in that result and fatal orchestration failures stop the campaign before rendering.

The cache directory path is resolved from the caller's current working
directory. Pass the same `--cache-dir` to `cache list` or `cache remove` to
manage entries from a run that used a custom cache root.

### Exit status and diagnostics

During `rustiq run`, Ctrl+C requests an orderly stop. The current calculation
stops at its next cancellation checkpoint and the run exits with status
`130`. Completed calculations in a batch can still be reported and saved.
Text batch summaries count acknowledged cancellations separately from failures.
In JSON output, the interrupted entry has status `error` and diagnostic code
`rustiq::calculation::cancelled`; entries not started are omitted.
Press Ctrl+C again to exit immediately with status `130` and skip cleanup.
An individual matrix operation or cache/archive I/O can finish before the next
checkpoint, so the first interrupt does not guarantee an immediate exit.
During density-fitting metric construction, cancellation is checked between
auxiliary shell-pair blocks; an individual block may finish first.


See [Error messages and exit codes](../user-guide/diagnostic-codes.md) for
troubleshooting steps and the diagnostic code catalog.

Exit codes follow the Unix convention: nonzero means the command did not fully
succeed. In normal artifact verification, zero permits unsupported artifacts to
be skipped; use `--strict` to require exhaustive verification. Codes 3–5 are
RustiQ-specific.

| Code | Meaning                                                                                                                                         |
| ---- | ----------------------------------------------------------------------------------------------------------------------------------------------- |
| `0`  | All requested calculations succeeded, at least one Post-HF pair succeeded and the rest were skipped, or artifact verification found no failures (normal mode permits skips). Help and version also return zero.                                                               |
| `1`  | General error, a batch with no successful calculations and at least one error unrelated to HF non-convergence, or a fatal infrastructure error. |
| `2`  | Invalid command-line arguments.                                                                                                                 |
| `3`  | No requested calculation succeeded, and every unsuccessful calculation stopped because HF did not converge.                                     |
| `4`  | A completed batch contains both successful and unsuccessful calculations, including non-convergence or recoverable errors.                      |
| `5`  | Strict artifact verification is incomplete: artifacts were skipped and no supported artifact failed. |

For Post-HF campaigns, missing prerequisites produce warnings, and numerical
errors and corrupt requested payloads produce errors. If no requested method
succeeds, the command returns `1`. If some succeed and others fail, it returns
`4`. A completed campaign writes the full JSON report before returning its
exit status.

These codes apply to TOML, Nickel, and `.rustiq` inputs, with text or JSON output.
Without `--post-scf`, a calculation succeeds only when the complete requested method succeeds: converged
HF followed by an MP2 error is not a successful calculation. MP2 blocked by HF
non-convergence counts as non-convergence, so a single such run returns `3`.
Input validation before execution returns `1`; CLI argument validation returns `2`.
Fatal infrastructure errors during execution or output writing return `1` and can
prevent result JSON from being produced. Artifact publication happens after
successful scientific execution. If publication then fails, the CLI still writes
the completed calculation or campaign JSON before returning `1`; this behavior is
covered by `publication_error_keeps_complete_calculation_and_batch_json`.

A single HF-only calculation that reaches its iteration limit still returns its
final-iteration result, with `converged: false` in JSON, but exits with `3`.
During fresh HF+MP2 execution, HF non-convergence produces a diagnostic
without result JSON for a single calculation. Recoverable per-entry errors in a batch do not
prevent later entries from running. The batch JSON records each outcome, and a
valid JSON document can accompany a nonzero exit code. Output fields remain
defined by the [versioned schemas](index.md#authoritative-references).
Convergence alone does not establish the physical validity of a result.

From the repository root, capture the status even when the calculation fails
(the conditional also works in shells using `set -e`):

```sh
status=0
cargo run -- run samples/h2/sto-3g/calculation.toml --format json > result.json || status=$?
printf 'Exit code: %s\n' "$status"
```

When using the installed binary, replace `cargo run --` with `rustiq`. In scripts,
inspect the exit code and, when available, individual JSON outcomes; see the
[JSON guide](../user-guide/json-output.md).

## Feature availability

| Capability                | Available behavior                                                                                                                                                                                                                                                                                              |
| ------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| TOML                      | One calculation per input; see the checked-in [H₂ input](../user-guide/configuration.md).                                                                                                                                                                                                                       |
| Nickel                    | One calculation or an ordered study/batch; see the checked-in [study example](../user-guide/nickel-studies.md).                                                                                                                                                                                                 |
| JSON                      | Versioned single-calculation and batch results, selected with `run --format json`; schemas are linked below.                                                                                                                                                                                                    |
| AO ERI cache              | Optional local reuse through `[cache].enabled` and `--cache-dir`; entries can be listed or removed. AO ERI means atomic-orbital electron-repulsion integral.                                                                                                                                                    |
| Portable `.rustiq` bundle | Create with `run --artifact`, rerun with `run FILE.rustiq`, reuse artifacts with `run INPUT --reuse FILE.rustiq`, inspect with `artifact inspect`, and validate stored AO ERIs and converged HF with `artifact verify`. Reruns start a fresh HF calculation. See the [portable bundle guide](../user-guide/portable-bundles.md). |
| Scientific status         | Experimental; selected checks do not establish research-grade correctness. See [scientific scope and limitations](../scientific-scope.md).                                                                                                                                                                      |

Basis downloads and online basis listing require a build with the `online`
feature. The standard CLI enables it; offline builds provide import, local
listing, and removal. Geometry transformations are CLI utilities, not
calculation input transformations unless their output file is then used as an
input.

The commands below use repository paths. From a release archive, follow the
[first calculation](../getting-started/first-calculation.md) or the
[Nickel study](../user-guide/nickel-studies.md) to create local inputs and
obtain the basis JSON from the packaged manual.

From the repository root, import the checked-in STO-3G and 6-31G basis
fixtures before running these examples:

```sh
rustiq basis import tests/data/sto-3g.json tests/data/reference/RustiQ/basis_sets/6-31g.json
rustiq run samples/h2/sto-3g/calculation.toml
rustiq run samples/h2/study.ncl --format json --pretty --color never
rustiq run samples/h2/sto-3g/calculation-cache.toml --cache-dir ./rustiq-cache
rustiq cache list --cache-dir ./rustiq-cache
```

The Nickel study uses **both STO-3G and 6-31G**; importing only STO-3G is
insufficient unless basis auto-download is enabled in an online build.
The TOML and cache examples require only STO-3G. See the
[Nickel studies guide](../user-guide/nickel-studies.md) for the individual
import commands. The relative `./rustiq-cache` directory is resolved from
the caller's working directory on Windows, Linux, and macOS.

The H₂ TOML and Nickel examples are exercised by
[`tests/cli_samples.rs`](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/tests/cli_samples.rs),
[`tests/nickel_cli.rs`](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/tests/nickel_cli.rs),
and [`tests/json_output_cli.rs`](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/tests/json_output_cli.rs).
The JSON tests also check pretty-printing of Nickel batches. The
cache-enabled input is `samples/h2/sto-3g/calculation-cache.toml`; its
store-then-hit behavior is covered by
`test_cli_h2_sample_uses_eri_cache_when_enabled_in_runfile` in
[`tests/cli_samples.rs`](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/tests/cli_samples.rs),
in addition to the Rust core persistence tests.

## Calculation input contracts

TOML and Nickel inputs use the same calculation settings. The embedded Nickel
contracts are authoritative for defaults, allowed fields, types, and
validation; the CLI does not define a separate TOML-only set of defaults.
Consult the [TOML guide](../user-guide/configuration.md) for sections and
checked-in examples, then the [geometry](../user-guide/geometry.md),
[Hartree–Fock](../user-guide/hartree-fock.md), and
[MP2](../user-guide/mp2.md) guides for the corresponding scientific settings.
The Nickel contracts and their validation are linked from the
[reference index](index.md#authoritative-references).

The following settings are accepted by both TOML and Nickel. This is a
navigation aid, not a second schema: exact defaults, value constraints, and
cross-field validation remain defined by the linked Nickel contract.

| Section        | Supported settings                                                                                                                                                       |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `[molecule]`   | `geometry`, `charge`, `multiplicity`, `units` (`Angstrom` or `Bohr`)                                                                                                     |
| `[basis]`      | `name`                                                                                                                                                                   |
| `[method.hf]`  | `method` (`Auto`, `Rhf`, `Uhf`), `max_iterations`, `convergence_threshold`, `guess`, `diis.enabled`, `diis.max_history`, `orthogonalization.linear_dependency_threshold` |
| `[method.mp2]` | `frozen_orbitals`, `memory_limit`                                                                                                                                        |
| `[integrals]`  | `representation`, `strategy`, `auxiliary_basis`, `schwarz_threshold`, `memory_limit` for integral backend admission                                                                                                               |
| `[cache]`      | `enabled` for the disposable local AO ERI cache                                                                                                                          |

The accepted density guesses and their fields are defined in the Nickel
contract; see the HF guide for their use. The cache stores AO ERI data only; it
does not store Hartree–Fock or MP2 results, and a cache hit does not guarantee
that every calculation will run faster.

## Cache and portable bundles

The local AO ERI cache (atomic-orbital electron-repulsion integrals) is a
disposable optimization for deterministic two-electron integrals. It is
disabled by default in the calculation input;
`--cache-dir` only selects where enabled cache entries are stored. Use
`cache list` and `cache remove` to inspect or remove entries. Missing, invalid,
or incompatible entries are recomputed. The local cache is not a deliverable
or a portable calculation file.

Portable `.rustiq` bundles use the V1 ZIP/ZIP64 format described by the
[authoritative persistence specification](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/docs/persistence-format-v1.md).
The format is conceptually inspired by [EZFIO](https://gitlab.com/scemama/EZFIO)
in [Quantum Package 2 (`qp2`)](https://github.com/QuantumPackage/qp2), but uses
an independent archive structure and APIs; see the
[comparison](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/docs/persistence-format-v1.md#relationship-to-ezfio).
For a guided create, inspect, and reuse workflow, see the
[portable bundle guide](../user-guide/portable-bundles.md).
Bundles are separate from the disposable local AO ERI cache. Reuse opens its source
read-only. For each requested calculation, RustiQ selects the first compatible,
supported AO ERI in bundle order; when none is available, an enabled local cache
is checked before recomputation. A corrupt selected payload is an error. A
source entry can supply data to multiple calculations in a Nickel batch.

```sh
rustiq run samples/h2/sto-3g/calculation.toml --artifact h2.rustiq
rustiq run samples/h2/sto-3g/calculation.toml --reuse h2.rustiq --artifact next.rustiq --format json
rustiq artifact inspect h2.rustiq --format json
rustiq artifact verify h2.rustiq
rustiq run h2.rustiq
# Replace the source bundle after all requested calculations produce results:
rustiq run samples/h2/sto-3g/calculation.toml --reuse h2.rustiq --artifact h2.rustiq
```

Publication captures the current requested calculation collection and its
compatible known artifacts. It does not append history. An existing destination
is accepted when it resolves to the explicit `--reuse` source or when you pass
`--force`. With `--post-scf`, `--force` can replace a separate output bundle. Publication happens after every requested
calculation produces a result. Preparation or execution errors prevent
publication of the collection and leave the destination unchanged. An HF-only
non-converged result can contribute its AO ERI. A Nickel batch containing only
non-converged HF-only results can publish its bundle even though the command
exits unsuccessfully. If MP2 was requested but HF does not converge, execution
fails and the bundle is not published. Successful runs save converged HF
orbitals and convergence metadata, including the HF reference used for MP2.
SCF restart state, DIIS history, and MP2 results are not persisted.

When `--reuse` or `--artifact` is used, JSON calculation results include an
optional `artifacts` array. `decision` reports archive selection (`reused`,
`missing`, or `incompatible`); `origin` reports the ERI actually used
(`archive`, `cache`, or `computation`). A reused item includes its zero-based
`source_index`. Without these options the existing JSON result shape is retained.
`run FILE.rustiq --format json` uses the regular single-calculation or batch
result schema but does not include this reuse-decision array: the bundle is the
implicit artifact source for that mode.
Publication failures are reported on stderr and return a failing exit status.
Since publication follows scientific execution, JSON for the completed calculation
or campaign is written before that publication error is returned.

`artifact export PATH --format molden` writes to standard output by default.
Use `--format molden-extended` for the nonstandard spherical h extension.
Use `-o FILE` or `--output FILE` to write to a file; existing files are
preserved unless `--force` is supplied. Geometry transformations likewise
require `--force` to replace an existing `--output` file. Geometry
outputs are published atomically; existing symbolic links retain their targets
when replacing the target file with `--force`.
Use `--calculation INDEX` for multi-calculation bundles. Indices are
zero-based and follow the order in `artifact inspect`. A single-calculation
bundle defaults to index 0. The selected entry must contain saved converged RHF
or UHF orbitals. A missing or invalid artifact or an unsupported basis returns
an error. See the [portable bundle guide](../user-guide/portable-bundles.md#export-orbitals-to-molden)
for an example and supported basis conventions.

`artifact inspect PATH` displays requested and resolved scientific snapshots,
producer details, artifact representations, and captured source names and sizes.
In text mode, canonical TOML and XYZ are syntax-highlighted when color is
enabled by `--color` or `RUSTIQ_COLOR`; JSON output remains structured JSON.
It validates the archive index, provenance, snapshots, and declared artifact
sizes, but does not hash or decode numeric payloads. Use `artifact verify` to
check supported payloads eagerly; otherwise, execution checks a payload when
its scientific stage selects and reads it. Inspection does not execute
calculations or establish scientific validity. JSON output follows the
[artifact inspection V1 schema](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/schemas/artifact-inspection-v1.schema.json).
`artifact verify PATH` checks supported AO ERI and converged HF payloads
without allocating their numerical arrays. It reports the status of each
declared artifact. Use `--format json` for the
[artifact verification V1 schema](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/schemas/artifact-verification-v1.schema.json).
The archive captures exact bytes of the main input and geometry files as shared
provenance; it does not capture Nickel's full import graph. See the
[persistence specification](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/docs/persistence-format-v1.md)
for the archive contract and API details.

## Output contracts

`run --format json` selects one of two versioned contracts: the single
calculation schema or the batch schema. `schema_version` identifies the
contract; schemas, rather than this manual, define the complete field sets.
The [JSON guide](../user-guide/json-output.md) describes output selection,
standard output behavior, failure cases, and the existing automated checks.

Artifact verification prints `Verification successful`, `Verification incomplete`,
or `Verification failed` and aligned counters on stdout; diagnostics go to stderr.
Normal verification returns `0` if no supported artifact fails, even with skips.
Strict verification returns `5` for skips without failures; failures return `1`
in either mode. Unsupported payloads are not checked. See the
[portable bundle guide](../user-guide/portable-bundles.md#create-and-inspect-a-bundle)
for the canonical verification contract, supported artifacts, and limitations.

`rustiq init molecule.xyz -o calculation.toml` creates TOML;
`rustiq init molecule.xyz -o calculation.ncl` creates a Nickel list containing one calculation. Run either with `rustiq run calculation.toml` or
`rustiq run calculation.ncl`, respectively. The `.ncl` extension is matched
without regard to case. Any other extension, including an unusual extension
such as `.custom`, or no extension, produces TOML. Avoid `.rustiq` for
`init` output. Although `init` writes TOML with that extension, `run`
reserves it for portable archives and matches it without regard to case.
Without `--output`, `init` creates `calculation.toml`. Prefer `.toml` or `.ncl`
to make the format explicit. The destination parent directory must exist.
