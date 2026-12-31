# MP2 calculations

Follow the [water tutorial](examples/water.md) to run MP2 from a saved RHF reference and interpret the JSON report.

Examples in this chapter that use `samples/` or `tests/data/` require a cloned
repository and should be run from its root. Release binaries do not include
those files; the [first-calculation guide](../getting-started/first-calculation.md)
shows how to create local inputs and obtain a basis.
Commands using `rustiq` assume the executable is installed or available on
`PATH`. From a source checkout without installation, use the
`cargo run --locked --` prefix described in the
[CLI reference](../reference/cli.md).

Second-order Møller–Plesset perturbation theory (MP2) estimates an electron
correlation correction using molecular orbitals from a converged HF reference.
For a fresh calculation, RustiQ solves HF before evaluating MP2. It can also
[run MP2 from a saved converged reference](portable-bundles.md#run-mp2-from-saved-hartreefock).
MP2 requires a converged RHF, UHF, or ROHF reference.

With a density-fitted RHF or UHF reference, MP2 uses the resulting canonical
orbitals and orbital energies with conventional four-center integrals. It
evaluates those integrals on demand using the same shell transformation as
MP2 after direct HF. The correlation correction includes double excitations
and is added to the density-fitted HF energy. For ROHF, see the
[spin-semicanonical singles and doubles treatment](#mp2-on-a-rohf-reference).

The checked-in H₂ input requests RHF-MP2 with no frozen orbitals:

```toml
{{#include ../../../samples/h2/sto-3g/mp2_calculation.toml}}
```

With only the release binary, follow the first-calculation guide to create
`h2.xyz`. STO-3G must be available: run `rustiq basis download sto-3g`
with network access, or import an independently obtained local file with
`rustiq basis import /path/to/sto-3g.json` when offline. If you already ran
that first calculation, its imported or downloaded basis is still available.
Generate and run an MP2 input with:

```sh
rustiq init h2.xyz --mp2 -o h2-mp2.toml
rustiq run h2-mp2.toml
```

> [!TIP]
> With an online-enabled build and network access, use `rustiq run h2-mp2.toml --auto-download` to fetch
> STO-3G if it is missing instead of downloading it separately.

For a source checkout, run the checked-in sample from the repository root
after importing STO-3G:

```sh
cargo run --locked -- basis import tests/data/sto-3g.json
cargo run --locked -- run samples/h2/sto-3g/mp2_calculation.toml
```

On successful completion, H₂ reports an MP2 correlation energy of approximately
`-0.013138 Hartree`, in addition to its converged HF energy and total MP2
energy. This is rounded output for the STO-3G case, not a general accuracy
claim; the reference tolerances are given below.

The MP2 correlation energy is the correction added to HF electronic energy.
Total MP2 energy is HF electronic energy plus MP2 correlation energy plus
nuclear repulsion. For the implemented canonical RHF/UHF references with
occupied orbitals below virtual orbitals and finite denominators, the
second-order correction is nonpositive. A positive value should prompt
investigation of orbital ordering, the reference, or numerical inputs.

## Open-shell UHF-MP2 example

OH is an open-shell doublet (multiplicity 2). For this input, `Auto` selects
UHF, and MP2 uses the converged UHF reference. The existing OH/STO-3G input is:

```toml
{{#include ../../../samples/oh/sto-3g/mp2_calculation.toml}}
```

With only the release binary, save the following geometry as `oh.xyz` in
your working directory:

```text
{{#include ../../../samples/oh/oh.xyz}}
```

Create an `inputs` directory with `mkdir inputs` if it does not already exist.
Save the TOML above as `inputs/oh-mp2.toml`; its `../oh.xyz` path resolves to
that geometry. Preserve the threshold and DIIS settings. STO-3G must be
available before running: download it as below, or, when offline, replace the
download command with `rustiq basis import /path/to/sto-3g.json` using an
independently obtained local file.

```sh
rustiq basis download sto-3g
rustiq run inputs/oh-mp2.toml
```

> [!TIP]
> With an online-enabled build and network access, `rustiq run inputs/oh-mp2.toml --auto-download` fetches
> STO-3G if it is missing, then runs the calculation. Use this instead of the
> separate download and run commands above.

Run it from the repository root after making STO-3G available, as described in
the [basis-set guide](basis-sets.md):

```sh
cargo run --locked -- run samples/oh/sto-3g/mp2_calculation.toml
```

The calculation reports a UHF-MP2 correlation energy. Existing PySCF
comparisons cover this specific example within the tolerances documented
below; they do not establish general chemical accuracy.

## Direct MP2

Set `strategy = "direct"` under `[integrals]`, or let automatic selection resolve to Direct HF. MP2 then
evaluates shell quartets through the optional `integral` engine and
contracts them into blocks of occupied orbitals. This avoids allocating the
full AO ERI tensor. Shell quartets are evaluated sequentially and recomputed
for each occupied block and spin sector. The first transformation intermediate
has a size proportional to the block size times the cube of the AO count. The MP2 transform applies no additional Schwarz cutoff.
The HF Schwarz threshold still applies when solving for the reference
orbitals.

The MP2 workspace budget includes the transformation buffers and an
allowance for integral engine setup and shell scratch. An insufficient
budget produces an error and retains the converged HF solution. The
standard CLI includes the engine, and Rust applications enable it with
the `direct-scf` feature. A saved direct reference can run MP2
from its resolved basis and converged orbitals. Restoration reconstructs the
normalized Cartesian components in the saved AO order, including the components
of spherical functions. It does not rerun SCF or load an AO ERI tensor.

The direct OH/STO-3G regression checks the correlation energy against the
same PySCF reference described below within `5e-9` Hartree. It also compares
direct and stored results with zero and one frozen orbital per spin within
`1e-10` Hartree, and compares restored and in-memory direct results within
`1e-12` Hartree.

```sh
cargo test -p rustiq-chem-core --features direct-scf --lib direct_blocked_ump2_oh
```

## Frozen occupied orbitals

Occupied orbitals contain electrons in the HF reference; virtual orbitals are
unoccupied orbitals available as excitation destinations. The
`frozen_orbitals` setting excludes the lowest occupied orbitals from the MP2
correlation treatment. Its default is zero, so all occupied orbitals are
included. RHF requires at least one occupied orbital to remain correlated and
at least one virtual orbital; the frozen count must be smaller than the
occupied count. For UHF, the count
cannot exceed either spin's occupied-orbital count, though one spin sector may
be fully frozen.

For RHF, the count refers to spatial orbitals; freezing one excludes one
doubly occupied orbital. For UHF, the same count is applied separately to the
alpha and beta occupied spaces. The excluded orbitals can have different
spatial shapes. The setting does not choose chemically defined core orbitals
automatically. Select it explicitly when comparing calculations.

## Memory use

MP2 transforms integrals from the atomic-orbital basis into molecular-orbital
blocks. RustiQ processes these blocks to avoid storing the full transformed
four-index tensor at once. `memory_limit` configures the estimated additional
workspace used for these transformations. `"auto"` selects a budget based on
available memory. You can also use a byte size such as `"500 MB"` or a whole
percentage such as `"75%"`. The [memory policy](configuration.md) is resolved
when MP2 begins, using the memory available at that point.

This workspace budget is **not a limit on total process memory**. It excludes
already resident HF data and atomic-orbital integrals, allocator overhead, and
other numerical-library scratch space. If one required block cannot fit within
the budget, the calculation returns an error; it does not exceed the budget to
allocate that block. See the source for
[`Mp2MemoryPlan`](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/crates/rustiq-core/src/mp2/blocked.rs)
and the authoritative Nickel defaults in the
[input contract](../reference/index.md).

For example, the existing Nickel default is `auto`. To set an explicit byte-size
budget, add this field inside `[method.mp2]` if that table already exists:

```toml
memory_limit = "500 MB"
```

If the table does not exist, create it with the field:

```toml
[method.mp2]
memory_limit = "500 MB"
```

These are configuration fragments, not complete runfiles. Do not add a second
`[method.mp2]` table or redefine an existing `memory_limit` key.

If the budget is below the minimum workspace needed for one occupied block,
that sector cannot be transformed and the MP2 calculation errors. Automatic
budget resolution follows the shared [resource policy](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/crates/rustiq-core/src/resources.rs).

The H₂/STO-3G RHF-MP2 comparison checks the HF energy within \\(2\times10^{-10}\\)
Hartree and MP2 correlation energy within \\(10^{-10}\\) Hartree against PySCF
2.15.0. The OH/STO-3G UHF-MP2 case checks HF energy within \\(5\times10^{-8}\\),
correlation energy within \\(5\times10^{-9}\\) Hartree, and spin expectation
within \\(2\times10^{-5}\\). These are agreement tolerances for those inputs,
not a measure of general chemical accuracy. See the
[reference coverage](../scientific-scope.md#reference-comparisons) and the
[reference test source](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/tools/reference/test_compare_pyscf.py).
Reproduce both selected cases from a cloned repository with Nix, or use the
documented `uv`/PySCF setup. These reference commands are optional and are not
included in the release binary:

```sh
nix run .#pyscf-check -- -k 'h2-sto-3g-rhf-mp2 or oh-sto-3g-uhf-mp2'
```

Small energy denominators can make MP2 corrections unreliable, especially in
strongly correlated or near-degenerate systems. Numerical safeguards and
agreement on a few examples do not establish physical validity. The method's
perturbative basis is described in
[Møller and Plesset (1934)](https://journals.aps.org/pr/abstract/10.1103/PhysRev.46.618);
see also this discussion of problematic MP2 denominators
([Lee and Head-Gordon, 2018](https://arxiv.org/abs/1807.06185)).

For a post-SCF campaign, the report contains the numerical MP2 energies.
The exported portable bundle records the applied MP2 settings with the
saved HF reference and AO integrals. Keep the campaign report to retain
the energies and original calculation indices.

## MP2 on a ROHF reference

RustiQ uses the [ROHF-MBPT(2) partition](https://psi4.github.io/psi4docs/master/dfmp2.html).
It reconstructs the physical alpha and beta Fock matrices from the ROHF
density and diagonalizes each spin's occupied and virtual blocks
separately. The resulting spin orbitals and energies define the doubles
term. The singles term sums the squared occupied–virtual Fock couplings
divided by the corresponding occupied-minus-virtual energy gaps. The singles
sum skips exactly zero couplings and checks the gaps for nonzero couplings. Both
terms contribute to the reported correlation energy in hartree.

The physical spin Focks follow the HF reference backend. Stored HF uses its
retained AO integrals; integral-direct HF retains the final spin Focks in the
shared molecular orbital basis; fitted HF rebuilds its DF-JK factors from the
resolved auxiliary basis. This applies to live and restored HF solutions without
rerunning SCF. The Fock reconstruction workspace is released before doubles.
A restored stored reference needs compatible AO integrals. A restored Direct
ROHF reference needs the physical spin Focks retained by new bundles; otherwise
rerun HF from the original input. A direct or
fitted reference generates conventional four-center doubles integrals on demand
with the `direct-scf` feature, enabled in the standard CLI; fitted HF also
requires `density-fitting`. This is not DF-MP2 or a general ROMP2 implementation.

Frozen orbitals select the same leading closed spatial columns for both spins.
The semicanonical rotations preserve this frozen subspace. The workspace
budget bounds estimated reference Fock reconstruction and semicanonical
preparation. During the blocked doubles transform the two semicanonical
coefficient matrices and energy vectors count against the budget. The
estimate does not bound allocator or eigensolver overhead, retained HF data,
or total process RSS. Memory or cancellation errors retain the converged HF
result.

Run `cargo run -- run samples/oh/sto-3g/rohf.toml` for OH. The independent
PySCF and NumPy calculation in `tools/reference/rohf_mbpt2.py` reproduces
the ROHF-MBPT(2) reference used by the CLI regression test. Run it from
the repository root with `uv run --locked python tools/reference/rohf_mbpt2.py`.
