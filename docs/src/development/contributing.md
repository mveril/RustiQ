# Contributing and the Rust API

[CONTRIBUTING.md](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/CONTRIBUTING.md)
owns branch naming, lint policy, and verification commands.
See [development environments](environments.md) for setup.

Run `cargo deny check` from the workspace root to check dependency advisories,
licenses, duplicate versions, and dependency sources. The same check runs in a
dedicated GitHub Actions job; its policy is defined in `deny.toml`.

The distribution script requires Python with `tarfile` extraction filters
(Python 3.12+, or patched 3.10.12+/3.11.4+). The `rust` and `full` Nix shells
provide cargo-about. Outside Nix, install cargo-about 0.9.2. After dependency
or notice-generation changes, run `python3 tools/distribution.py notices`, then
`python3 tools/distribution.py check`. Commit the generated notice text and its
checksum with the change. See [licenses and redistribution](licensing.md) for
the distribution policy and Nickel's dependency advisories.

The workspace keeps CLI parsing and presentation in the root package and
scientific configuration and calculations in `rustiq-chem-core`. The core's
`calculation` module orchestrates work in `molecules`, `basis`, `eri`,
`hf`, and `mp2`.

Rustdoc remains the canonical public API reference. Generate and open it with
MathJax support:

```sh
tools/generate-rustdoc.sh --open
```

On Windows:

```powershell
.\tools\generate-rustdoc.ps1 -Open
```

Both scripts enable the core runtime features `online`, `input`, `direct-scf`,
`density-fitting`, and `experimental-stored-integral`, as does the docs.rs
build. The benchmark-only `bench` feature is intentionally excluded. The
experimental stored integral backend remains opt-in for normal builds.
The generated entry point is `target/doc/rustiq_core/index.html`.
MathJax equations require browser access to the CDN.
The Pages site publishes the manual; rustdoc is generated separately.

For book equations, use MathJax delimiters `\\( ... \\)` inline and
`\\[ ... \\]` for display math. Markdown consumes one backslash, so
write TeX commands with doubled backslashes as well. Avoid starting a
continuation line with Markdown syntax such as `+`, which can split an
equation into a list. Build the book and inspect the generated HTML and a
browser-rendered equation, including multiline equations. MathJax requires
JavaScript in the browser.


