# Roadmap

RustiQ aims to demonstrate that quantum-chemistry software can be modern,
cross-platform, typed, tested, inspectable, and pleasant to extend without
sacrificing scientific correctness or architectural clarity.

This document is the project-level roadmap. Detailed requirements, acceptance
criteria, and implementation notes remain in their dedicated GitHub issues and
pull requests.

## Architectural principles

The roadmap follows a few boundaries that should remain stable as the project
grows:

- `rustiq-chem-core` owns scientific domain types, calculation preparation,
  execution, and scientific invariants. Standalone core builds must not require
  TOML, Nickel, terminal presentation, or application-directory policy. The
  optional `input` feature enables interoperability with `rustiq-chem-input`.
- User-facing configuration is normalized before entering the scientific
  pipeline. A frontend may resolve one calculation or several calculations, but
  the core still operates on individual scientific calculations.
- TOML remains a readable single-calculation format. Nickel is the programmable
  configuration layer for composition and batch generation.
- The active local cache and portable `.rustiq` files are separate products:
  the cache is disposable machine-local execution policy, while `.rustiq` is a
  durable scientific artifact.
- Portable persistence is snapshot-oriented and typed. Numerical code consumes
  Rust domain objects rather than arbitrary archive paths or mutable key/value
  state.
- Original input files are optional opaque provenance. They are useful for
  inspection and diagnostics but never define scientific identity.
- Reuse compatibility is evaluated per scientific artifact and per calculation.
  A portable bundle must not become all-or-nothing merely because several
  artifacts or several calculations are stored together.
- Publication of portable state is transactional: a complete validated snapshot
  is written before it becomes visible at its destination.

## Current baseline

RustiQ currently provides:

- TOML and native Nickel inputs with embedded contracts/defaults, composition,
  imports, and source-aware configuration diagnostics;
- sequential Nickel and portable-bundle batch execution with ordered
  per-calculation results and errors;
- XYZ geometries, geometry inspection and transformations;
- local and optional online basis-set management, with Cartesian and supported
  spherical Gaussian basis functions;
- RHF and UHF with optional DIIS, plus RHF-MP2 and UHF-MP2;
- blocked AO-to-MO MP2 transformations with explicit workspace planning;
- shared RHF/UHF SCF iteration driver, cooperative cancellation, and AO ERI
  progress reporting;
- fallible, budget-aware dense AO ERI allocation and artifact loading;
- independently buildable `rustiq-chem-input` library shared with the CLI;
- reusable scientific input preparation through `CalculationRequest` and
  `PreparedCalculation`;
- optional directory-backed local AO ERI reuse;
- portable V1 multi-calculation `.rustiq` bundles with typed request/resolved
  snapshots, integrity checks, and atomic publication;
- CLI bundle creation, read-only reuse, inspection, payload verification,
  explicit same-path replacement, and direct archive reruns;
- versioned calculation, batch, and artifact-inspection JSON contracts;
- unit, integration, sample, persistence-interoperability, and PySCF reference
  checks with explicit case-specific tolerances;
- Criterion ERI/MP2 benchmarks and reproducible scientific/performance reports;
- binary release and packaging-smoke workflows for six Linux, macOS, and
  Windows targets, plus a separate crates.io publishing workflow;
- an mdBook manual and Cargo, Nix, and Dev Container contributor workflows.

Portable bundles can save converged RHF and UHF orbitals. Post-SCF execution
restores compatible references for MP2, and Molden export uses the saved
orbitals. Partial SCF state and DIIS history are future work. Direct archive
execution starts a fresh HF calculation.

The [manual](docs/src/SUMMARY.md), [CLI reference](docs/src/reference/cli.md),
[schemas](schemas), and [persistence specification](docs/persistence-format-v1.md)
describe implemented behavior. Issue and pull-request descriptions may retain
historical proposals; shipped code, contracts, and tests establish availability.

## Delivered architecture milestones

### Portable persistence V1 — delivered (#88)

The non-empty, multi-calculation ZIP/ZIP64 container, typed snapshots, AO ERI
artifacts, interoperability checks, and atomic publication are implemented.
Each calculation has its own scientific state and artifact compatibility;
source order and shared input provenance do not define a batch scientific
identity. A single calculation is the ordinary one-entry container case.

The [persistence specification](docs/persistence-format-v1.md) owns the wire
layout, calculation identifiers, versioning, validation, and Rust APIs. Future
artifact representations should extend those contracts rather than duplicate
them in the roadmap. The local disposable cache remains separate from a
portable scientific snapshot.

