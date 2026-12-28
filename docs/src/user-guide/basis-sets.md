# Gaussian basis sets

A basis set is a finite collection of functions used to represent molecular
orbitals. RustiQ's Gaussian basis functions are built from Gaussian functions
centered on atoms. The chosen basis affects the size of the orbital space and
the numerical result. A small basis such as STO-3G is useful for examples but
does not guarantee accurate energies or properties.

## Import or download a basis

`basis import` reads a Basis Set Exchange JSON file from the path you provide.
It works with the release binary and does not require Cargo or a source
checkout. For example, if `sto-3g.json` is in the current directory:

```sh
rustiq basis import sto-3g.json
rustiq basis list
```

Import works offline. The [scientific tutorials](examples.md#shared-setup)
provide local STO-3G and 6-31G JSON downloads. On a connected computer, choose a basis and JSON format
from the [Basis Set Exchange](https://www.basissetexchange.org/), download the
file, and transfer it to the calculation computer if needed. Then import it
with the executable command above. In a source checkout, the checked-in STO-3G fixture is
available at `tests/data/sto-3g.json`, and the sample calculation is at
`samples/h2/sto-3g/calculation.toml`:

```sh
rustiq basis import tests/data/sto-3g.json
rustiq run samples/h2/sto-3g/calculation.toml
```

The test suite exercises the fixture using an isolated store in
[`tests/cli_samples.rs`](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/tests/cli_samples.rs)
and basis import/storage behavior in
[`crates/rustiq-core/src/basis/basis_store.rs`](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/crates/rustiq-core/src/basis/basis_store.rs).

List, import, or remove locally stored bases with:

```sh
rustiq basis list
rustiq basis import /path/to/basis.json
rustiq basis remove sto-3g
```

The default store is in the platform's application data directory. Set
`RUSTIQ_DATA_BASIS` to choose its exact path, or `RUSTIQ_DATA_HOME` to choose
the data root. The CLI guide in
[existing workflows](../reference/existing-workflows.md#basis-management-and-storage)
lists platform paths and migration notes.

## Online workflow

The default CLI build enables the `online` feature. Use it to list or download
bases:

```sh
rustiq basis list --online
rustiq basis download sto-3g
```

Online commands require network access. A normal `run` uses the local basis
store; automatic downloading can be enabled with `--auto-download`, disabled
with `--no-auto-download`, or set using `RUSTIQ_AUTO_DOWNLOAD`. Builds without
the `online` feature can import, list local files, and remove bases but cannot
download or query online listings. The commands reflect the CLI tests in
[`tests/cli_samples.rs`](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/tests/cli_samples.rs).

## Supported input features

Basis files are imported in the Basis Set Exchange JSON form. A shell groups
functions with the same center and angular momentum: \\(l=0,1,2\\) denote
s, p, and d functions. Cartesian and spherical describe two function forms
that differ in how angular dependence is represented. For elements used by a
molecule, the current loader accepts Gaussian-type and Cartesian Gaussian
shells through angular momentum \\(l=15\\), and spherical Gaussian shells
through \\(l=10\\). It rejects Slater-type shells and effective core
potentials (ECPs). Higher angular momentum or other basis-file features should
not be assumed to work just because a basis is downloadable. This describes
loader support, not numerical validation of all those cases. The checks are in
[`basis.rs`](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/crates/rustiq-core/src/basis/gaussian/basis.rs).

Spherical s and p functions retain the Cartesian order s and z, y, x. For
`l >= 2`, the real solid harmonics follow magnetic quantum numbers
`m = -l, ..., l`. Negative values use the imaginary part and positive
values use the real part, with no Condon–Shortley phase. The d functions are
ordered xy, yz, z², xz, and x²−y². The implementation uses regular solid
harmonics expanded in normalized Cartesian Gaussian functions, as described by
[Schlegel and Frisch](https://doi.org/10.1002/qua.560540202). The angular
momentum bounds limit the range of polynomial coefficients and integral
indices handled by this implementation. The limits do not establish numerical
accuracy for every supported shell or exponent. Independent integral checks cover s, p, and d functions in molecular cases,
and f and g functions in single-center synthetic cases, including helium RHF.
The benzene RHF
comparison exercises f functions in one molecular calculation. Higher shells
are covered by mathematical checks rather than independent integral comparisons.

During basis construction, RustiQ normalizes each Cartesian primitive using its
three angular momentum components, then normalizes the contraction for its
shell. Spherical functions are formed from normalized Cartesian components.
The imported contraction coefficients therefore set the relative primitive
weights; their overall scale does not set the resulting function norm. A
coefficient group that cancels to the zero function, or whose computed norm is
not finite and positive, is rejected with a shell and coefficient-group
diagnostic. Contractions that cannot be normalized reliably and unrepresentable
normalized primitive coefficients are also rejected. The contraction norm is
checked again after normalization; an absolute deviation from unity of
\\(10^{-6}\\) or greater causes rejection. These safeguards do not
establish support for arbitrary extreme exponents throughout the integral engine.

Basis choice is one part of a calculation's accuracy. Convergence, independent
agreement, basis quality, and physical validity are distinct checks; see
[scientific scope](../scientific-scope.md).
See the [glossary](../glossary.md) for shared basis vocabulary.

## Benzene with def2-TZVPD

The benzene example runs restricted Hartree–Fock on the checked-in geometry.
Its 276 basis functions include 42 spherical f functions on carbon. The
symmetry-packed two-electron integral array alone uses about 5.4 GiB.

From the repository root, use a fresh, isolated basis store to import the
hydrogen and carbon fixture and run the sample with an optimized build. The
fixture does not contain the other elements of the full def2-TZVPD basis.

```sh
export RUSTIQ_DATA_BASIS="$(mktemp -d)"
cargo run --release --locked -- basis import tests/data/reference/RustiQ/basis_sets/def2-tzvpd.json
cargo run --release --locked -- run samples/benzene/def2-tzvpd/calculation.toml
```

The [PySCF comparison](../development/contributing.md#benzene-def2-tzvpd-reference)
checks the converged total RHF energy on the same geometry and basis.

Next: [TOML configuration](configuration.md).

The diagnostic `rustiq::basis::missing_offline` identifies a basis missing from
the local store when automatic downloads are unavailable or disabled. For TOML
input, it highlights the requested basis name.

With online support, run `rustiq basis download <basis-name>` or rerun the
calculation with `--auto-download`. Replace `--no-auto-download` if you used it
in the original command.

Every build can import a matching Basis Set Exchange JSON file with
`rustiq basis import <file.json>`. The diagnostic directs offline builds to
this option. Use `rustiq basis list` to check the names available in the
local store.
