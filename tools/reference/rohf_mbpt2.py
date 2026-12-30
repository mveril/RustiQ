"""Independent dense ROHF-MBPT(2) reference for the OH/STO-3G sample."""

import numpy as np
from pyscf import gto, scf

mol = gto.M(atom="O 0 0 0; H 0 0 .970", basis="sto-3g", spin=1, verbose=0)
hf = scf.ROHF(mol)
hf.conv_tol = 1e-13
hf.kernel()
assert hf.converged
c = hf.mo_coeff
focks = hf.get_fock(dm=hf.make_rdm1(), cycle=0)
# get_fock returns the spin Focks as attributes on the effective operator.
sectors = []
singles = 0.0
for n, fock in zip(mol.nelec, (focks.focka, focks.fockb)):
    fm = c.T @ fock @ c
    ei, ui = np.linalg.eigh(fm[:n, :n])
    ea, ua = np.linalg.eigh(fm[n:, n:])
    fia = ui.T @ fm[:n, n:] @ ua
    singles += np.sum(fia**2 / (ei[:, None] - ea))
    sectors.append((c[:, :n] @ ui, c[:, n:] @ ua, ei, ea))
eri = mol.intor("int2e")
doubles = 0.0
for x, (ci, ca, ei, ea) in enumerate(sectors):
    for y, (cj, cb, ej, eb) in enumerate(sectors):
        v = np.einsum("pqrs,pi,qa,rj,sb->iajb", eri, ci, ca, cj, cb, optimize=True)
        den = (
            ei[:, None, None, None]
            - ea[None, :, None, None]
            + ej[None, None, :, None]
            - eb[None, None, None, :]
        )
        if x == y:
            doubles += 0.25 * np.sum((v - v.transpose(0, 3, 2, 1))**2 / den)
        else:
            doubles += 0.5 * np.sum(v**2 / den)
print(hf.e_tot, singles, doubles, singles+doubles)
