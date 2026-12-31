# Geometry files

Examples in this chapter that use `samples/` or `tests/data/` require a cloned
repository and should be run from its root. Release binaries do not include
those files; the [first-calculation guide](../getting-started/first-calculation.md)
shows how to create local inputs and obtain a basis.

RustiQ reads molecular coordinates from XYZ files. Each file starts with the
number of atoms, then a comment line, then one line per atom containing an
element symbol or atomic number and three Cartesian coordinates. See the
checked-in H₂ example:

```text
{{#include ../../../samples/h2/molecule.xyz}}
```

> [!TIP]
> **Element symbols and atomic numbers are interchangeable.**
> Each atom line may use either an element symbol, such as `H`, or its atomic
> number, such as `1`. Both forms identify hydrogen; this book uses symbols
> consistently for readability.

The atom count must not exceed the number of atom lines present in the file.
RustiQ reports a geometry parse error when the count and available lines do
not match, including when the count is too large to represent the supplied
geometry.

RustiQ treats the coordinates as Angstrom by default; TOML can specify Bohr.
The coordinates in XYZ do not specify molecular charge, spin multiplicity, or
units. Those are calculation settings. A charge changes the electron count;
multiplicity specifies the intended spin state. RustiQ checks that the electron
count and multiplicity have compatible parity, but this check does not identify
the physical ground state. See the [configuration guide](configuration.md).