### Canonical Nickel configuration frontend — delivered (#94)

The migration was delivered by #99, #100, #101, and #103. TOML and native `.ncl`
inputs share Nickel defaults, contracts, and normalization into a non-empty
`Input` collection. Nickel evaluates in-process; no external Nickel
executable is needed. The CLI executes calculations sequentially, retaining
ordered per-entry outcomes after recoverable failures.

```text
.toml ----\
          +--> Nickel resolution --> Input
.ncl  ----/                         Vec<CalculationConfig>
                                            |
                                            v
                              individual rustiq-core calculations
```

Imports follow Nickel semantics; geometry paths resolve relative to the
top-level input. Nickel owns frontend structure and defaults, while the core
also enforces scientific invariants for direct API consumers.

The nested-record contract workaround discovered during the migration remains
private to the frontend. Its current rationale and removal conditions are
maintained in the [Nickel schema README](crates/rustiq-input/src/nickel/README.md).

### Portable artifacts in execution and the CLI — delivered (#108)

The normal TOML/Nickel execution path now selects compatible AO ERIs in this
order:

```text
explicit --reuse .rustiq
        |
        v
enabled local cache
        |
        v
computation
```

The CLI supports `run INPUT --artifact result.rustiq`,
`run INPUT --reuse previous.rustiq`, `artifact inspect`, `artifact verify`, and
`run previous.rustiq`. Explicit same-path reuse/output publishes a replacement
snapshot transactionally. Compatibility decisions remain independent for each
calculation in a Nickel batch; output represents the current requested
collection rather than accumulated history.

Direct bundle reruns reconstruct archived resolved inputs and basis data,
without requiring the original runfile, geometry file, or local basis store.
They run fresh HF/MP2 calculations, reusing compatible stored AO ERIs when
present and computing them otherwise. The [portable bundle guide](docs/src/user-guide/portable-bundles.md)
owns the runnable workflows and their restrictions.

### Validation, performance, documentation, and release infrastructure — delivered baseline

