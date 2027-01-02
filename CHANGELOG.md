# Changelog

All notable changes to RustiQ are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Cooperative cancellation deadlines through `CancellationTokenSource::with_timeout`,
  without a controller thread, on native and JavaScript-hosted WebAssembly.
  ([#387](https://github.com/mveril/RustiQ/pull/387))

### Changed

- Generalize the internal Pulay DIIS extrapolation engine for reuse by future
  SCF models while keeping the Hartree–Fock residual and spin-channel
  combination conventions. ([#382](https://github.com/mveril/RustiQ/pull/382))
- Upgrade the embedded Nickel frontend to 0.20.0, replacing Malachite with
  Dashu. The CLI continues to include LGPL-licensed `ansi_colours`.
  ([#358](https://github.com/mveril/RustiQ/issues/358))
- Share the requested HF method, coordinate units, integral strategy, and memory
  percentage between the core and input APIs through the internal
  `rustiq-chem-types` crate, retaining the existing type re-exports and
  the core's non-exhaustive enums. Matches on the input crate's shared enums
  now also require a wildcard arm. HF method resolution remains in the core.
  ([#403](https://github.com/mveril/RustiQ/pull/403))

### Deprecated

- `HfMethod::resolve(&molecule)` remains available as a compatibility method
  forwarding to `rustiq_core::config::resolve_hf_method(method, &molecule)`.
  Prefer the new function for new code. `HfConfig::resolve_method(&molecule)`
  is unchanged.
  ([#403](https://github.com/mveril/RustiQ/pull/403))

## [0.1.0-beta.3] - 2026-12-28

### Added

- Integral-direct RHF and UHF alongside conventional stored HF, with explicit
  strategy selection and memory-aware automatic selection. Direct HF avoids
  storing the complete AO electron-repulsion integral (ERI) tensor.
  ([#322](https://github.com/mveril/RustiQ/pull/322))
- Stored density-fitted Coulomb and exchange (DF-JK) for RHF and UHF, with an
  explicitly selected auxiliary basis and bounded integral workspace.
  Portable bundles retain the resolved auxiliary basis and HF orbitals.
  ([#330](https://github.com/mveril/RustiQ/pull/330))
- Conventional on-demand, occupied-block MP2 following direct or density-fitted
  HF, including restored references without stored AO ERIs.
  ([#327](https://github.com/mveril/RustiQ/pull/327),
  [#330](https://github.com/mveril/RustiQ/pull/330))
- Automatic, fixed and integer percentage-based memory budgets (1–100%) for AO
  ERIs and MP2 workspace. Oversized stored ERI allocations, cache entries and
  bundle payloads are rejected through typed resource errors rather than
  attempting unchecked allocation.
  ([#314](https://github.com/mveril/RustiQ/pull/314),
  [#329](https://github.com/mveril/RustiQ/pull/329))
- Real spherical Gaussian functions through angular momentum 10. Cartesian
  Gaussian shells remain supported through angular momentum 15.
  ([#257](https://github.com/mveril/RustiQ/pull/257))
- Standard Molden export of real spherical f and g shells, with explicit
  normalization and AO ordering. The opt-in `molden-extended` CLI format and
  `ExportFormat::MoldenExtended` Rust API also support spherical h using a
  nonstandard extension.
  ([#374](https://github.com/mveril/RustiQ/pull/374))
- A standalone `rustiq-chem-input` package for shared TOML/Nickel resolution,
  validated and editable calculation records, diagnostics and checked
  serialization. The scientific core exposes the optional `input` feature;
  without it, the core does not depend on the input crate or Nickel.
  ([#299](https://github.com/mveril/RustiQ/pull/299))
- Cooperative cancellation through `CancellationTokenSource`,
  `CancellationToken` and `ExecutionContext` during preparation, RHF, UHF,
  MP2 and archived post-SCF execution. A completed HF result can be recovered
  if subsequent MP2 work is interrupted.
  ([#301](https://github.com/mveril/RustiQ/pull/301))
- CLI cancellation with Ctrl+C (exit code 130), preserving completed batch
  results. A second Ctrl+C forces exit.
  ([#301](https://github.com/mveril/RustiQ/pull/301))
- Detailed AO ERI progress events and an interactive terminal progress bar.
  Reused integrals, JSON and redirected output do not display the bar.
  ([#313](https://github.com/mveril/RustiQ/pull/313))
- Optional experimental stored ERI backend based on `integral` 0.4.3,
  enabled by the `experimental-stored-integral` feature, with explicit
  artifact provenance and compatible-cache checks.
  ([#325](https://github.com/mveril/RustiQ/pull/325))
- Core and input WebAssembly tests in Node.js and headless Chrome, including
  seeded and unseeded sampling, input validation, in-memory scientific
  computations and timing.
  ([#347](https://github.com/mveril/RustiQ/pull/347),
  [#351](https://github.com/mveril/RustiQ/pull/351),
  [#353](https://github.com/mveril/RustiQ/pull/353),
  [#355](https://github.com/mveril/RustiQ/pull/355))
- Reproducible benchmarks for the shared SCF driver, Schwarz-screening
  feasibility and comparison of stored and direct integral backends.
  ([#308](https://github.com/mveril/RustiQ/pull/308),
  [#320](https://github.com/mveril/RustiQ/pull/320),
  [#322](https://github.com/mveril/RustiQ/pull/322),
  [#325](https://github.com/mveril/RustiQ/pull/325),
  [#330](https://github.com/mveril/RustiQ/pull/330))
- Example inputs for large-molecule DF-JK calculations, including the two
  chorismic-acid geometries reported in #302 and #303, and small RHF/UHF
  density-fitting examples.
  ([#322](https://github.com/mveril/RustiQ/pull/322),
  [#330](https://github.com/mveril/RustiQ/pull/330))
- Practical manual guides for choosing integral strategies on larger molecules
  and embedding RustiQ in Rust applications, with runnable input, execution,
  progress, cancellation and timeout examples.
  ([#362](https://github.com/mveril/RustiQ/pull/362),
  [#363](https://github.com/mveril/RustiQ/pull/363))
- Rustdoc feature-availability badges for the public core and input libraries
  on docs.rs, with API documentation built for all public non-benchmark
  core features, including direct SCF, density fitting and the experimental
  stored integral backend. The CLI remains excluded from Rustdoc publication.
  ([#375](https://github.com/mveril/RustiQ/pull/375),
  [#376](https://github.com/mveril/RustiQ/pull/376))

### Changed

- Share the SCF iteration driver across RHF and UHF and decouple Fock
  construction from stored integral representations.
  Separate the method-independent SCF driver and progress events from
  Hartree–Fock-specific implementations, preparing the internal structure for
  additional SCF methods without changing public API paths or numerical behavior.
  ([#251](https://github.com/mveril/RustiQ/pull/251),
  [#321](https://github.com/mveril/RustiQ/pull/321),
  [#366](https://github.com/mveril/RustiQ/pull/366))
- Rust API: prefer the context-aware execution, preparation and HF methods.
  `execute_with_events()`, `prepare_with_events()` and `run_hf_with_events()`
  are deprecated and scheduled for removal in beta.4. Detailed construction
  progress can be disabled independently of other calculation events.
  ([#301](https://github.com/mveril/RustiQ/pull/301),
  [#313](https://github.com/mveril/RustiQ/pull/313))
- Rust API: HF solution ERI accessors return `Option<&CompactEri>`, since a
  direct or density-fitted reference need not contain stored AO ERIs.
  ([#322](https://github.com/mveril/RustiQ/pull/322),
  [#330](https://github.com/mveril/RustiQ/pull/330))
- Rust API: use fallible `CompactEri::try_zeroed`, `try_make_mut` and
  `try_set` instead of the unbudgeted constructor and mutable indexing.
  Shared clones remain cheap; detaching storage is explicit and fallible.
  ([#314](https://github.com/mveril/RustiQ/pull/314))
- Rust API: `rustiq_core::config::MemoryLimit::resolve()` now returns a
  `Result`; handle discovery errors when resolving a percentage. Exhaustive
  matches on `rustiq_input::MemoryLimit` must handle `Percentage`.
  ([#329](https://github.com/mveril/RustiQ/pull/329))
- JSON results: conventional calculations retain schema V1; density-fitted
  calculations report representation, backend and auxiliary basis using
  schema V2. A batch containing a V2 result uses batch schema V2, with
  individual result versions preserved.
  ([#330](https://github.com/mveril/RustiQ/pull/330))
- Portable bundles retain container V1. Density-fitting requests,
  non-default integral strategies, explicit AO ERI budgets and percentage
  MP2 budgets use request V2. DF-JK also uses resolved calculation snapshot V2.
  New converged HF orbital artifacts record their actual integral backend
  using artifact V2. Readers still accept existing V1 records, but older
  V1-only readers cannot use the new V2 records. The manual clarifies that
  AO ERIs are retained only when available, and that direct and density-fitted
  references can regenerate conventional integrals for subsequent MP2.
  ([#314](https://github.com/mveril/RustiQ/pull/314),
  [#322](https://github.com/mveril/RustiQ/pull/322),
  [#327](https://github.com/mveril/RustiQ/pull/327),
  [#329](https://github.com/mveril/RustiQ/pull/329),
  [#330](https://github.com/mveril/RustiQ/pull/330),
  [#365](https://github.com/mveril/RustiQ/pull/365))
- Native PySCF comparisons now run release binaries instead of debug builds,
  including the separate experimental backend comparisons, without reducing
  the test cases or relaxing numerical tolerances.
  ([#352](https://github.com/mveril/RustiQ/pull/352))

### Fixed

- Correct Basis Set Exchange ECP coefficient deserialization; ECP calculations
  themselves remain unsupported.
  ([#316](https://github.com/mveril/RustiQ/pull/316))
- Preserve the original real spherical d component representation so existing
  scientific identities, stored-ERI caches and compatible HF artifacts remain
  usable.
  ([#257](https://github.com/mveril/RustiQ/pull/257))
- Use portable timing on JavaScript-hosted WebAssembly while retaining
  `std::time` on native and WASI targets.
  ([#353](https://github.com/mveril/RustiQ/pull/353))
- Keep native memory discovery out of WebAssembly builds. On unsupported
  platforms, automatic memory budgeting falls back to 512 MiB and percentages
  that cannot be resolved return an error.
  ([#355](https://github.com/mveril/RustiQ/pull/355))
- Stage the vendored corresponding-source archive outside cargo-dist’s output
  directory to avoid empty source archives during packaging.
  ([#249](https://github.com/mveril/RustiQ/pull/249))

### Validation

- Extend independent PySCF comparisons to higher angular momentum integrals,
  stored and direct RHF/UHF, blocked MP2, and density-fitted HF with conventional
  MP2. Exercise fresh and restored references, including backend provenance.
  ([#257](https://github.com/mveril/RustiQ/pull/257),
  [#322](https://github.com/mveril/RustiQ/pull/322),
  [#325](https://github.com/mveril/RustiQ/pull/325),
  [#327](https://github.com/mveril/RustiQ/pull/327),
  [#330](https://github.com/mveril/RustiQ/pull/330))
- Add native and WebAssembly regression coverage for cancellation, resource
  admission, and portable input and execution APIs.
  ([#299](https://github.com/mveril/RustiQ/pull/299),
  [#301](https://github.com/mveril/RustiQ/pull/301),
  [#314](https://github.com/mveril/RustiQ/pull/314),
  [#347](https://github.com/mveril/RustiQ/pull/347),
  [#353](https://github.com/mveril/RustiQ/pull/353),
  [#355](https://github.com/mveril/RustiQ/pull/355))
- Validate spherical f and g Molden exports against PySCF orbital and density
  reconstruction, and the spherical h extension with IOData and independent
  numerical reconstruction. Verify that standard Molden rejects spherical h.
  ([#374](https://github.com/mveril/RustiQ/pull/374))
- Selected develop-based DF-JK comparisons are documented in
  [#312](https://github.com/mveril/RustiQ/issues/312). Both reported
  chorismic-acid cases converged with DF-JK; these measurements are not
  qualification of a final release binary or validation in Molchanica.

### Known Limitations

- DF-JK requires a suitable explicit auxiliary basis and introduces a
  fitting approximation. Portable bundles do not persist fitting factors;
  these are regenerated when needed. MP2 after fitted HF uses conventional
  on-demand integrals.
- The experimental stored integral engine is not included in standard
  binaries. Memory budgets are estimates, not process-wide RSS limits.
- Standard Molden export supports Cartesian s through g and real spherical d
  through g shells. Spherical h requires `molden-extended` and a compatible
  reader; general Molden reader compatibility is not guaranteed for this
  nonstandard extension. Cartesian h and higher, spherical i and higher,
  and mixed Cartesian/spherical conventions for angular momentum d and above
  remain unsupported by the exporter. Numerical reference coverage does not
  extend to every angular momentum supported by the scientific engine.
- WebAssembly work establishes partial core and input compatibility. A
  browser application, JavaScript public bindings, native-style filesystem
  persistence and WebAssembly multithreading are not shipped.
- Nickel evaluation is intended for trusted inputs with filesystem access;
  the standalone scientific core can be used without Nickel.
- RustiQ remains experimental scientific software; independently validate
  results. Strong correlation and small MP2 denominators can limit accuracy.

## [0.1.0-beta.2] - 2026-12-01

### Added

- Persist converged RHF and UHF solutions in portable `.rustiq` calculation bundles, alongside reusable AO electron-repulsion integrals.
- Restore compatible converged HF references and run Post-SCF calculations without repeating SCF.
- Execute MP2 campaigns from portable bundles containing multiple calculations, with individual outcomes and export of successful entries.
- Export saved molecular orbitals to Molden, including orbital energies, occupations, and unrestricted alpha and beta spin channels.
- Generate Nickel calculation configurations directly with `rustiq init`.
- Provide structured diagnostic codes and actionable error details in terminal and JSON reports.
- Introduce a reusable, typed artifact persistence and restoration API in `rustiq-chem-core`.
- Add standalone scientific tutorials covering water RHF and MP2, the hydroxyl radical, and benzene frontier orbitals.
- Introduce a scientific onboarding guide covering calculation workflows, result interpretation, independent molecular configurations, and reproducible Nickel basis-set studies.
- Include reproducible Jmol visualization scripts and rendered benzene HOMO and LUMO figures in the manual.

### Changed

- Improve portable bundle verification with per-artifact outcomes, structured JSON summaries, and strict verification.
- Unify calculation selection across bundle-related CLI commands.
- Apply consistent overwrite protection to generated files and portable bundles.
- Stream artifact serialization and avoid retaining unnecessary decoded artifact values in memory.
- Improve diagnostic reporting for failed and non-converged calculations.
- Extend version 1 JSON diagnostic schemas. Consumers validating new reports against older strict schemas may need to update their schemas.

### Fixed

- Support portable relative geometry paths and native absolute paths in TOML and Nickel configurations, including paths across separate Windows drives. Prefer `/` separators in relative paths; `rustiq init` generates relative paths when possible.
- Improve binary release asset publication and distribution reliability.

### Security

- Use crates.io Trusted Publishing for both workspace crates via GitHub Actions
  OIDC and short-lived publishing tokens, eliminating the need for a long-lived
  registry publishing secret.

### Validation

- Extend independent PySCF reference comparisons and regression coverage for HF and MP2 workflows.
- Verify numerical agreement between fresh and restored-reference MP2 calculations.
- Validate Molden orbital export against independent reference data for selected systems.
- Exercise nine documented scientific workflows using the actual executable and manual extracted from each release archive.
- Validate release packages on all six supported native targets: Linux, macOS, and Windows on x86-64 and ARM64.
- Verify archive integrity, relocated execution, offline manual availability, scientific results, portable bundle reuse, and documented diagnostic behavior.

### Known Limitations

- RustiQ remains experimental scientific software. Independently validate results before drawing research conclusions.
- Electronic-structure methods remain limited to RHF, UHF, and MP2.
- Geometry optimization, density functional theory, vibrational frequencies, and excited-state methods are not implemented.
- Saved converged HF references support Post-SCF execution, but interrupted SCF calculations cannot be resumed from partial states.
- MP2 results must be retained through numerical reports; portable bundles do not yet persist MP2 results.
- Molden export supports Cartesian s through g and real spherical d shells, subject to basis-representation compatibility checks.
- Effective core potentials and spherical Gaussian functions above d angular momentum remain unsupported.
- The MP2 workspace budget does not limit total process memory.
- Scientific validation covers selected reference systems and does not establish universal numerical accuracy.

## [0.1.0-beta.1] - 2026-11-12


### Added

- Restricted Hartree–Fock (RHF) and unrestricted Hartree–Fock (UHF), with
  automatic reference selection from electron count and spin multiplicity.
- RHF-MP2 and UHF-MP2 correlation energies from converged HF references,
  optional frozen occupied orbitals, and blocked integral transformations with
  a configurable workspace budget.
- Configurable SCF iteration limits, convergence thresholds, initial guesses,
  and DIIS acceleration, with optimal damping safeguards and convergence,
  overlap-rank, and UHF spin-contamination diagnostics.
- Gaussian basis-set import, listing, removal, and optional online downloads
  from Basis Set Exchange, with Cartesian and supported spherical functions.
- XYZ geometry input with Angstrom or Bohr calculation units, molecular charge
  and multiplicity, plus geometry inspection, translation, rotation, centering,
  and orientation tools.
- TOML single-calculation inputs and native Nickel configurations with shared
  defaults, validation, imports, and composition. Nickel batches execute
  sequentially and retain ordered per-calculation outcomes.
- The `rustiq` CLI for input generation and calculation execution, versioned
  JSON calculation and batch output, and exit codes for convergence outcomes.
- Optional local caching of atomic-orbital electron-repulsion integrals
  (AO ERIs), with cache listing and removal commands.
- Portable `.rustiq` bundles containing one or more calculation input snapshots,
  basis data, and supported AO ERIs; bundle creation, inspection, integrity
  verification, read-only reuse, and direct reruns without original input files.
- A reusable `rustiq-chem-core` Rust library with typed calculation preparation,
  execution, and HF solution APIs.
- Binary release packaging for Linux, macOS, and Windows on x86_64 and ARM64,
  with SHA-256 checksums, license notices, and corresponding dependency sources;
  installation from a checkout through Cargo and Nix packages.
- An offline HTML manual bundled with binary archives and Nix packages,
  accessible through `rustiq docs`; Cargo-only installations use the online
  manual. Manpage and shell-completion generators are enabled by default.

### Known Limitations

- RustiQ is experimental quantum chemistry software. Scientific validation
  covers selected reference cases and does not guarantee research-grade
  correctness; independently validate results against established packages.
- Electronic-structure methods are limited to Hartree–Fock and MP2. DFT,
  geometry optimization, and vibrational frequencies are not implemented.
- Effective core potentials and spherical Gaussian functions above d angular
  momentum are unsupported. Basis availability does not imply validation.
- Portable `.rustiq` bundles do not persist converged HF solutions, partial SCF
  states, DIIS history, or MP2 results. Archive reruns start fresh SCF
  calculations, potentially reusing compatible stored AO integrals.
- The MP2 workspace budget does not bound total process memory; AO integral
  storage can still grow rapidly with basis size.

[Unreleased]: https://github.com/mveril/RustiQ/compare/v0.1.0-beta.3...HEAD
[0.1.0-beta.3]: https://github.com/mveril/RustiQ/releases/tag/v0.1.0-beta.3
[0.1.0-beta.1]: https://github.com/mveril/RustiQ/releases/tag/v0.1.0-beta.1
[0.1.0-beta.2]: https://github.com/mveril/RustiQ/releases/tag/v0.1.0-beta.2
