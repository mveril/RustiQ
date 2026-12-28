"""Complete independent AO comparisons; production data are computed once."""

import hashlib
import json

import numpy as np
import pytest

# PySCF wheels are unavailable on some architectures, including Windows ARM64.
# This module contains only tests that execute PySCF.
pytest.importorskip("pyscf", reason="AO integral references require PySCF")

from integrals import FIXTURE, generate_fixture, validate

pytestmark = pytest.mark.requires_rust


def test_ao_integrals():
    report = validate()
    failures = [row for row in report["cases"] if row["status"] != "PASS"]
    assert report["passed"], (failures, report.get("cargo_error"))


def test_checked_in_pyscf_references():
    metadata, generated = generate_fixture()
    stored = json.loads(FIXTURE.read_text())
    # The checked-in arrays retain the PySCF version that generated them.
    # Compare their values with the currently pinned PySCF independently.
    metadata.pop("pyscf_version")
    assert metadata == {
        key: value
        for key, value in stored.items()
        if key not in {"array_sha256", "pyscf_version"}
    }
    assert set(stored["array_sha256"]) == set(generated)
    for name, values in generated.items():
        path = FIXTURE.parent / f"{name}.npy"
        assert (
            hashlib.sha256(path.read_bytes()).hexdigest()
            == stored["array_sha256"][name]
        )
        np.testing.assert_allclose(
            np.load(path, allow_pickle=False), values, atol=1e-13, rtol=0, err_msg=name
        )


def test_real_d_phases_and_normalization():
    from pyscf import gto

    # Rows: xx,xy,xz,yy,yz,zz; columns: xy,yz,z2,xz,x2-y2.
    normalized_monomials = np.array(
        [
            [0, 0, -0.5, 0, np.sqrt(3) / 2],
            [1, 0, 0, 0, 0],
            [0, 0, 0, 1, 0],
            [0, 0, -0.5, 0, -np.sqrt(3) / 2],
            [0, 1, 0, 0, 0],
            [0, 0, 1, 0, 0],
        ]
    )
    scales = np.sqrt(np.array([5, 15, 15, 5, 15, 5]) / (4 * np.pi))
    np.testing.assert_allclose(
        gto.cart2sph(2), scales[:, None] * normalized_monomials, atol=3e-16, rtol=0
    )


def test_synthetic_spherical_f_and_g_integrals(tmp_path, monkeypatch):
    """Compare f and g shells in their common real-harmonic order."""
    import os

    from compare_pyscf import run_command
    from pyscf import gto

    monkeypatch.setenv("RUSTIQ_SYNTHETIC_OUTPUT", str(tmp_path))
    run_command(
        [
            "cargo",
            "test",
            "-p",
            "rustiq-chem-core",
            "--lib",
            "export_synthetic_spherical_integrals",
        ],
        env=dict(os.environ),
    )
    for l in (3, 4):
        mol = gto.M(
            atom="He 0 0 0",
            unit="Bohr",
            basis={"He": [[l, [0.7, 1.0]]]},
            cart=False,
            verbose=0,
        )
        actual = json.loads((tmp_path / f"l{l}.json").read_text())
        n = 2 * l + 1
        for key, operator in (
            ("S", "int1e_ovlp"),
            ("T", "int1e_kin"),
            ("V", "int1e_nuc"),
        ):
            reference = mol.intor(operator)
            np.testing.assert_allclose(
                np.array(actual[key]).reshape((n, n), order="F"),
                reference,
                atol=1e-10,
                rtol=0,
                err_msg=f"l={l} {key}",
            )
        points = np.array([[0.3, -0.5, 0.7], [-0.8, 0.4, 0.2], [0.6, 0.9, -0.4]])
        values = np.zeros((len(points), n))
        for ao_index, components in enumerate(actual["components"]):
            for component in components:
                angular = component["angular"]
                polynomial = np.prod(points**angular, axis=1)
                for exponent, coefficient in component["primitives"]:
                    values[:, ao_index] += (
                        coefficient
                        * polynomial
                        * np.exp(-exponent * np.sum(points**2, axis=1))
                    )
        np.testing.assert_allclose(
            values,
            mol.eval_gto("GTOval_sph", points),
            atol=1e-10,
            rtol=0,
            err_msg=f"l={l} AO phases",
        )
        reference_eri = mol.intor("int2e", aosym="s8")
        np.testing.assert_allclose(
            actual["ERI"], reference_eri, atol=1e-10, rtol=0, err_msg=f"l={l} ERI"
        )