Selected RHF, UHF, RHF-MP2, and UHF-MP2 cases are compared against pinned PySCF.
Frozen-orbital and MP2 workspace variants are included, and report generation
records full precision results, tolerances, versions, and execution metadata
(#121). Criterion benchmarks cover ERI and MP2 operations (#117), including a
guaranteed multiblock MP2 workload (#125).
See [reference comparisons](tools/reference/README.md) and
[performance reporting](docs/src/development/contributing.md#generate-reproducible-reports).

Binary release workflows (#119) and native packaging rehearsals (#120, #122,
#123) cover Linux, macOS, and Windows on x86_64 and ARM64. They provide release
infrastructure and packaging checks; availability of published versions is
shown on [GitHub Releases](https://github.com/mveril/RustiQ/releases).
The [release guide](docs/src/development/releasing.md) describes tag validation,
checksums, smoke verification, and separate crates.io publication.

The manual covers binary and source workflows, scientific limits, input/output
contracts, persistence, development, and verification (#113, #115, #124).
Existing validation and packaging checks establish a baseline for further work,
not research-grade scientific or universal platform guarantees.

## Release priorities before v0.1.0

### Beta 3 — Memory-bounded Hartree–Fock and embedding

The release gate is successful end-to-end execution of both reported Molchanica
HF cases on a 32 GB host (#302, #303, #312), with the original scientific inputs,
validated reference energies, bounded peak memory and measured runtime. Fixing
an allocation error alone is not sufficient. The existing native stored-ERI
path remains available.

- Delivered on `develop`: shared SCF driver (#251), reusable input library
  (#259), cancellation (#258), ERI progress (#134), and memory-budget diagnostics
  (#310). These are not claims of a published beta 3 release.
- Fix complete BSE basis loading (#315/#316).
- Decouple Fock construction and HF results from mandatory stored AO ERIs
  (#317); preserve existing scientific behavior and explicit post-SCF capabilities.
- Evaluate `integral` for direct, memory-bounded J/K (#318), validate RHF/UHF,
  cancellation, persistence, platform builds and the native embedding path.
  Fall back to an evidence-based alternative if the prototype cannot satisfy
  #312. Enable the validated path in supported standard distribution, not just
  experimental archives. No silent changes to screening or scientific settings.
- Keep HF-only results usable without an AO ERI tensor; MP2 or explicit ERI
  export must have a supported budgeted path or return a typed error.

The preliminary Schwarz feasibility experiment (#311) retained 99.3% and 95.2%
of quartets at `1e-12`; the latter estimate uses a temporary PySCF-derived basis
and needs exact-basis confirmation. About 85 GiB of values would remain for
#303, so sparse storage is no longer a beta 3 deliverable. Retain the estimator.

### Beta 4 — Extend scientific and input capabilities

High-spin ROHF (#277), programmable geometry/metadata (#252), and the broader
experimental stored-integral backend (#286, #307) remain planned. Reuse the
adapter from direct HF if validated, and reassess the value of a second stored
engine rather than committing to permanent dual maintenance.

### Beta 5 — Qualification and stabilization

Broader engine comparisons and adoption decision (#288), backend-independent
artifact contracts (#287), interoperability and public API qualification remain
planned. Reconsider sparse AO ERI storage (#311) only where measurements justify
its complexity; it is not required for the Molchanica gate. Follow the live
[GitHub milestones](https://github.com/mveril/RustiQ/milestones) for issue-level
scope. Release dates are provisional and qualification takes precedence.

## Remaining priorities

### 1. Persist restartable HF state (#79)

Converged RHF and UHF solutions are reusable by MP2. A future persistence
milestone is to define restart semantics for interrupted RHF and UHF runs
and determine what state is required to continue DIIS reproducibly.

### 2. Broaden scientific validation and reproducibility

Build on the existing reference suite and reports by prioritizing:

- broader RHF/UHF/MP2 comparisons across elements, basis conventions, charges,
  spin states, and difficult SCF cases;
- detailed numerical conventions for Gaussian normalization, integral
  ordering/symmetry, SCF, spin treatment, and MP2;
- additional versioned reference cases with explicit tolerances and provenance;
- reproducible SCF performance measurements alongside the existing ERI/MP2
  benchmarks;
- measured larger-calculation memory and performance characterization.

The [scientific scope](docs/src/scientific-scope.md) states the current coverage
and limits. Validation can reveal bugs or performance issues requiring targeted
implementation changes. Large new methods should not outrun the configuration,
persistence, resource, and public-API boundaries.

### 3. Stabilize embedding APIs and evaluate bindings

The reusable `rustiq-chem-core` Rust API and runnable examples already exist.
The current workspace contains the CLI, core and input crates; the Python tooling is
for reference validation and reporting, not a shipped Python binding package.

Future embedding work should:

- document API stability and migration expectations;
- develop Python bindings against the stabilized scientific API when there is
  a concrete use case;
- expose domain-native molecule, geometry, basis, HF, and MP2 operations;
- keep binding configuration ergonomic without duplicating the Nickel/TOML
  frontend internally;
- evaluate C bindings where a concrete embedding need exists.

### 4. Exercise release readiness and compatibility

The release workflows are implemented. Continue to:

- rehearse all configured native target archives and exercise published
  installation workflows;
- expand compatibility evidence beyond the GitHub-hosted runner environments;
- keep Cargo, Nix, and Dev Container workflows reproducible for contributors;
- publish compatibility and migration notes for persistent formats and public
  APIs;
- update release authentication when crates.io Trusted Publishing prerequisites
  are met, as described in the release guide.

Scientific validation, performance, documentation, and packaging work can
proceed alongside HF persistence when they preserve these boundaries.

## Parallel improvement tracks

The following work may progress alongside the architecture sequence when it
does not force premature abstractions:

- integral screening and batching improvements;
- SCF robustness work;
- memory-use reductions;
- profiling and release-build improvements;
- documentation and examples;
- reference-energy expansion;
- CLI accessibility and presentation improvements.

## Deferred architecture

### Modular online HTTP transport (#59)

Reqwest remains the current online basis-set transport. Do not introduce a
transport abstraction until a real consumer needs runtime independence,
multiple transports, or a non-Tokio implementation.

### Larger scientific scope

The following remain interesting future directions but are not immediate
architecture priorities:

- production DFT;
- geometry optimization and frequencies;
- larger correlated methods;
- GPU acceleration.

## Research-grade requirements

RustiQ should not be described as research-grade until it has:

- systematic validation against trusted reference implementations;
- documented tolerances and reference datasets;
- clear scientific convention documentation;
- reproducible performance benchmarks;
- stable input, persistence, and output contracts;
- defined restart/reuse semantics;
- broader method and basis-set coverage;
- release and interoperability testing across supported platforms.
