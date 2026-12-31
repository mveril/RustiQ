"""Independent dense, spin-semicanonical ROHF-MBPT(2) reference."""

import numpy as np
from pyscf import gto, scf


def correlation_components(hf, frozen=0, coefficients=None):
    """Return singles and doubles, preserving the selected frozen subspace."""
    mol = hf.mol
    # PySCF may return non-contiguous occupations. Group closed, open and
    # virtual orbitals explicitly before selecting a leading closed core.
    if coefficients is None:
        c = hf.mo_coeff[:, np.argsort(-hf.mo_occ, kind="stable")]
    else:
        c = coefficients
    density = np.array([c[:, :n] @ c[:, :n].T for n in mol.nelec])
    focks = hf.get_fock(dm=density, cycle=0)
    sectors = []
    singles = 0.0
    for n, fock in zip(mol.nelec, (focks.focka, focks.fockb), strict=True):
        fm = c.T @ fock @ c
        ei, ui = np.linalg.eigh(fm[frozen:n, frozen:n])
        ea, ua = np.linalg.eigh(fm[n:, n:])
        fia = ui.T @ fm[frozen:n, n:] @ ua
        singles += np.sum(fia**2 / (ei[:, None] - ea))
        sectors.append((c[:, frozen:n] @ ui, c[:, n:] @ ua, ei, ea))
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
                doubles += 0.25 * np.sum((v - v.transpose(0, 3, 2, 1)) ** 2 / den)
            else:
                doubles += 0.5 * np.sum(v**2 / den)
    return singles, doubles


if __name__ == "__main__":
    mol = gto.M(atom="O 0 0 0; H 0 0 .970", basis="sto-3g", spin=1, verbose=0)
    hf = scf.ROHF(mol)
    hf.conv_tol = 1e-13
    hf.kernel()
    assert hf.converged
    singles, doubles = correlation_components(hf)
    print(hf.e_tot, singles, doubles, singles + doubles)
