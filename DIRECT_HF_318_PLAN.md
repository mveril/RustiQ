# Direct HF #318: investigation checkpoint

## Resume

Status: investigation only; no production implementation or tests. Next: obtain and inspect the upstream integral source and complete the scientific investigation before finalizing the adapter contract. Then implement the mutable concrete backend and validate independent J/K before integration. The working tree contained an existing untracked `samples/chorismic_acid/`; preserve it. HEAD is fdc75bf (PR #321). Remote freshness could not be verified: DNS resolution failed for git ls-remote.

## Verified repository facts

- `hf/fock.rs` uses `Direct(Box<dyn DirectFock>)`; production setup currently constructs only stored ERIs. The stored restricted density uses half exchange and the spin-resolved path shares Coulomb work.
- The SCF driver already invokes models mutably; RHF/UHF helpers need mutable backend access with disjoint field borrows. Preserve stored contraction order and its non-cancellable fast path.
- Supplied ERIs are validated and retained; the computed stored path checks its allocation budget before cache lookup. HF solutions already allow absent AO ERIs; MP2 reports `MissingAoEri`. Persistence needs explicit engine/strategy provenance and conservative reuse isolation.
- #312 requires both distinct original #302 and #303 geometries to converge within 32 GB, with independently reproduced references and cold release timing, preferably 14 threads and at most 30 minutes per case on comparable hardware.

## Proposed design (not yet verified)

Use a private `FockBackend` enum with `Stored(CompactEri)`, a feature-gated concrete `Direct(DirectFockBuilder)` and concrete test-only substitutes. Expose mutable restricted and spin-resolved operations internally; retain native one-electron integrals. Avoid public backend generics and upstream types. Prioritize supplied ERIs, then compatible stored ERIs when viable, then direct only on a budget failure and when supported. Explicit requests must never silently change backend. Preserve cancellation and event semantics.

Scientific invariants: restricted F = H + J(P) - K(P)/2; spin-resolved F_sigma = H + J(P_alpha + P_beta) - K(P_sigma). Check AO order, normalization, phases, screening and symmetry independently. Do not retain a full ERI tensor.

Memory plan: checked sum of common SCF allocations, upstream basis and shell-pair preparation, reusable layout conversion buffers, worker count times per-worker scratch and accumulators, and output matrices. Exact formulas depend on verified upstream allocation behavior; bound workers and reject unsupported budgets rather than assuming estimates are sufficient.

## Pending work and checkpoints

1. Inspect upstream actual source, versions, licensing, MSRV, platform and direct J/K, density layout, spherical conventions, preparation, screening, cancellation and threading. Determine feasible memory formulas and adapter signatures. Upstream capabilities remain unverified.
2. Implement private static dispatch and mutable workspaces; run targeted SCF tests.
3. Implement numerical adapter; validate independent J/K on Cartesian, spherical, higher-angular-momentum and rotated cases before SCF tests.
4. Integrate budget, selection, cancellation, events, typed errors, persistence, provenance, CLI and embedding. Assign disjoint files to workers only after adapter contract stabilizes.
5. Independently review science and regression coverage. Run formatting, clippy, workspace tests, feature/native builds and documentation checks; update manual and rustdoc.
6. Reproduce both exact release-gate cases sequentially, recording inputs, references, hardware, commit, version, threads, RSS, iterations and cold timings. No measurements have been made.

No book edit is needed for this investigation checkpoint; implementation must update relevant manual chapters and follow docs/AGENTS.md. No tests have been run. No commits have been made.

## Follow-up checkpoint

The published `integral` 0.4.3 documentation identifies `DirectContractor::new(&Basis)`, `bra_pairs()`, `density_shell_bounds(&[&[f64]])`, and `accumulate_bra_pair(&self, &mut DirectWorkspace, bra, densities, density_bounds, threshold, want_exchange, outputs)`. Its plan owns shell metadata, effective coefficients, transforms, primitive pairs and Schwarz bounds. The contraction uses density-weighted screening; this must not silently replace the existing Schwarz semantics. Source: https://docs.rs/integral/0.4.3/integral/struct.DirectContractor.html . The published README describes caller-owned per-worker workspaces and row-major densities: https://github.com/nmrtist/integral . These API facts are documented upstream, not yet validated against executable source or RustiQ conventions.

The checkout has no `integral` dependency or experimental-integral feature, and no upstream crate was found in the local Cargo cache. `cargo search integral --limit 1` failed because crates.io DNS resolution is unavailable. Thus adding and compiling the dependency and validating the numerical contract remains blocked in this environment. No code or tests were changed in this follow-up. Next: restore Cargo registry access or provide the exact crate and its dependencies locally; inspect its source, then execute the checkpoints above. Do not equate this networking obstacle with evidence that the upstream engine is unsuitable.

Correction: the scientific investigator located cached `integral-0.4.3` source at `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/integral-0.4.3`; the earlier cache search was incorrect. Registry access still failed, and dependency resolution has not been tested offline. The source declares Rust 1.82 and MIT OR Apache-2.0. It supports angular momentum through l=6, Cartesian and real spherical shells, row-major matrices, and unscaled J/K. Caller controls scheduling and can check cancellation between bra pairs, but plan construction is synchronous. Plan and worker scratch have no public byte cap. It applies both Schwarz and density-weighted screening; at threshold zero the fixed 1e-32 primitive-pair cutoff remains. Compare shell normalization, AO order and spherical phases with RustiQ before use. UHF two-density contraction calculates separate J matrices; screening those separately differs from screening total density. Independent test execution and bounded workspace estimates are outstanding. Scientific source locations: `integral-0.4.3/src/direct.rs`, `src/shell.rs`, `src/math/solid_harmonics.rs`, `src/engine/os_eri.rs`, `tests/direct_contractor.rs`.

## Architecture checkpoint

Offline dependency resolution is available: a clean temporary Cargo project using `integral = "=0.4.3"` passed `cargo check --offline`. The earlier network concern does not block cached development.

Phase B partial implementation: `hf/fock.rs`, `hf/scf.rs`, `hf/uhf.rs`, `hf/scf_setup.rs` now use mutable Fock calls and a concrete test enum, with spin-resolved naming and stored contraction retained. No production direct variant exists yet. Worker reports 84 HF tests, core library/test clippy, formatting and diff checks passed; coordinator independently ran the three pre-change Fock tests. Changes are uncommitted. No manual edit is needed for this internal-only checkpoint. Next: review the patch, complete the source convention investigation, implement and validate the actual direct adapter.

## Experimental adapter checkpoint

An internal feature-gated `integral` 0.4.3 adapter and concrete mutable backend are implemented. Independent J/K comparisons pass for polarized Cartesian and rotated spherical d/f fixtures. Automatic selection is deliberately disabled: it changed AO-pair Schwarz semantics, has no validated memory bound, and lacks provenance isolation. Stored calculations remain the only normal production path. No PR exists yet.

Independent review found upstream's primitive cutoff can produce shell-order-dependent errors for diffuse p/d shells with exponent 1e-13. The adapter now rejects primitive pairs that upstream would discard and checks final Fock matrices for nonfinite values. This is a conservative limitation, not full support. Other unresolved work: reproduce exact AO-pair screening or explicitly define validated direct screening policy, bound and measure plan/workspace memory, implement strategy selection and provenance/persistence, benchmark parallel performance and both release cases, document and test all supported features. The adapter uses serial work and zero upstream screening, so gate performance is not demonstrated and likely needs profiling.

Verification: worker reported 428 core tests passed, 3 ignored with feature enabled; independent reviewer reproduced defects and verified J/K factors and AO mapping on tested cases. Coordinator ran 4 adapter tests successfully and formatted workspace. A boxed concrete builder addresses Clippy's large enum warning without dynamic dispatch. Full workspace CI and release benchmarks remain unrun. Book unchanged because direct selection is disabled.

## Parallel prototype checkpoint

Regenerated third-party notices using `python3 tools/distribution.py notices --offline`; `python3 tools/distribution.py check --offline` passed. A worker implemented reusable Rayon workspaces capped at eight in `hf/direct.rs`; it reports 12 direct tests, formatting and core Clippy passed. Review and integrate this patch before enabling production selection. Its worker count is not yet derived from the memory budget, so this is not a validated memory bound. Cancellation is polled between bra pairs and cannot interrupt a running pair. Common SCF and upstream allocation accounting, selection, provenance, open-shell validation, documentation and final review remain outstanding. The #302 and #303 benchmarks are deferred to the maintainer and must not be run in this session. Existing `samples/chorismic_acid/` is user-owned and must be preserved. GitHub CLI checks could not reach api.github.com.

The OH/STO-3G doublet converged with direct and stored UHF at a Schwarz threshold of 1e-12. Its regression requires agreement within 1e-8 Hartree. The focused feature-enabled test passed. Dependency notices are committed separately. Public selection still requires integration with checked resource admission and provenance before release.

## Strategy integration checkpoint

The SCF setup now wires explicit Direct, explicit Stored, and Auto fallback on an AO ERI budget error. Explicit Direct skips implicit portable AO ERI reuse and rejects explicitly supplied ERIs. Direct admission charges a shared estimate and a per-worker estimate before constructing the contractor, then caps the workspace count. These allowances are not a proven upper bound on the upstream allocator or total RSS. A focused feature-enabled run passed 100 HF tests, including open-shell OH through explicit strategy selection. Workspace all-feature checking passed. Before release, review the conservative primitive rejection on ordinary larger bases, validate admission size and automatic fallback, record actual backend provenance, verify artifact and MP2 behavior, finish distribution and CI, and prepare the deferred benchmark commands.

## Distribution and artifact checkpoint

Default CLI Cargo and Nix builds enable Direct HF. The core library retains its native-only default; embedding enables experimental-integral. The CLI converged H2 with explicit direct selection. Worker count can reach 14 subject to Rayon and the admission estimate. Regenerated notices passed the distribution check. HF artifacts V2 record the actual backend, and V1 remains readable. Direct RHF and UHF round trips and MP2 MissingAoEri passed. The native workspace Clippy failure was corrected and the strict native check passed locally. Remaining: qualify memory and primitive-cutoff behavior for representative basis sets, review automatic portable reuse under budget, run remaining CI checks, and prepare the original benchmark fixtures. The two large calculations have not run.

## Intermediate David case results

Tested the local, uncommitted primitive-screening bound prototype based on PR head 4fc2336. The bound has not received independent scientific review. Build: `cargo build --release --locked --offline`; 12 Rayon threads; explicit direct strategy; 4 GiB configured budget; no cold-cache guarantee; host reports 11 GiB RAM. Both geometries retain the original thresholds and SCF settings.

- #302 cc-pVDZ: RustiQ converged in 29 iterations, total energy printed as -833.711601 Eh (six decimal places), wall time 16:42.35, peak RSS 74,084 KiB, no swap. PySCF 2.15.0 reported -833.711600514976 Eh, 20 cycles, wall time 1:37.72, peak RSS 158,316 KiB. Both use 274 AOs. Full-precision RustiQ JSON was not obtained.
- #303 def2-TZVP: RustiQ JSON run was stopped by the original 30-minute timeout, peak RSS 167,616 KiB, no swap, no JSON result. A subsequent unlimited run was interrupted at the user's request without a final result. PySCF 2.15.0 converged to -833.9236600714898 Eh in 21 cycles, wall time 14:35.23, peak RSS 251,152 KiB. Both use 556 AOs.

PySCF used 12 threads, 1e initial guess, DIIS history 6, convergence threshold 1e-8, direct cutoff 1e-12 and max 100 cycles. Native and PySCF screening and SCF residual criteria are not identical. The unreviewed primitive bound must be independently checked before treating these measurements as scientific validation. No release-gate claim is made for #303.
