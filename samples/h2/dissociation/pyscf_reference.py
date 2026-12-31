#!/usr/bin/env python3
"""Independent STO-3G RHF/UHF references for selected H2 scan distances."""

import numpy as np
from pyscf import gto, scf


for distance in (0.75, 1.50, 3.00):
    molecule = gto.M(
        atom=f"H 0 0 {-distance / 2}; H 0 0 {distance / 2}",
        unit="Angstrom",
        basis="sto-3g",
        charge=0,
        spin=0,
        verbose=0,
    )

    rhf = scf.RHF(molecule)
    rhf.conv_tol = 1e-10
    rhf.kernel()

    uhf = scf.UHF(molecule)
    uhf.conv_tol = 1e-10
    # Localize the two initial spin densities on opposite H atoms to seed
    # the broken-symmetry UHF stationary solution at stretched geometries.
    alpha_density = np.diag([1.0, 0.0])
    beta_density = np.diag([0.0, 1.0])
    uhf.kernel(dm0=(alpha_density, beta_density))

    print(
        f"{distance:.2f} {rhf.e_tot:.12f} {uhf.e_tot:.12f} "
        f"{uhf.spin_square()[0]:.9f}"
    )
