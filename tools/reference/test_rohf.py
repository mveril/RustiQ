"""Validate the public ROHF workflow against independently built PySCF Focks."""

import io
import json
import shutil
import zipfile
from dataclasses import replace
from pathlib import Path

import numpy as np
import pytest

pytestmark = pytest.mark.requires_rust
pytest.importorskip("pyscf", reason="ROHF references require PySCF")

from compare_pyscf import (
    REPO_ROOT,
    ReferenceCase,
    bse_basis,
    prepare_rustiq_env,
    rustiq_result,
)
from pyscf import gto, lib, scf
from rohf_mbpt2 import correlation_components


@pytest.fixture(scope="module")
def rustiq_env():
    env = prepare_rustiq_env()
    # Load the same small test-only auxiliary basis into both programs.
    shutil.copyfile(
        REPO_ROOT / "tests/data/reference/RustiQ/basis_sets/6-31g.json",
        Path(env["RUSTIQ_DATA_HOME"]) / "rustiq/basis_sets/6-31g.json",
    )
    yield env
    shutil.rmtree(env["RUSTIQ_DATA_HOME"], ignore_errors=True)


CASES = [
    ("H", "H 0 0 0", 1, 1, True),
    ("Li", "Li 0 0 0", 1, 5, True),
    ("OH", "O 0 0 0; H 0 0 .970", 1, 6, False),
    ("CH3", "C 0 0 0; H 1.08 0 0; H -.54 .9353 0; H -.54 -.9353 0", 1, 8, True),
    ("O2", "O 0 0 0; O 0 0 1.21", 2, 10, True),
    ("N", "N 0 0 0", 3, 5, True),
    ("H2O", "O 0 0 0; H .758 0 .587; H -.758 0 .587", 0, 7, True),
]


def setup_case(
    tmp_path, name, atoms, spin, nao, frozen=None, basis="sto-3g", diis=False
):
    xyz = tmp_path / "molecule.xyz"
    rows = atoms.split("; ")
    xyz.write_text(f"{len(rows)}\n{name}\n" + "\n".join(rows) + "\n", encoding="utf-8")
    runfile = tmp_path / "run.toml"
    content = f"""
[molecule]
geometry = "molecule.xyz"
charge = 0
multiplicity = {spin + 1}
units = "Angstrom"
[basis]
name = "{basis}"
[integrals]
strategy = "stored"
schwarz_threshold = 0.0
[method.hf]
method = "Rohf"
convergence_threshold = 1e-8
max_iterations = 100
"""
    if diis:
        content += "\n[method.hf.diis]\nenabled = true\nmax_history = 6\n"
    if frozen is not None:
        content += f"\n[method.mp2]\nfrozen_orbitals = {frozen}\n"
    runfile.write_text(content, encoding="utf-8")
    return ReferenceCase(
        name, runfile, xyz, basis, 0, spin, "rohf", 1e-8, 100, 5e-7, nao
    )


def pyscf_reference(case, atoms, fitted=False):
    lib.num_threads(1)
    mol = gto.M(
        atom=atoms, unit="Angstrom", basis=bse_basis(case), spin=case.spin, verbose=0
    )
    hf = scf.ROHF(mol)
    if fitted:
        hf = hf.density_fit(auxbasis=bse_basis(replace(case, basis="6-31g")))
    hf.conv_tol = 1e-12
    hf.kernel()
    assert hf.converged
    return hf


def read_bundle(artifact):
    with zipfile.ZipFile(artifact) as archive:

        def entry(suffix):
            (name,) = [name for name in archive.namelist() if name.endswith(suffix)]
            return archive.read(name)

        record = json.loads(entry("/orbitals/converged-hf.json"))
        assert record["orbitals"]["reference"] == "rohf"
        coefficients = np.load(
            io.BytesIO(entry("/orbitals/coefficients.npy")), allow_pickle=False
        )
        request = json.loads(entry("/request.json"))
        resolved = json.loads(entry("/calculation.json"))
        return record, coefficients, request, resolved


def pyscf_ao_order(hf, coefficients):
    locations = hf.mol.ao_loc_nr()
    order = []
    for shell in range(hf.mol.nbas):
        rows = list(range(locations[shell], locations[shell + 1]))
        assert hf.mol.bas_angular(shell) <= 1
        order.extend(reversed(rows) if hf.mol.bas_angular(shell) == 1 else rows)
    return coefficients[order, :]