[Runnable API examples](https://github.com/mveril/RustiQ/tree/v0.1.0-beta.3/crates/rustiq-core/examples)
and [public API tests](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/crates/rustiq-core/tests/public_api.rs)
provide executable workflows and verification. Link to these sources instead
of duplicating item-level documentation in the book.

## Public API imports

Use `rustiq_core::prelude::*` for direct calculations. It includes
`CalculationExecution`, the trait providing `execute()` and
`execute_with_context()` for builders and prepared calculations. With explicit
imports, bring `rustiq_core::calculation::CalculationExecution` into scope to
call those methods. The builder supports mutable setters such as `hf(...)`,
accessors such as `get_hf()`, and consuming `with_hf(...)` variants.

Use `ExecutionContext::builder().with_token(source.token()).with_event(observer).build()`
with `execute_with_context()` to share a read-only `CancellationToken` and observe
progress. `ExecutionContext::builder().with_event(observer).build()` installs an
observer. Without an
explicit token, the context uses a non-cancellable token. `split()` returns a
`CancellationToken` that can be forwarded to another context; to request cancellation,
retain the original `CancellationTokenSource`. The token is opaque and can only be
checked or forwarded. The source/token separation is inspired by
[.NET's cancellation API](https://learn.microsoft.com/en-us/dotnet/api/system.threading.cancellationtokensource).
Use `CancellationToken::never()` or `CancellationToken::default()` for explicit
non-cancellable execution. A source starts
clear and can be cancelled once, including from another thread; use `Arc` when threads need
independent ownership. `CancellationToken::can_be_cancelled()` is a `const`
capability query: it is false for a non-cancellable token and remains true for
a source-backed token even after cancellation. Use `is_cancelled()` to inspect
the request state. Cancellation is cooperative: this entry point checks at
stage boundaries, between SCF iterations and canonicalization updates, and
within integral, Fock matrix, and MP2 work delegated to Rayon workers. An
individual integral batch or matrix operation can finish before the next
checkpoint. Acknowledgement returns `CalculationError::Cancelled` without
a calculation completion event. Applications can inspect
`CalculationExecutionError::is_cancelled()` to distinguish cancellation from
scientific failures, and `into_parts()` to recover both the cause and any HF
outcome. Use `prepare_with_context()` to share the same token
with basis preparation, or `run_hf_with_context()` to run HF alone.

When HF constructs atomic-orbital electron repulsion integrals (AO ERIs), the
observer receives `CalculationEvent::EriProgress` on the calling thread. The
first event gives the total work count. Conventional builds count unique
logical ERI entries, including entries resolved to zero by screening. Density
fitting counts orbital shell pairs as their fitting factors are built. The last event is `Finished` on success
or `Interrupted` on error. Reused ERIs produce no progress events.
Detailed progress reporting is enabled by default when an observer is installed
and disabled by default otherwise. Call `.with_progress(false)` before or after
`.with_event(observer)` to disable detailed progress while retaining regular
calculation notifications. This policy currently controls AO ERI construction
progress.

Run the complete cancellation examples from the workspace root. They read the
checked-in H2 geometry and STO-3G basis fixture, so no download is required:

```sh
cargo run -p rustiq-chem-core --no-default-features --example cancel_calculation
cargo run -p rustiq-chem-core --no-default-features --example cancel_mp2
```

[The controller-thread example](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/crates/rustiq-core/examples/cancel_calculation.rs)
passes a read-only token to execution and retains the source in a scoped
controller thread. At the first SCF iteration, a channel handshake asks that
thread to cancel and waits for acknowledgement. This makes the demonstration
independent of machine speed. In an application, a UI action or another
external request can trigger the controller instead. Expected output:

```text
Calculation cancelled by controller thread.
```

[The MP2 recovery example](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/crates/rustiq-core/examples/cancel_mp2.rs)
requests cancellation in the MP2 planning callback, distinguishes cancellation
from scientific errors, and recovers the completed HF through `into_parts()`.
It then retries standalone MP2 using the retained orbitals and AO integrals.
Cancellation sources cannot be reset; the retry uses a fresh source. Expected
output:

```text
MP2 cancelled; completed HF retained.
MP2 retry completed using retained HF.
```

A cancellation request from a final stage completion callback does not undo
that completed calculation. If MP2 is still pending, cancellation after HF
completion stops MP2 and retains the HF result. Standalone MP2 uses
`mp2_with_context(config, context)` and archived post-SCF methods use
`PostScfSession::run_with_context(method, context)`. Both support the same
token and observer; MP2 emits its own planning and completion events, without
re-emitting HF or whole-calculation completion. A pending cancellation request
does not replace an already returned scientific error.
Cancellation does not interrupt an individual matrix operation, archive
restoration, or cache read/write already in progress. These operations can
delay acknowledgement; a cache write may finish after a request. Cancellation
does not impose a fixed maximum response time.

Explicit imports use `molecules` for molecular inputs, `config` for options,
random distributions and validated scalars, `basis` for basis data, and
`calculation` for execution and results. `Located<T>` remains available from
`config` and the prelude for optional frontend source positions.

Extensible option structs, including HF, DIIS, orthogonalization, molecular,
integral, MP2, random-guess, and guess-perturbation configurations, are
`#[non_exhaustive]`. Create them with `Default::default()` and then assign the
public fields you want to customize. External Rust callers cannot use struct
literals or `..Default::default()` to construct these types. See the core
`config` module's Rustdoc for executable examples.

`RandomConfig` is also non-exhaustive, but has no `Default` implementation
because no distribution is appropriate for every calculation. Start with
`RandomConfig::new(distribution)` and assign `seed` when reproducible sampling
is required. An absent seed continues to initialize sampling from system
randomness.

New options must have defaults that preserve the previous behavior when the
option is omitted. Maintain this contract in both the core's `Default`
implementations and the input frontend's defaults. Non-exhaustiveness protects
Rust source compatibility when fields are added; preserving default behavior
also requires checking the existing calculation and input regression tests.

The core produces `ScfResult`, `ScfIteration`, SCF timings,
`HfCalculationResult`, and `Mp2MemoryPlan`; these are non-exhaustive inspection
records, not extension points for constructing scientific output. Public
fields remain readable, while new diagnostics can be added without requiring
downstream struct literals to change. `Mp2Result` remains constructible because
the public `Mp2Calculation` trait lets downstream implementations return the
same result type.

Enums are non-exhaustive when callers select among evolving configurations or
consume results that may gain another variant, such as `HfMethod`,
`ResolvedHfMethod`, density guesses, random distributions, and MP2 sectors.
`HfOutcome` remains exhaustive because a completed HF run has exactly two
convergence states; setup and calculation failures are returned as errors.
`RestrictedMethod` and `UnrestrictedMethod` also remain exhaustive and name
only the currently implemented method for each reference. Adding a supported
method is an explicit API change, rather than an open-ended configuration
choice.

For portable archives and raw AO ERIs, import `RustiQData`, `RustiQBundle`, and `CompactEri` explicitly from
`rustiq_core::persistence`. Import `ArtifactReuseDecision` and
`ArtifactReuseEvent` from `rustiq_core::calculation`; these advanced types
require explicit imports. The portable examples linked above demonstrate the
persistence imports, and the
[portable prelude test](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/crates/rustiq-core/tests/prelude_portable.rs)
shows how to combine them with the calculation prelude.

## Architecture and calculation lifecycle

The root CLI package owns terminal reports, application directories, and
resource loading. It uses `rustiq-chem-input` to resolve TOML and Nickel
through the embedded Nickel contracts. The `rustiq-chem-core` library owns
scientific options and calculations. Its optional `input` feature adds
conversions from resolved records. Builds of the core without `input` have
no Nickel dependency. Both libraries use the internal `rustiq-chem-types`
crate for the shared molecular model and configuration values. Applications,
including the CLI, use those types through the libraries’ re-exports.
The common crate owns `Atom`, `Geometry`, `Molecule`, XYZ diagnostics and
electronic-state validation, without linking Nickel or the scientific engine.
The shared crate has no default features. Its optional `rayon` feature
implements `IntoParallelIterator` for owned `Geometry`, consuming its atoms
in parallel. The core enables this feature; the standalone input crate does
not request it. XYZ parsing, electronic-state validation, coordinate
transformations and nuclear repulsion remain available without Rayon.
Cargo unifies dependency features when both libraries are linked together.

Test both configurations from the repository root:

```sh
cargo test --locked -p rustiq-chem-types --no-default-features
cargo test --locked -p rustiq-chem-types --features rayon
```

The existing `HfMethod::resolve(&molecule)` method retains its signature;
it is implemented alongside the shared molecular model. The core also exposes
`resolve_hf_method` and `HfConfig::resolve_method`, which reject unsupported
methods and attach the latter's source span. The shared type re-exports and
serialized enum values are unchanged, including beta 3 input's Serde variant
indices for `Units`. The core's numeric discriminants are retained. The old
input enum's numeric discriminants differed from the core's; casts of the
shared unit type now follow the core convention. `HfMethod`, `Units`, and
`IntegralStrategy` retain the core's non-exhaustive contract; code matching
these types through the input crate now also needs a wildcard arm.

The arrows point from a crate to its dependencies. The dashed arrow is
enabled only by the core's `input` feature, which the CLI enables.

```mermaid
flowchart TD
    CLI["rustiq-chem (CLI)<br/>Commands, resource loading, execution orchestration, reports"]
    CORE["rustiq-chem-core<br/>Scientific options, calculation preparation and execution, results"]
    INPUT["rustiq-chem-input<br/>TOML and Nickel parsing, defaults, validation, serialization"]

    TYPES["rustiq-chem-types<br/>Molecular model and shared configuration types"]

    CLI --> CORE
    CLI --> INPUT
    CORE -. optional input feature .-> INPUT
    CORE --> TYPES
    INPUT --> TYPES
```

The core re-exports the shared `molecules` model;
`basis` constructs Gaussian functions; `eri` computes and stores electron
repulsion integrals; `hf` solves RHF/UHF; and `mp2` consumes HF orbitals.
Rust makes ownership and mutation explicit for matrices, integral storage, and
shared results. Enums model choices such as the HF method, while Cargo brings
dependency locking, feature selection, and tests into one workflow. These
engineering tools help make assumptions inspectable; they do not establish
numerical correctness or a performance advantage over other languages.

RHF and UHF use the same internal SCF driver. Each mean-field model
initializes and updates its effective operator, owns its scientific state,
and supplies the electronic energy and residual norm of the physical state.
The driver checks convergence and publishes progress only after validating
that the energy and its change are finite and the residual norm is finite and
non-negative. Each model has its own error type, which the driver retains as
the source of an operation failure. The driver reports invalid metrics and an
exhausted finalization budget separately. The HF calculation boundary
translates these errors into the existing numerical diagnostics.

During finalization the model prepares canonical orbitals and occupations
using the current physical operator. It returns their candidate density and
measures its distance from the physical density. This distance must be finite
and non-negative. Verification can finish at the iteration limit if the
orbital, density, energy, and residual checks pass. Accepting a candidate
rebuilds the physical operator and counts against the same iteration limit as
a regular update. Convergence requires the final update to report consistency
between the physical density and its orbitals and applicable occupations.
That consistency can include fractional occupations and non-idempotent
densities.

The driver takes a resolved iteration limit and convergence threshold.
Preparation handles the initial guess and orthogonalization settings, and
each HF model makes its own DIIS and optimal damping decisions. The shared
Pulay engine accepts model-provided residual inner products and weighted value
combinations; the HF adapter constructs the commutator residual and combines
spin channels using common coefficients. The driver
works with the model's density type and supplied energy and residual. A model
can therefore define shared orbitals with separate spin densities, canonicalize
within occupation subspaces, or evaluate a nonlinear energy with a fallible
operator build. These boundaries accommodate requirements of future ROHF and
molecular Kohn–Sham implementations. The implemented methods here are RHF and
UHF.

This model contract and iteration function are internal, not an external
plugin interface. The scalar nonlinear-energy test exercises the driver but
does not validate another molecular method. A production ROHF implementation
still needs its own occupation and canonicalization validation; generalized
HF needs spinor densities and operators, and its general complex form needs
complex arithmetic. The current real-valued HF models provide neither.
Kohn–Sham calculations would additionally need a
validated exchange-correlation energy and potential, including appropriate
integration machinery. None of these methods follows automatically from the
shared iteration loop.

UHF builds the alpha and beta Fock matrices in one pass over AO pairs. Each
pair shares the Coulomb contribution from the total density and the integral
loads, while retaining a separate exchange contribution for each spin density.
The independent scalar contraction regression covers unequal spin densities,
equal spin densities, and an empty beta density across different Rayon pools:
`cargo test -p rustiq-chem-core spin_fock_matrices_match_independent_contractions`.

Typed errors distinguish invalid input from numerical failures. Optional source
locations let the CLI attach diagnostics to input text without making the
library own that text or its presentation.

`CalculationBuilder` accepts geometry, basis data, and scientific options.
`prepare()` validates the state, converts coordinates to Bohr, constructs the
basis, and resolves RHF/UHF. A prepared calculation can execute repeatedly.
`run_hf()` distinguishes converged and unconverged outcomes; only the converged
solution exposes `mp2()`. This type boundary prevents accidental MP2 execution
on unconverged orbitals. Cloned solutions share immutable scientific data;
execution errors retain completed HF outcomes when available.

The core emits `CalculationCompleted` once after all requested stages complete.
An HF-only run emits it even when the returned HF outcome is unconverged; execution
completion and convergence are separate facts. A failing requested MP2 stage leaves
the earlier HF notification available but emits no calculation completion. Callbacks
borrow results synchronously; retaining them requires copying.
The CLI copies only numerical summaries and artifact reports for batch presentation,
so collecting a campaign does not retain orbital matrices or AO integrals.
Campaign execution returns one ordered `CampaignResult` directly, including
recoverable errors. Fatal errors stop execution before presentation. The CLI then
derives the campaign summary, publishes artifacts when allowed, and renders the
complete text or versioned JSON document. Publication failure after successful
scientific execution still leaves the completed JSON on stdout while returning a
failing process status. Portable bundle reruns use the same result presentation.

The normalized `CalculationRequest` records scientific input without geometry
paths or frontend source spans. Canonical TOML/XYZ rendering belongs to CLI
adapters. Core consumers supply explicit paths to `BasisStore::new`; application
storage environment variables are CLI policy. The core has no default features;
its optional `online` feature enables online basis support. See the runnable
examples and public API tests above for complete construction and error handling.

### Data preparation, execution, and reuse

The lifecycle is:

```text
CLI TOML/Nickel adapter or another frontend
    -> geometry + basis data + scientific options
    -> CalculationBuilder::prepare()
       molecule in Bohr, Gaussian basis, resolved HF method and random seeds
    -> PreparedCalculation::run_hf()
       one-electron integrals, overlap orthogonalization, AO ERI acquisition
       -> iterative SCF; final canonicalization if converged
       -> HfOutcome::Converged or HfOutcome::Unconverged
    -> extract the typed converged RHF/UHF solution
    -> Mp2Calculation::mp2()
       blocked AO-to-MO integral transformation and MP2 correlation-energy evaluation
```

`HfOutcome` records whether HF converged and contains an
`AnyHfSolution<State>` whose `Restricted` or `Unrestricted` variant retains the
reference-specific solution. `HfSolution<R, State>` carries both the reference
and convergence state in its type; the `RhfSolution` and `UhfSolution` aliases
name the common profiles. `AnyHfSolution` does not expose MP2. For HF followed
by MP2, call `prepared.run_hf()?.into_converged()?`, match the runtime variant,
then call `mp2(config)` on the resulting typed RHF or UHF solution. Both typed
solutions implement the `Mp2Calculation` capability trait, exported in the
prelude; unconverged and generic runtime solutions do not. The conversion
returns an execution error retaining the unconverged outcome, recoverable with
`into_hf()`. Typed/runtime conversions preserve state and return a typed
`HfReferenceMismatch` error that retains the original solution when the requested
reference does not match.

The owned-output implementation lives in
`crates/rustiq-core/src/calculation/solution/`, with separate modules for generic
results, HF adaptation, runtime dispatch, outcomes and execution errors. The
`calculation/solution.rs` facade preserves the existing public exports through
`rustiq_core::calculation` and the prelude. Convergence markers stay together,
and private shared storage stays with the result that owns it.

`HfSolution<R, State>` wraps `ScfSolution<HfMethodDescriptor<R>, State>`.
The following conversions preserve the physical method, reference, convergence
state and shared scientific allocation:

| Source | Target | Conversion |
| --- | --- | --- |
| `HfSolution<R, State>` | `ScfSolution<HfMethodDescriptor<R>, State>` | `From` / `Into`, or `into_scf()` |
| `ScfSolution<HfMethodDescriptor<R>, State>` | `HfSolution<R, State>` | `From` / `Into`, or `from_scf()` |
| `&HfSolution<R, State>` | `&ScfSolution<HfMethodDescriptor<R>, State>` | `AsRef`, or `as_scf()` |
| Restricted or unrestricted generic HF output | `AnyHfSolution<State>` | `From` / `Into` |
| `AnyHfSolution<State>` | Restricted or unrestricted generic HF output | `TryFrom` / `TryInto` |

The checked runtime extraction returns `HfReferenceMismatch<State>` on a
reference mismatch. It reports the expected and actual HF references and retains
the original `AnyHfSolution<State>`, recoverable with `into_solution()`. These
conversions transfer or borrow existing ownership; they do not clone scientific
data or allocate another result. The named methods delegate to the standard
traits. The HF wrapper keeps its explicit interface, including
`occupied_orbitals()`; existing HF callers need no migration.

`ScfSolution<M, State>` owns scientific output; `ScfResult` contains numerical
metrics. The public `ScfMethod` trait associates independent coefficient,
energy, occupation, summary and `RetainedData` types. It describes output rather
than an executable SCF algorithm. The implementing descriptor type identifies
the physical method separately from those representations. The generic `occupations()` accessor
borrows method-specific occupations, which need not be integer orbital counts.
`retained_data()` borrows scientific artifacts retained after execution; the
generic contract requires neither an HF summary nor AO ERIs.

Implementing this trait does not provide an SCF engine or a public solution
constructor: the library establishes the method-specific convergence state.
For HF, `HfMethodDescriptor<R>` identifies the compatible method, with an
`HfCalculationResult` summary and backend-specific data for subsequent MP2. Its `ScfSolution`
specialization exposes `scf_result()` to borrow metrics from the summary.
Only compatible converged HF wrappers implement `Mp2Calculation`; generic HF
output can be restored through `Into` or `from_scf()`. `AnyHfSolution` itself
does not imply that MP2 is available for every contained or future HF reference.
Supported converged HF implementations also guarantee final canonicalization;
this is an HF guarantee, rather than a universal requirement on every SCF
method.

The sealed `HfReference` contract associates a compatible HF method, coefficient
representation, orbital energies, and occupations. Generic code converts the
associated method into `ResolvedHfMethod`; conversion into the input selector
`HfMethod` is not required by the trait. RHF has one shared
coefficient matrix and energy vector with one doubly occupied spatial-orbital
count. UHF has separate alpha and beta coefficients, energies, and electron
counts, represented by `Spin<T>`. Read-only accessors expose these values;
energies are in Hartree, and each occupation count selects a prefix of its
coefficient columns. Cloning a solution shares retained scientific data. An
unconverged solution keeps diagnostic orbitals, while final canonical orbitals
are guaranteed only after convergence.

Initial guesses use the same reference markers through `DensityGuess<R>` and
`OrbitalGuess<R>`. Reference-specific Fock-like inputs contain one matrix for
`Restricted` and a `Spin` pair for `Unrestricted`, using the same `HfReference`
component contract as `HfSolution`. The zero startup sentinel is available for
both. Unperturbed guesses retain one core matrix for RHF or duplicate it for
UHF. Random and perturbed guesses generate one matrix for RHF or two ordered
alpha/beta matrices for UHF without constructing a discarded beta matrix;
the seeded alpha sequence is preserved across references.

Only converged solutions expose MP2. Method dispatch is exhaustive, so each
supported reference has an explicit correlation implementation. An MP2 error
retains the completed HF result for inspection or retry. See the
[`hf_solution` example](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/crates/rustiq-core/examples/hf_solution.rs)
and [API tests](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/crates/rustiq-core/tests/hf_solution.rs)
for executable workflows.

The complete offline example in `crates/rustiq-core/examples/hf_solution.rs`
is also included directly in the `HfOutcome` API documentation. Run it from the
repository root:

```sh
cargo run -p rustiq-chem-core --example hf_solution --no-default-features
```

It embeds the checked-in STO-3G basis and the H2 singlet and OH doublet geometries,
with coordinates interpreted in Angstrom. It prints reference-specific occupied
counts, total HF energies and MP2 correlation energies in Hartree. A deliberately
invalid frozen-orbital count demonstrates error recovery: the example drops the
original HF handle, extracts the retained output from the error using the standard
conversion traits, and retries MP2 without rerunning HF. Unexpected failures
propagate as errors. The example illustrates API ownership and error handling;
the independent scientific comparisons remain separate verification procedures.

`prepare()` constructs reusable input data; it does not compute integrals or
solve HF. Each normal `run_hf()` call builds a new HF execution state, including
one-electron integrals and the orthogonalizer. Stored HF recomputes AO ERIs
when there is no explicit reuse source. Repeated execution of a prepared calculation does
not itself memoize these numerical arrays. Random seeds resolved at preparation
are retained for repeated executions.

An optional `EriCache` can load compatible AO ERIs from a directory or store
newly computed ones. It is disposable local storage. A supplied `CompactEri`
through `run_hf_with_eri()` bypasses AO ERI computation and cache lookup, but
the raw tensor API checks its expected element count rather than proving its
scientific provenance. The caller must supply ERIs for the prepared geometry,
AO ordering, and screening policy. Use the persistence APIs' compatibility
checks when reusing an archive. Stored HF solutions retain their AO ERIs.
Direct HF solutions share the resolved basis with the prepared calculation
and release the Fock workspace after HF. Subsequent MP2 calls prepare their
own integral workspace and generate shell integrals for each occupied block.
Cloning either solution shares the immutable data through reference counting.

Portable `.rustiq` bundles can be read and written through the core persistence
APIs and through the CLI's `run --reuse`, `run --artifact`, `artifact inspect`,
and `artifact verify` commands. `run INPUT --reuse BUNDLE` resolves the supplied
runfile's geometry and basis as usual, then uses bundle compatibility to select
AO ERIs. `run BUNDLE.rustiq` reconstructs the archived resolved calculations
without the original inputs or local basis store. The Rust API can also reconstruct
a calculation from those scientific snapshots. These workflows start fresh HF
executions; HF solutions and SCF restart state are not persisted. Neither workflow turns
a local cache directory into a portable artifact. See the
[portable bundle guide](../user-guide/portable-bundles.md), the
[persistence contract](../reference/index.md), and the runnable API examples
for details.
Portable NPY ERI payloads stream directly into the final shared compact storage
through an exact-size iterator, avoiding a temporary full-size `Vec<f64>`.
`RustiQData::get` takes `&self` and returns an owned value, reading and validating
the artifact on every call without caching decoded data. `read_eri`,
`take_compatible_eri`, and bundle `select_ao_eri` also take `&self`; use
`calculations()` for reading bundle entries. Integrity hashing and
decoding share one buffered read of the payload. `set` borrows its value and
writes immediately to a disk-backed `tempfile::TempDir`, so it can report I/O
errors before final publication. Clones share the disk payloads; replacement
releases the previous payload only when its last owner disappears. Dropping the
last owner cleans up its temporary directory. Execution reads directly from the
supplied source and never stages artifacts implicitly; missing artifacts use the
enabled ERI disk cache or are recomputed on each execution. Publication copies
payloads in streams rather than loading them all into memory. This leaves the
disposable ERI disk cache unchanged and does not reduce the memory required by
the active calculation or a value returned by `get`.

For a single publication, `write_with_artifacts` streams a slice of typed
`ArtifactRef` values borrowed from the caller directly into the archive. It avoids
the temporary staging required by `set`, preserves artifacts not overridden by
the supplied values, and rejects duplicate artifact names. `write_with_eri` is the
single-ERI shorthand. Future scientific artifact markers can use the same
publication interface rather than requiring a separate method per combination.

This distinction matters for performance: compact AO ERI storage still grows
as the fourth power of basis dimension, and the MP2 workspace budget covers
additional transformation buffers rather than the full HF data or process
memory. See [MP2 memory policy](../reference/existing-workflows.md#mp2-and-its-memory-budget).

## Miette diagnostics

RustiQ uses [Miette](https://docs.rs/miette/latest/miette/) to attach codes, source
locations, and help to errors.
The core library implements Miette's `Diagnostic` trait on some typed errors.
The CLI configures terminal rendering and supplies codes for command-specific
failures. It also includes diagnostic codes in batch and artifact verification
JSON reports. The CLI determines the numeric process exit status separately.

When you add or change a diagnostic code, update
[Error messages and exit codes](../user-guide/diagnostic-codes.md) with its
meaning and what a user can check.

## Build profiles and performance investigation

Cargo's default development and test builds favor development speed. Release
builds optimize execution using thin link-time optimization and one codegen unit,
and strip symbols. The custom `profiling` profile retains release optimizations
with debug information and symbols:

```sh
cargo build --locked --release
cargo build --locked --profile profiling
```

The profiling executable is under `target/profiling/`. For optimization specific
to the build machine's CPU, use `RUSTFLAGS="-C target-cpu=native" cargo build
--locked --release`; that binary may require instructions absent on another CPU.
In PowerShell, set `$env:RUSTFLAGS = "-C target-cpu=native"`, build, then remove
it with `Remove-Item Env:RUSTFLAGS`. There is no separate `native` Cargo profile.

Coulomb integrals cache Boys function values by order. When the requested
maximum order is nonzero, positive arguments up to 20 use a positive-term series
to seed the highest order, followed by downward recurrence; larger arguments
retain the gamma-function seed. An order-zero cache uses the error-function
expression. This changes numerical evaluation rather than the integral
definition or screening policy. The unit tests in
[`boys.rs`](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/crates/rustiq-core/src/math_utils/boys.rs)
compare the cache against independent quadrature, including the series boundary.
Run `cargo test -p rustiq-chem-core math_utils::boys` and the affected
[PySCF comparisons](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/tools/reference/README.md) after changing this path.

The basis construction, `eri_timings`, and `mp2_timings` benchmarks use Criterion and require
`bench`:

```sh
cargo bench --bench mp2_timings --features bench
cargo bench --bench eri_timings --features bench
cargo bench --bench basis_construction --features bench
cargo bench --bench eri_storage_allocation --features bench
cargo bench --bench eri_storage_memory --features bench
```

Measure the cancellation checkpoint itself without doing any chemistry:

```sh
cargo bench -p rustiq-chem-core --features bench --bench cancellation_token
```

This benchmark reports nanoseconds per `check()` over nine rounds of one
million calls for each token mode. It distinguishes the specialized
never-cancellable type, the public runtime-selected token, manual and timed
sources, and already cancelled or expired tokens. The timed source uses
`Duration::MAX` so its clock is read without expiring; the expired source is
latched before measurement. The empty loop reports a timing floor, not a
value to subtract. No controller thread, allocation or scientific work is
inside the measured loops.

Measure cooperative cancellation overhead on the same stored RHF workloads
(water and benzene, STO-3G) with a never-cancellable token, a manual source,
and a timed source. Use the same thread count and profile for comparisons:

```sh
RAYON_NUM_THREADS=2 cargo bench -p rustiq-chem-core --features bench --bench cancellation_timings
```

The benchmark prints per-round CSV timings for the calculation, ERI
construction and SCF iterations, and checks convergence, energy and iteration
count. Compare repeated medians; timings are not unit-test assertions.

To estimate the number of ERIs retained by the default Schwarz threshold without
allocating the ERI tensor, pass a basis-store directory, basis name, and XYZ file:

```sh
cargo bench --bench eri_screening_estimate --features bench -- tests/data/reference/RustiQ/basis_sets cc-pvdz samples/h2o/h2o.xyz
```

The reported sparse value and index sizes estimate the proposed prefix-compressed
representation; they are not allocations or a total peak-memory estimate. Pair
expansions and Schwarz bounds are still computed, and no SCF calculation runs.

The basis construction benchmark prepares shells outside timed iterations and
measures basis construction separately from parsing and integral evaluation.
It covers spherical shells through angular momentum 10 and benzene/def2-TZVPD.

The MP2 benchmark compares the dense AO-to-MO transformation and correlation
energy evaluation with the production memory-blocked path on deterministic
synthetic RHF inputs. Each blocked case is constrained to process occupied
orbitals in at least two blocks, even when the requested memory budget could fit
one block. `RUSTIQ_MP2_MEMORY` sets an upper cap; each case may use a smaller
budget to force multiple blocks. AO dimensions must be at least 6. It checks that
both paths produce matching energies before timing
them, and records the selected block size, block count, workspace budget, and
estimated temporary workspace. Input and ERI construction remain outside the
measured iterations. These synthetic inputs benchmark the contraction code;
they are not molecular calculations or scientific accuracy validation.
`RUSTIQ_MP2_MEMORY`, `RUSTIQ_MP2_SIZES` (comma-separated AO dimensions), and
`RAYON_NUM_THREADS` select the memory budget, AO dimensions, and thread count.
The ERI benchmark times repeated integral construction for the checked-in
molecular cases. By default it skips the larger ethanol and cholesterol cases;
set `RUSTIQ_BENCH_HEAVY=1` to include them. `RUSTIQ_BENCH_FILTER` selects cases
by name or geometry path, and `RUSTIQ_BENCH_BASIS_STORE` selects a basis store.
It reports compact ERI storage elements processed per second. This count is the
size of the compact representation; Schwarz screening may skip evaluations or
leave stored elements zero, so it is not a count of integrals evaluated per
second. Set `RUSTIQ_BENCH_PROGRESS=1` to compare the production ERI path
with and without an observer under the same settings. The observer consumes
events without writing terminal output.

```sh
RAYON_NUM_THREADS=4 RUSTIQ_BENCH_HEAVY=1 RUSTIQ_BENCH_FILTER=ethanol \
  RUSTIQ_BENCH_PROGRESS=1 cargo bench --bench eri_timings --features bench -- progress
```

The `eri_storage_allocation` benchmark compares Vec-then-Arc construction with
the exact-size-iterator Arc initialization path for identical compact tensor
sizes. It measures storage allocation and initialization only, not ERI
evaluation. Compare the same Criterion benchmark and compiler settings on both
revisions. The Miri
workflow targets a sequential unit test for the shared in-place initialization
helper, checking its initialization safety independently of Rayon scheduling.
Run the same check locally with nightly Rust:

```sh
rustup +nightly component add miri rust-src
cargo +nightly miri setup
cargo +nightly miri test -p rustiq-chem-core --lib test_in_place_storage_initialization_miri
```

The `eri_storage_memory` benchmark uses a counting global allocator in a
separate executable to report peak live heap bytes attributable to each
construction. It includes requested allocation sizes, not allocator overhead
or process RSS. It compares the same Vec-then-Arc and in-place storage paths.

The standard cases use 30 samples, a 2-second warm-up, and a 5-second
measurement target. Heavy ERI cases and MP2 cases with 48 or more AOs use
Criterion's minimum of 10 samples, a 1-second warm-up, and a 2-second target.
These are targets: Criterion may take longer to collect the requested samples,
especially when each calculation is expensive. Heavy ERI cases remain disabled
unless `RUSTIQ_BENCH_HEAVY=1` is set. Measurements are saved under
`target/criterion`.

Criterion baselines can be compared only between revisions that both use
Criterion and the same benchmark workload. The multiblock MP2 workload has a
new Criterion identifier, so its first run establishes a new starting point;
do not compare it with the previous single-block `mp2/blocked` measurements.
Legacy timing results also cannot be compared directly with Criterion measurements.
MP2 input construction is excluded from measured iterations. Keep CPU
architecture, Rayon thread count, build flags, enabled features, MP2 memory
budget, power settings, and benchmark environment variables consistent. Save a
baseline on the reference revision with the same workload, then compare from
the revision under test:

```sh
cargo bench --bench mp2_timings --features bench -- --save-baseline before
cargo bench --bench mp2_timings --features bench -- --baseline before
```

See the [MP2 benchmark source](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/benches/mp2_timings.rs)
and [ERI benchmark source](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/benches/eri_timings.rs).
Benchmarks provide performance measurements, not scientific validation.

### Generate reproducible reports

From the repository root, the scientific report reuses the canonical PySCF
reference cases and their absolute tolerances:

```sh
uv run --locked python tools/reference/report.py --output-dir target/scientific-report
```

It writes full precision results to `validation.json` and readable tables to
`validation.md`. In addition to the cases run by `pytest tools/reference`, it
includes the frozen-core MP2 variants exercised by those tests at 32 KiB and
512 MiB workspace budgets. Total HF energies and MP2 correlation energies are
reported separately. A case fails if either implementation does not converge,
an energy comparison exceeds its existing tolerance, or the UHF spin expectation
value misses its tolerance. Failed cases remain in the report, and the command
returns a nonzero status. The report records software versions, commit and
platform metadata so results can be compared across revisions.

Generate Criterion measurements and their report with:

```sh
cargo bench --features bench --bench eri_timings
cargo bench --features bench --bench mp2_timings
uv run --locked python tools/benchmarks/report.py
```

The report is written to `target/performance-report/benchmarks.json` and
`benchmarks.md`. To produce both reports on GitHub, open **Actions → Scientific
and performance report → Run workflow** on the selected branch or commit. The
workflow uploads `rustiq-scientific-performance-reports`; download that artifact
from the completed workflow run to inspect the Markdown and JSON files.

Criterion stores structured estimates in `target/criterion`; the benchmark
executables also write the case dimensions and configuration used by the report
generator there. The default runs include the small ERI cases and MP2 AO sizes
12, 24, and 48. To select a smaller local run or opt into the expensive ERI
cases, set `RUSTIQ_BENCH_FILTER`, `RUSTIQ_MP2_SIZES`, `RUSTIQ_MP2_MEMORY`, and
`RUSTIQ_BENCH_HEAVY` as described above. The report includes Criterion means
and confidence intervals. Its configured MP2 workspace is not measured peak
RSS, and synthetic MP2 cases do not model complete molecular calculations.
Results are machine-dependent; the on-demand GitHub Actions workflow starts
with one small ERI case and AO sizes 12 and 24. To run heavy ERI cases, select
**Include the heavy ERI cases** and choose an ERI filter that matches those cases.
The checkbox enables `RUSTIQ_BENCH_HEAVY=1`; it is disabled by default.

These reports provide numerical regression checks for selected cases. They do
not establish general chemical accuracy; see the [scientific scope](../scientific-scope.md)
for the limits of HF, MP2, and numerical agreement. Equal numeric convergence
thresholds do not mean that RustiQ and PySCF use identical convergence tests.

### Independent AO integral validation

The parameterized Cargo tests
`integral_reference_tests::export_integral_validation::case_N` compare
production overlap (S), kinetic (T), nuclear attraction (V), and
Hcore = T + V matrices with versioned PySCF 2.14.0 fixtures. It compares every
matrix entry and every unique unscreened electron-repulsion integral (ERI),
in chemists' notation. No Python installation is needed for Cargo tests.
The cases are H2/STO-3G (2 AOs), H2O/STO-3G (7), H2O/6-31G (13), and
H2O/cc-pVDZ with spherical 5D (24) and Cartesian 6D (25) functions. The
Cartesian cc-pVDZ water case is also rotated by 0.37 radians around the
normalized (1, 2, 3) axis with RustiQ's `Geometry::rotate`; its independently
generated PySCF reference uses the same Rodrigues rotation. This checks the
Cartesian integrals with coordinates spanning all three Cartesian axes.

All families use an absolute tolerance of 1e-10 in each family’s units, with no relative
acceptance criterion. Measured maxima on these cases are below 9e-14; the
threshold leaves margin for floating-point accumulation and platform differences
in contracted Hermite/Boys evaluation while remaining below the 1e-8 scale that
would require investigation. Relative errors are diagnostic only and are reported
for reference magnitudes at least 1e-8. Reports include dimensions, counts, RMS
and maximum absolute error, exceedance counts, and the five largest discrepancies
with zero-based AO indices and full precision values. For S the units are
dimensionless; T, V, Hcore, and ERIs are in atomic units of energy.

The fixtures are generated independently by PySCF/libcint from the same raw
checked-in Basis Set Exchange (BSE) JSON exponents and contraction coefficients,
not from RustiQ's normalized primitives. PySCF interprets and normalizes those
coefficients independently. This avoids differences in rounded packaged basis
sets. Geometry is converted from the checked-in Angstrom XYZ files to Bohr using
0.529177210903 Angstrom/Bohr (CODATA 2018), then supplied explicitly in Bohr.
The JSON metadata records source hashes, PySCF version, AO permutation, units,
layout, and each numerical array hash. Cargo rejects changed source inputs or
array contents; pytest also regenerates every reference array and checks it
within 1e-13 absolute units. Regeneration never reads RustiQ integral values.

RustiQ retains atom, BSE shell, and contraction order; PySCF stably sorts shells
by angular momentum. Within each p shell RustiQ uses z,y,x versus PySCF x,y,z.
The real spherical d order and phases agree: xy, yz, (2zz−xx−yy), xz, (xx−yy),
with normalized polynomial combinations. Cartesian order is reversed:
RustiQ zz,yz,yy,xz,xy,xx versus PySCF xx,xy,xz,yy,yz,zz. The mapping is constructed
from these conventions, never fitted to integral values. PySCF's Cartesian d
functions have radial normalization: multiply its xx,yy,zz functions by
sqrt(5/(4π)) and xy,xz,yz by sqrt(15/(4π)) to obtain unit-normalized monomials.
These factors follow from angular integrals of squared monomials, 4π/5 and
4π/15, respectively. The reference generator checks the resulting unit overlap
diagonals. A separate analytic coefficient test compares the spherical d
polynomials with PySCF’s Cartesian-to-spherical transformation, checking phases
that the planar water geometry alone cannot distinguish. This positive diagonal scaling has condition number sqrt(3); there
is no fitted rotation or phase adjustment. The Cartesian extension changes only
the in-memory shell representation, preserving every source exponent and
coefficient and leaving fixtures and production defaults unchanged.
See the authoritative [PySCF basis construction source](https://pyscf.org/_modules/pyscf/gto/mole.html)
and [integral interface](https://pyscf.org/_modules/pyscf/gto/moleintor.html).

Reproduce the independent comparisons and verify the fixtures:

```sh
cargo test -p rustiq-chem-core --lib integral_reference_tests
nix develop .#mini-pyscf --command pytest tools/reference
# Equivalent non-Nix workflow:
uv run --locked pytest tools/reference
# Intentionally regenerate versioned NumPy arrays and provenance:
uv run --locked python tools/reference/integrals.py --regenerate
# Write the detailed integral-only machine-readable report:
uv run --locked python tools/reference/integrals.py --report target/integrals.json
```

NumPy writes individual `.npy` fixtures; Rust reads them directly
through the existing persistence readers backed by `npyz`. Matrices have
two-dimensional shapes and Fortran (column-major) storage. ERIs use lower triangular AO pairs i≥j, followed by lower
triangular pairs of pairs p≥q, with pair index i(i+1)/2+j. No full four-index
tensor is allocated. The scientific report above includes an independent AO
integral section and full precision JSON diagnostics. Harness failures are
reported as failures, not omitted.

The default CLI test suite checks native stored ERI archive reuse and split
post-SCF runs. The all-features build selects the experimental stored ERI
backend. Its CLI tests check that incompatible AO ERIs are recomputed and
skip cases that require native stored ERI reuse.

The same reference suite also builds the native and `experimental-stored-integral`
configurations separately and compares every compact AO ERI for those cases at
an absolute tolerance of `1e-10` Hartree. Run only this comparison with
`uv run --locked pytest tools/reference/test_eri_backends.py`. Both builds also
check the checked-in PySCF arrays.

Three forms of evidence remain distinct: independent integral comparisons
check agreement with libcint; internal eightfold compact reconstruction checks
validate storage symmetry; end-to-end HF/MP2 comparisons validate selected
calculations. The compact reconstruction check is algebraic and does not
independently recompute eight permutations. Existing Schwarz screening tests
remain separate; this accuracy test passes `None` to the production threshold
interface and does not change default screening. Successful checks establish
agreement only for these geometries, contractions, s/p functions, and spherical
and Cartesian d functions. They do not establish correctness for higher angular
momenta, extreme exponents, arbitrary geometries, or basis completeness.

## Synthetic f and g integral comparisons

In the PySCF development environment described in the [reference README](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/tools/reference/README.md),
the reference suite compares single-center helium f and g primitive shells with
PySCF. It checks all overlap, kinetic, nuclear attraction, and electron
repulsion integrals with absolute tolerance `10^-10`. It also compares AO
values at three nonsymmetric points to check real-harmonic order and phases.
Each shell uses the same exponent in both programs. These symmetric,
single-center examples do not independently establish behavior for arbitrary
multicenter geometries or angular momenta above g. Separate synthetic helium
RHF cases combine one s primitive with one f or g shell and compare converged
total energies and full overlap rank with PySCF to an absolute tolerance of
`1e-10` Hartree.

```sh
OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1 RAYON_NUM_THREADS=2 \
  pytest tools/reference/test_integrals.py tools/reference/test_compare_pyscf.py -k synthetic
```

## Benzene def2-TZVPD reference

From the repository root in the PySCF development environment, build the
release binary and opt in to the benzene comparison. Outside that environment,
prefix `pytest` with `uv run --locked` after installing uv and its Python
dependencies as described in the reference README.

```sh
cargo build --release --locked
OMP_NUM_THREADS=3 OPENBLAS_NUM_THREADS=1 RAYON_NUM_THREADS=8 \
  RUSTIQ_TEST_HEAVY=1 RUSTIQ_BIN="$PWD/target/release/rustiq" \
  pytest tools/reference/test_compare_pyscf.py -k benzene
```

Both programs use the same checked-in geometry and Basis Set Exchange
contractions. PySCF independently builds the spherical basis and uses the full
generalized eigenproblem. Its default absolute overlap cutoff would omit one
direction that RustiQ retains with its relative cutoff. The sample starts from
the core Hamiltonian and uses a convergence threshold of `1e-6` for the energy
change and SCF residual. PySCF uses its MINAO guess, an energy convergence
threshold of `1e-8` Hartree, and a gradient threshold of `1e-7`. The test requires both
RHF calculations to converge and retain all 276 basis directions. It compares
the total RHF energies, including nuclear repulsion, with an absolute tolerance
of `1e-8` Hartree. The comparison exercises spherical f functions for this
geometry and basis.

RustiQ converged in 15 iterations to `-230.78423337920350` Hartree, and
PySCF 2.15.0 converged in 11 iterations to `-230.78423337921848` Hartree. The absolute
difference was `1.50e-11` Hartree. The RustiQ verification run reused the
two-electron integrals from an earlier calculation on the same inputs for
geometry, basis, and screening. A separate fresh run of the command above
passed in 33 minutes 19 seconds on an Intel Core i7-8700, including PySCF and
artifact writing. Runtime depends on hardware and thread settings.
