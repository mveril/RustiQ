# Changelog

All notable changes to RustiQ are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0-beta.3]

### Added

- Conventional stored and direct HF with memory-aware strategy selection, and
  direct on-demand MP2. Stored density-fitted Coulomb and exchange (DF-JK)
  supports RHF and UHF with an explicitly chosen auxiliary basis.
- A standalone `rustiq-chem-input` package for TOML/Nickel resolution and
  validated input, and reusable core progress events and cooperative cancellation.
- AO integral construction progress and early memory feasibility diagnostics.
- Core and input WebAssembly tests in Node.js and headless Chrome; portable
  timing and test coverage for random sampling. Browser bindings are not
  shipped.
- Real spherical Gaussian functions through angular momentum 10. Cartesian
  Gaussian shells remain supported through angular momentum 15.
- Accept integer percentages of available memory for HF integral and MP2
  workspace budgets in TOML, Nickel, and the Rust API.

### Changed

- Share the SCF iteration driver across RHF and UHF and decouple Fock
  construction from stored integral representations.
- Rust API: `rustiq_core::config::MemoryLimit::resolve()` now returns a
  `Result`; handle discovery errors when resolving a percentage. Exhaustive
  matches on `rustiq_input::MemoryLimit` must handle `Percentage`.
- Portable bundles still use container V1. Requests using a non-default
  integral strategy, an explicit AO ERI budget, or a percentage MP2 budget
  use request V2 and need a V2-capable reader. Existing V1 requests remain
  readable.

### Fixed

- Correct Basis Set Exchange ECP coefficient deserialization; ECP calculations
  themselves remain unsupported.
- Keep native memory discovery out of WebAssembly builds. On unsupported
  platforms, automatic memory budgeting falls back to 512 MiB and percentages
  that cannot be resolved return an error.

### Validation

- Selected develop-based DF-JK comparisons are documented in
  [#312](https://github.com/mveril/RustiQ/issues/312). These measurements do
  not qualify a final release binary or establish Molchanica validation.

### Known Limitations

- DF-JK requires a suitable explicit auxiliary basis and retains fitting
  factors in memory; portable bundles do not persist those factors. MP2 after
  fitted HF uses conventional on-demand integrals.
- The experimental stored integral engine is optional and is not included in
  standard binaries. Memory budgets are estimates, not process-wide RSS limits.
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
