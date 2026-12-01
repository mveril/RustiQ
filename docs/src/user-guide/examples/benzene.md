# Benzene — export molecular orbitals

See [shared setup](../examples.md#shared-setup) for STO-3G installation and output paths.

This tutorial runs restricted Hartree–Fock (RHF) for benzene and exports its
occupied and virtual molecular orbitals so you can inspect their shapes.

Create a directory named `benzene` with an `inputs` subdirectory. Save the
geometry as `benzene/benzene.xyz`.

<a id="example-xyz"></a>

```text
{{#include ../../../../samples/benzene/benzene.xyz}}
```

Save the runfile as `benzene/inputs/calculation.toml`. Its geometry path resolves
relative to the TOML file, one directory up.

<a id="example-hf"></a>

```toml
{{#include ../../../../samples/benzene/sto-3g/calculation.toml}}
```

Benzene needs both carbon and hydrogen in its STO-3G basis. From inside
`benzene`, run RHF and export the converged orbitals.

```sh
rustiq run inputs/calculation.toml --artifact hf.rustiq --format json > hf.json
rustiq artifact export hf.rustiq --format molden -o benzene.molden
```

The total RHF energy is −227.8908322166 Hartree. Neutral benzene has
42 electrons, giving 21 doubly occupied spatial orbitals. In the Molden
file these have occupation 2, and the 15 virtual orbitals have occupation 0.
HOMO means highest occupied molecular orbital, and LUMO means lowest
unoccupied molecular orbital. The 21st record is the HOMO and the 22nd is the
LUMO. Their neighboring records are HOMO−1 and LUMO+1.
Read the frontier energies in Hartree from the `Ene=` fields in
`benzene.molden`. Jmol numbers these records starting at 1.

| Molden record | Orbital | Occupation | Energy (Hartree) |
| ---: | --- | ---: | ---: |
| 20 | HOMO−1 | 2 | −0.27982092 |
| 21 | HOMO | 2 | −0.27978734 |
| 22 | LUMO | 0 | 0.26875127 |
| 23 | LUMO+1 | 0 | 0.26879226 |

The RHF orbital gap, ε(LUMO) − ε(HOMO), is 0.54853861 Hartree.
Experimental excitation energies are differences between many-electron
states and include effects outside this orbital-energy difference.
Ideal hexagonal benzene (D₆h) has a doubly degenerate frontier pair on
each side of the gap. The supplied coordinates approximate this symmetry.
The occupied pair splits by about 3.36 × 10⁻⁵ Hartree and the virtual pair
by about 4.10 × 10⁻⁵ Hartree. The exported symmetry labels are placeholders.
See [Molden export](../portable-bundles.md#export-orbitals-to-molden).
Open `hf.json` in a text editor to inspect `calculation.hf.converged` and
`calculation.hf.total_energy`. The orbital energies and occupations are in
the Molden file. Benzene is not independently compared in the reference suite;
see [reference checks](../examples.md#contributor-reproduction-and-reference-checks).

## Render the frontier orbitals in Jmol

The surfaces in each figure mark opposite signs of the orbital amplitude,
with red for negative and blue for positive. An orbital's overall sign
is arbitrary. Within an exactly degenerate subspace, rotations give equally
valid canonical orbitals. With a small energy splitting, the canonical
orbitals can still be sensitive to small geometry changes.

![Tilted 3D view of the benzene HOMO with red and blue phase surfaces](../images/benzene-homo-jmol.png)

*Benzene HOMO (MO 21), RHF/STO-3G. Jmol 16.5.7, orbital amplitude
isosurfaces at ±0.04 Bohr⁻³ᐟ².*

![Tilted 3D view of the benzene LUMO with red and blue phase surfaces](../images/benzene-lumo-jmol.png)

*Benzene LUMO (MO 22), RHF/STO-3G. Jmol 16.5.7, orbital amplitude
isosurfaces at ±0.04 Bohr⁻³ᐟ².*

Save the script as `benzene/plot_molden_jmol.spt`, beside `benzene.molden`.
If you use the project Nix environment, enter `nix develop .#full` from the
repository and run `jmol -n -x -s plot_molden_jmol.spt` from the benzene
directory. The shell supplies Jmol on `PATH`.

If you use a release binary without that Nix environment, install Java,
download the [Jmol 16.5.7 binary archive](https://sourceforge.net/projects/jmol/files/Jmol/Version%2016.5/Jmol%2016.5.7/),
and extract `Jmol.jar`. The figures in this manual were generated with Java
21.0.13.1 and Jmol 16.5.7 on Linux.

<a id="example-jmol-script"></a>

```text
{{#include ../../../../samples/benzene/plot_molden_jmol.spt}}
```

From inside `benzene`, run the command below with the path to your Jmol
JAR. Use a graphical desktop session or a virtual display on Linux.

```sh
java -jar /path/to/Jmol.jar -n -x -s plot_molden_jmol.spt
```

The script loads the Molden file, sets the same camera and colors for
both views, selects orbitals 21 and 22, and writes
`benzene-homo-jmol.png` and `benzene-lumo-jmol.png` at 1400 × 1100 pixels.
Confirm that both files exist and have those dimensions after Jmol exits.
Jmol 16.5.7 preserves the orbital energy values and leaves their units
unlabeled. Read them in Hartree using the Molden export and table above.

## Optional orbital slice with PySCF

Save the following script as `benzene/plot_molden.py`.

<a id="example-pyscf-script"></a>

```python
{{#include ../../../../samples/benzene/plot_molden.py}}
```

From inside `benzene`, use Python 3 to create an isolated environment.
These commands use a POSIX shell. On Windows, use
`.venv\Scripts\python.exe` in place of `.venv/bin/python`.

```sh
python -m venv .venv
.venv/bin/python -m pip install numpy pyscf matplotlib
.venv/bin/python plot_molden.py benzene.molden benzene-homo.png
```

PySCF reads the exported orbitals and the script plots the HOMO in the
plane `z = 1 Bohr`, about 1 Bohr above the ring. Open the PNG in an image
viewer. The colors mark opposite signs of the orbital amplitude and the
dots show projected atomic positions.

![Benzene HOMO slice plotted from the RustiQ Molden export](../images/benzene-homo.png)
