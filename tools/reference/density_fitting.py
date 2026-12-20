"""Generate DF-HF and conventional MP2 reference energies for the RustiQ H2 and OH samples."""

import argparse
import json
from pathlib import Path

import numpy as np
from pyscf import df, gto, mp, scf

ROOT = Path(__file__).resolve().parents[2]
BOHR_IN_ANGSTROM = 0.529177210903


def basis_from_fixture(path, elements):
    data = json.loads((ROOT / path).read_text())["elements"]
    basis = {}
    for symbol, atomic_number in elements.items():
        shells = []
        for shell in data[str(atomic_number)]["electron_shells"]:
            angular_momenta = shell["angular_momentum"]
            for index, coefficients in enumerate(shell["coefficients"]):
                angular_momentum = angular_momenta[index % len(angular_momenta)]
                primitives = [
                    [float(exponent), float(coefficient)]
                    for exponent, coefficient in zip(
                        shell["exponents"], coefficients, strict=True
                    )
                ]
                shells.append([angular_momentum, *primitives])
        basis[symbol] = shells
    return basis


def polarized_jk():
    # PySCF's real spherical d order (xy, yz, z², xz, x²−y²) matches RustiQ.
    molecule = gto.M(
        atom=[("He", (0.0, 0.0, 0.0)), ("ghost-H", (0.6, -0.3, 1.1))],
        unit="Bohr",
        basis={"He": [[0, [0.8, 1.0]], [2, [0.55, 1.0]]], "H": [[0, [0.45, 1.0]]]},
        verbose=0,
    )
    auxbasis = {
        "He": [[0, [0.3, 1.0]], [0, [1.4, 1.0]], [1, [0.65, 1.0]], [2, [0.7, 1.0]]],
        "H": [[0, [0.5, 1.0]], [1, [0.75, 1.0]]],
    }
    weights = np.array([3, -2, 1, 4, -5, 6, 2]) / 16
    density = np.diag(np.arange(1, 8) / 32) + np.outer(weights, weights)
    j, k = df.DF(molecule).set(auxbasis=auxbasis).get_jk(density)
    return {"j": j.tolist(), "k": k.tolist()}


def main():
    for name, xyz, spin, elements, method in (
        ("H2", "samples/h2/molecule.xyz", 0, {"H": 1}, scf.RHF),
        ("OH", "samples/oh/oh.xyz", 1, {"H": 1, "O": 8}, scf.UHF),
    ):
        atoms = []
        for row in (ROOT / xyz).read_text().splitlines()[2:]:
            symbol, *coordinates = row.split()
            atoms.append((symbol, [float(x) / BOHR_IN_ANGSTROM for x in coordinates]))
        orbital = basis_from_fixture("tests/data/sto-3g.json", elements)
        auxiliary = basis_from_fixture(
            "tests/data/reference/RustiQ/basis_sets/6-31g.json", elements
        )
        molecule = gto.M(atom=atoms, unit="Bohr", spin=spin, basis=orbital, verbose=0)
        hf = method(molecule).density_fit(auxbasis=auxiliary)
        hf.conv_tol = 1e-12
        energy = hf.kernel()
        if not hf.converged:
            raise RuntimeError(f"{name} DF-HF did not converge")
        print(f"{name} DF-HF: {energy:.15f} hartree")

        # Use the fitted reference with conventional four-center integrals.
        reference = method(molecule)
        reference.mo_coeff = hf.mo_coeff
        reference.mo_energy = hf.mo_energy
        reference.mo_occ = hf.mo_occ
        reference.e_tot = hf.e_tot
        reference.converged = True
        correlation, _ = mp.MP2(reference).kernel()
        print(f"{name} MP2 correlation: {correlation:.15f} hartree")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--polarized-jk", action="store_true")
    if parser.parse_args().polarized_jk:
        print(json.dumps(polarized_jk(), indent=2))
    else:
        main()