Calculations convert between Bohr and Angstrom using the
[2018 CODATA Bohr radius published by NIST](https://physics.nist.gov/cuu/pdf/all_2018.pdf):
`5.29177210903e-11 m`, multiplied by `1e10` to obtain Angstrom per Bohr.
RustiQ keeps this edition to preserve existing numerical results. The conversion
regression can be run with
`cargo test -p rustiq-chem-core conversion_preserves_the_2018_codata_factor`;
it checks the exact floating-point result for one Bohr.

`geometry info` reports atom and center information, including a nuclear
repulsion value.
The calculation returns an error if any two atoms have exactly identical
coordinates, because their nuclear repulsion is undefined.

> [!WARNING]
> **Nuclear repulsion: beware of XYZ coordinate units.**
>
> `geometry info` **does not convert coordinates from Angstrom to Bohr**.
> XYZ files have no unit metadata, so this command evaluates nuclear
> repulsion directly from the supplied numbers, effectively treating them
> as **Bohr**. For an XYZ file written in **Angstrom** (including the H₂
> sample below), its reported nuclear-repulsion value is **not a physically
> meaningful energy in Hartree**. **Do not interpret or compare it with
> energies from a molecular calculation.**
>
> Unlike `geometry info`, `rustiq run` converts input coordinates using
> `[molecule].units` (default: `"Angstrom"`) before computing energies.
> This setting does not apply to the standalone geometry command.

With only the release binary, save this geometry as `h2.xyz` as shown in the
[first-calculation guide](../getting-started/first-calculation.md). After
reading the units warning above, inspect or transform the local file with:

```sh
rustiq geometry info h2.xyz
rustiq geometry translate h2.xyz --dz 1 -o h2-shifted.xyz
rustiq geometry center h2-shifted.xyz --center geometry -o h2-centered.xyz
```

From the repository root, inspect a geometry with:

```sh
rustiq geometry info samples/h2/molecule.xyz
```

The geometry tools can rotate, translate, center, or orient
XYZ coordinates. For example, transformations read and write XYZ and can use
standard input/output:

```sh
rustiq geometry translate samples/h2/molecule.xyz --dz 1
```

These are coordinate transformations. They do not change coordinates to
minimize molecular energy and are not geometry optimization. Standalone XYZ
tools do not convert coordinate units; they have no unit metadata.
Transformations change coordinate values, and written XYZ coordinates are
rounded to six decimal places. Use the runfile's `units` setting to tell a
calculation how to interpret its coordinates.

Mass centering and principal-axis orientation use atomic weights from
[`mendeleev`](https://docs.rs/mendeleev/0.8.4/mendeleev/enum.Element.html#method.atomic_weight):
interval-valued weights use the conventional value, uncertain weights use the
central value, and elements without a standard weight use the mass number of
the most stable isotope. Consequently, these transformations can produce
slightly different coordinates than versions that used a different periodic
table dataset. In the Rust core API, `Atom` stores `mendeleev::Element` by
value. The core crate re-exports this type as `rustiq_core::Element`, so a
downstream crate can construct hydrogen atoms with
`rustiq_core::Element::H` without declaring its own direct
`mendeleev` dependency. The same element type supplies atomic numbers for
electronic-structure calculations and atomic weights for geometry operations.
The core methods for mass centering, inertia tensors, and principal-axis
orientation return their values directly without an atomic-weight error.

For a TOML calculation, the geometry path is relative to the TOML file's
directory. `init` can create a TOML file that refers to an XYZ file without
copying it:

```sh
rustiq init samples/h2/molecule.xyz -o calculation.toml
```

Run commands from the repository root. The relevant executable checks are in
[`tests/cli_samples.rs`](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/tests/cli_samples.rs)
and [`tests/init_cli.rs`](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/tests/init_cli.rs).
Geometry parsing and the transformations themselves are implemented in
[`crates/rustiq-core/src/molecules/geometry.rs`](https://github.com/mveril/RustiQ/blob/v0.1.0-beta.3/crates/rustiq-core/src/molecules/geometry.rs)
and `src/cli/commands/geometry_command/`.

The core `Geometry::nucl_repulsion` API returns a dedicated
`NuclearRepulsionError::CoincidentAtoms` for coincident nuclei. It traverses
atom pairs without allocating an intermediate collection.

Continue with [basis sets](basis-sets.md), then [configuration](configuration.md).

### Z-matrix coordinates in the core API

The core library exposes `ZMatrix`, `ZMatrixAtom`, and `MolecularGeometry` in
`rustiq_core::molecules`. Z-matrix entries use zero-based references to earlier
atoms. A Z-matrix must contain at least one atom; an empty entry list is
rejected by `ZMatrix::new` with `GeometryError::Empty`. Lengths use the
caller's coordinate unit and angles use radians. The first entry has no
references; the next two specify a bond and then an angle;
subsequent entries also specify a dihedral. Invalid references, nonpositive or
non-finite lengths, angles outside zero to pi, and degenerate reference planes
produce typed errors during Cartesian reconstruction. Linear configurations
are allowed, but a later entry cannot use a collinear reference plane.

`to_cartesian` and the standard `TryFrom` conversions use a right-handed
canonical frame: the first atom is at the origin, the second is on positive Z,
and the third is in the XZ plane with nonnegative X. This origin is not a
molecular center, and Z is not necessarily a principal inertia axis. For later
atoms, define **e** from the bond reference toward the angle reference,
**n** as the normalized cross product of **e** with the vector from the angle
reference to the dihedral reference, and **m** as **n** cross **e**. A positive
dihedral rotates the displacement from **m** toward **n** about **e** by the
right-hand rule. The rustdoc describes the complete placement formula.

`to_cartesian_with_frame` and `into_cartesian_with_frame` apply a nalgebra
`Isometry3` to that canonical frame. `geometry_frame` constructs one from an
origin, a positive Z direction, and a secondary direction whose perpendicular
projection defines positive X; invalid or collinear directions are rejected.
The intrinsic Z-matrix does not store a position or orientation. Rigid
transformations on the resolved `Geometry` preserve internal coordinates.
The shared trait resolves Cartesian coordinates on demand; call `cartesian`
once and reuse the returned view when computing several properties. The inertia
tensor and principal axes are relative to the current origin; use mass
centering first when axes about the center of mass are needed.

Both representations provide `from_source`, `from_reader`, `from_file`,
`from_path`, `FromStr`, `Display`, and writer APIs. `ZMatrix` also supports
borrowed iteration and indexing of its internal-coordinate entries. `get` and
`iter` return lightweight `InternalAtomRef` values whose `position` and
`references` resolve earlier atom dependencies without allocation. They borrow
the matrix, so they cannot outlive it. Position views distinguish origin,
bond, angle, and dihedral, with angles in radians. References describe the
construction, not necessarily chemical bonds. `ZMatrix::new` validates entry
order and indices and returns `Result`; callers of the earlier infallible
constructor must handle this error. Cartesian reconstruction remains fallible
for degenerate reference planes. Converting
`Geometry` or `&Geometry` with `ZMatrix::try_from` selects deterministic earlier
references using the same conversion as the CLI. Converting back with
`Geometry::try_from` preserves internal geometry in the canonical frame. Both
conversions return typed errors for unsupported degenerate references.

`ZMatrixBuilder` provides ordered fluent construction: start with the origin
element, add the second and third atoms with `second` and `third`, and append
general entries with `other` or an iterator with `others`. General entries are
`ZMatrixEntry` values. `build` is also available after the first or second
atom, so single atoms and diatomics do not need artificial entries. References
are zero-based. The builder, atom entries, and position views use
`BondLength`, `BondAngle`, and `DihedralAngle`. Their constructors check scalar
values immediately. Lengths use the caller's coordinate unit, and angles can
be constructed from radians or degrees. The text parser applies the same
coordinate rules. `build` validates the references. Cartesian reconstruction
reports degenerate reference planes and non-finite Cartesian results,
including overflow when applying the frame.

`PositionedZMatrix` borrows a Z-matrix and stores a separate `Isometry3`,
initially the identity. Its translation, rotation, centering and principal-axis
orientation operations update only the frame; reconstruction is explicit and
fallible. Frame transformations compose in world coordinates. Use
`MolecularGeometry::cartesian` once and reuse the result when evaluating
several properties or atom positions, because each resolution reconstructs the
geometry. An individual borrowed atom can also resolve with `to_cartesian` or
`to_cartesian_with_frame`; each such call reconstructs the whole matrix.

These APIs intentionally use nalgebra, consistent with the existing Cartesian
geometry API. Dependency-neutral interoperability and the final public API
dependency policy remain under review in [#296](https://github.com/mveril/RustiQ/issues/296)
and [#298](https://github.com/mveril/RustiQ/issues/298). This core API does not
add Z-matrix runfile input or geometry optimization.


### Converting XYZ and Z-matrix files

`geometry convert` converts between XYZ and numeric Z-matrix files. Specify
both formats explicitly; omit the input path to read standard input and omit
`-o` to write standard output. Existing output files are preserved unless
`--force` is given. For example, save the following as `water.zmat` (also available in
`samples/h2o/water.zmat` in the repository):

```text
{{#include ../../../samples/h2o/water.zmat:water-z-matrix}}
```

```sh
rustiq geometry convert --from z-matrix --to xyz water.zmat -o water.xyz
rustiq geometry convert --from xyz --to z-matrix water.xyz -o converted.zmat
rustiq geometry convert --from z-matrix --to xyz water.zmat --z-axis x --center 0 0 0
```

Each Z-matrix line contains an element symbol followed by pairs of a one-based
reference atom number and a numeric value: bond length, bond angle, then
dihedral angle. Angles are in degrees; lengths retain the units of the input.
Blank lines and `#` comments are ignored. Variables, dummy atoms, and named
parameters are not supported. The core library uses radians and zero-based
references, unlike this text format. Its `ZMatrix` implements `FromStr` and
`Display` for the same text format; `ZMatrix::from_source` attaches a source
name and span to typed parse errors. Parsing reports the first invalid field.
Display writes numeric values directly, without preserving comments or the
Z-matrix comment field. Reference-plane degeneracy is checked during Cartesian
reconstruction.

The default XYZ output uses the canonical frame described above. `--z-axis` sets its Z direction using `x`, `y`, `z`, or a comma-separated
vector such as `1,0,0`, like the rotation command; the positive X direction is the projection of global X
onto the plane perpendicular to Z, or global Y when Z is close to global X.
The axis must be finite and nonzero. `--center X Y Z` moves the geometric center to the specified coordinates.
Use `--center-type mass` or `--center-type charge` with `--center` to position
the center of mass or nuclear charge instead; `geometry` is the default, using
the same center choices as `geometry center`. Without `--center` the first atom
remains at the origin. This axis is a reconstruction convention, not necessarily a principal
inertia axis. These two options apply only when converting to XYZ.

XYZ to Z-matrix conversion selects earlier reference atoms deterministically.
It rejects coincident chosen bond references and collinear reference planes;
for example, four atoms cannot be converted if their first three are collinear.
Conversion back to XYZ preserves internal geometry and handedness, but uses the
chosen canonical frame and writes XYZ coordinates at six decimal places; it
does not preserve the original absolute position or orientation.