@pytest.mark.parametrize(
    "name,atoms,spin,nao,compare_projectors", CASES, ids=[c[0] for c in CASES]
)
def test_rohf_public_solution_and_stationarity(
    tmp_path, rustiq_env, name, atoms, spin, nao, compare_projectors
):
    case = setup_case(tmp_path, name, atoms, spin, nao)
    artifact = tmp_path / "rohf.rustiq"
    actual = rustiq_result(case, rustiq_env, artifact)["calculation"]["hf"]
    hf = pyscf_reference(case, atoms)
    record, c, request, resolved = read_bundle(artifact)
    for document in (request, resolved):
        assert document["hf"]["method"] == "rohf"
    assert actual["method"] == "ROHF" and actual["converged"]
    assert actual["total_energy"] == pytest.approx(hf.e_tot, abs=case.tolerance, rel=0)
    assert actual["spin"]["s_squared"] == pytest.approx(
        spin * (spin + 2) / 4, abs=1e-12
    )
    alpha, beta = hf.mol.nelec
    assert record["orbitals"]["shared"]["occupied"] == alpha
    assert record["orbitals"]["beta_occupied"] == beta
    # RustiQ stores pz,py,px; libcint stores px,py,pz. Only s and p
    # shells occur in these STO-3G cases.
    c = pyscf_ao_order(hf, c)
    overlap = hf.get_ovlp()
    np.testing.assert_allclose(c.T @ overlap @ c, np.eye(c.shape[1]), atol=1e-8, rtol=0)
    density = np.array([c[:, :n] @ c[:, :n].T for n in (alpha, beta)])
    np.testing.assert_allclose(
        np.einsum("...ij,ji->...", density, overlap), [alpha, beta], atol=1e-8, rtol=0
    )
    # Check RustiQ's determinant directly with PySCF's physical energy and
    # orbital-gradient routine, not only the energy of PySCF's own solution.
    assert hf.energy_tot(dm=density) == pytest.approx(
        actual["total_energy"], abs=case.tolerance, rel=0
    )
    occupations = np.zeros(c.shape[1])
    occupations[:alpha] = 1
    occupations[:beta] = 2
    gradient = hf.get_grad(c, occupations, hf.get_fock(dm=density))
    assert np.linalg.norm(gradient) < 1e-6
    if compare_projectors:
        # Compare densities, not arbitrary orbital phases. OH has a
        # degenerate open-shell orientation and is checked via stationarity.
        np.testing.assert_allclose(density, hf.make_rdm1(), atol=2e-6, rtol=0)


@pytest.mark.parametrize("backend", ["stored", "direct", "density-fitting"])
@pytest.mark.parametrize("frozen", [0, 1])
def test_rohf_mbpt2_matches_independent_singles_and_doubles(
    tmp_path, rustiq_env, frozen, backend
):
    atoms = "O 0 0 0; H 0 0 .970"
    case = setup_case(tmp_path, "OH", atoms, 1, 6, frozen=frozen, diis=True)
    fitted = backend == "density-fitting"
    if backend != "stored":
        setting = (
            'strategy = "stored"\nrepresentation = "density-fitting"\nauxiliary_basis = "6-31g"'
            if fitted
            else 'strategy = "direct"'
        )
        case.runfile.write_text(
            case.runfile.read_text(encoding="utf-8").replace(
                'strategy = "stored"', setting
            ),
            encoding="utf-8",
        )
    artifact = tmp_path / "rohf.rustiq"
    actual = rustiq_result(
        case, rustiq_env, artifact, expected_version=2 if fitted else 1
    )["calculation"]
    hf = pyscf_reference(case, atoms, fitted=fitted)
    assert actual["hf"]["total_energy"] == pytest.approx(hf.e_tot, abs=5e-7, rel=0)
    _, c, _, _ = read_bundle(artifact)
    c = pyscf_ao_order(hf, c)
    # Use RustiQ's determinant, but independently reconstruct reference Focks
    # (fitted when requested) and transform conventional four-center doubles.
    singles, doubles = correlation_components(hf, frozen=frozen, coefficients=c)
    assert actual["mp2"]["method"] == "ROHF-MP2"
    assert actual["mp2"]["correlation_energy"] == pytest.approx(
        singles + doubles, abs=2e-8, rel=0
    )


def test_rohf_diis_recovers_difficult_cn_doublet(tmp_path, rustiq_env):
    atoms = "C 0 0 0; N 0 0 1.17"
    case = setup_case(tmp_path, "CN", atoms, 1, 10, diis=True)
    hf = pyscf_reference(case, atoms)
    actual = rustiq_result(case, rustiq_env)["calculation"]["hf"]
    assert actual["converged"]
    assert actual["residual_norm"] < case.conv_tol
    assert actual["total_energy"] == pytest.approx(hf.e_tot, abs=case.tolerance, rel=0)
