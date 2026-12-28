from __future__ import annotations

import json
import math
import os
import shutil
from collections.abc import Iterator
from pathlib import Path

import compare_pyscf
import pytest

pytestmark = pytest.mark.requires_rust


@pytest.fixture(scope="session")
def rustiq_env() -> Iterator[dict[str, str]]:
    pytest.importorskip("pyscf", reason="scientific comparisons require PySCF")
    env = compare_pyscf.prepare_rustiq_env()
    yield env
    shutil.rmtree(Path(env["RUSTIQ_DATA_HOME"]), ignore_errors=True)


@pytest.fixture
def rustiq_env_without_pyscf() -> Iterator[dict[str, str]]:
    env = compare_pyscf.prepare_rustiq_env()
    yield env
    shutil.rmtree(Path(env["RUSTIQ_DATA_HOME"]), ignore_errors=True)


def assert_rustiq_matches_pyscf(
    case: compare_pyscf.ReferenceCase,
    rustiq_env: dict[str, str],
    artifact_path: Path | None = None,
) -> dict | None:
    rustiq = compare_pyscf.rustiq_result(case, rustiq_env, artifact_path)
    diagnostics: dict = {}
    pyscf_hf_energy, pyscf_mp2_energy, pyscf_s_squared = compare_pyscf.pyscf_result(
        case, diagnostics
    )
    assert diagnostics["converged"] is True
    assert (
        diagnostics["n_alpha"],
        diagnostics["n_beta"],
    ) == compare_pyscf.electron_counts(case)
    assert math.isfinite(pyscf_hf_energy)

    assert rustiq["schema_version"] == 1
    calculation = rustiq["calculation"]
    assert isinstance(calculation, dict)
    hf = calculation["hf"]
    assert isinstance(hf, dict)
    assert hf["converged"] is True
    assert hf["method"] == case.method.upper()
    assert math.isfinite(hf["total_energy"])
    if case.bse_reference:
        assert hf["orthogonalization"]["effective_rank"] == case.ao_dimension
        assert hf["orthogonalization"]["discarded_directions"] == 0
    assert hf["orthogonalization"]["ao_basis_dimension"] == case.ao_dimension
    assert float(hf["total_energy"]) == pytest.approx(
        pyscf_hf_energy, abs=case.tolerance, rel=0.0
    )
    if case.method == "uhf":
        assert pyscf_s_squared is not None
        spin = hf["spin"]
        assert isinstance(spin, dict)
        ideal_s_squared = 0.5 * case.spin * (0.5 * case.spin + 1.0)
        assert float(spin["ideal_s_squared"]) == pytest.approx(
            ideal_s_squared, abs=1e-12, rel=0
        )
        assert float(spin["s_squared"]) == pytest.approx(
            pyscf_s_squared, abs=case.spin_tolerance, rel=0.0
        )
        assert float(spin["spin_contamination"]) == pytest.approx(
            pyscf_s_squared - ideal_s_squared, abs=case.spin_tolerance, rel=0.0
        )
    else:
        assert pyscf_s_squared is None
        assert "spin" not in hf

    mp2 = calculation.get("mp2")
    assert (mp2 is not None) is case.mp2
    assert (pyscf_mp2_energy is not None) is case.mp2
    if case.mp2:
        assert isinstance(mp2, dict)
        assert mp2["method"] == f"{case.method.upper()}-MP2"
        assert case.mp2_tolerance is not None
        assert math.isfinite(mp2["correlation_energy"])
        assert math.isfinite(pyscf_mp2_energy)
        assert mp2["total_energy"] == pytest.approx(
            hf["total_energy"] + mp2["correlation_energy"], abs=1e-12, rel=0
        )
        assert mp2["electronic_energy"] == pytest.approx(
            hf["electronic_energy"] + mp2["correlation_energy"], abs=1e-12, rel=0
        )
        assert mp2["total_energy"] == pytest.approx(
            pyscf_hf_energy + pyscf_mp2_energy,
            abs=case.tolerance + case.mp2_tolerance,
            rel=0,
        )
        assert float(mp2["correlation_energy"]) == pytest.approx(
            pyscf_mp2_energy, abs=case.mp2_tolerance, rel=0.0
        )

    return mp2


@pytest.mark.parametrize("case", compare_pyscf.CASES, ids=lambda case: case.name)
def test_rustiq_matches_pyscf(
    case: compare_pyscf.ReferenceCase, rustiq_env: dict[str, str]
) -> None:
    assert_rustiq_matches_pyscf(case, rustiq_env)


@pytest.mark.parametrize("name", ["h2o-cc-pvdz-rhf", "oh-sto-3g-uhf"])
def test_direct_hf_matches_pyscf(
    name: str, tmp_path: Path, rustiq_env: dict[str, str]
) -> None:
    import re
    from dataclasses import replace

    binary = os.environ.get("RUSTIQ_BIN")
    prefix = [binary] if binary else ["cargo", "run", "--quiet", "--"]
    version = compare_pyscf.run_command(
        [*prefix, "--version", "--verbose"], env=rustiq_env
    )
    if "integral" not in version:
        pytest.skip("direct HF is unavailable in this build")

    original = next(case for case in compare_pyscf.CASES if case.name == name)
    source = original.runfile.read_text(encoding="utf-8")
    source = re.sub(
        r"^geometry = .*$",
        lambda _: f"geometry = {json.dumps(str(original.xyz))}",
        source,
        flags=re.MULTILINE,
    )
    # These HF-only reference cases use the default integral configuration.
    assert "[integrals]" not in source
    source += '\n[integrals]\nstrategy = "direct"\n'
    runfile = tmp_path / "direct.toml"
    runfile.write_text(source, encoding="utf-8")
    assert_rustiq_matches_pyscf(replace(original, runfile=runfile), rustiq_env)


@pytest.mark.skipif(
    os.environ.get("RUSTIQ_TEST_HEAVY") != "1",
    reason="set RUSTIQ_TEST_HEAVY=1 to run the benzene stress comparison",
)
def test_benzene_def2_tzvpd_rhf_matches_pyscf(rustiq_env: dict[str, str]) -> None:
    assert_rustiq_matches_pyscf(compare_pyscf.BENZENE_DEF2_TZVPD, rustiq_env)


@pytest.mark.parametrize(
    "name", [case.name for case in compare_pyscf.CASES if case.frozen_core_reference]
)
@pytest.mark.parametrize("budget", compare_pyscf.FROZEN_CORE_MEMORY_BUDGETS)
def test_frozen_core_mp2_matches_pyscf(
    name: str,
    budget: str,
    tmp_path: Path,
    rustiq_env: dict[str, str],
) -> None:
    original = next(case for case in compare_pyscf.CASES if case.name == name)
    case = compare_pyscf.frozen_core_case(original, budget, tmp_path)
    assert_rustiq_matches_pyscf(case, rustiq_env)


@pytest.mark.parametrize("name", ["co-sto-3g-rhf-mp2", "oh-6-31g-uhf-mp2"])
@pytest.mark.requires_rust
def test_workspace_budgets_select_different_blocks(
    name: str,
    tmp_path: Path,
    rustiq_env_without_pyscf: dict[str, str],
) -> None:
    import re

    original = next(case for case in compare_pyscf.CASES if case.name == name)
    rustiq_env = rustiq_env_without_pyscf
    results = []
    for budget in compare_pyscf.FROZEN_CORE_MEMORY_BUDGETS:
        case = compare_pyscf.frozen_core_case(original, budget, tmp_path)
        # The existing text observer reports the actual planner choices. Result
        # JSON intentionally contains no resource diagnostics.
        binary = os.environ.get("RUSTIQ_BIN")
        prefix = [binary] if binary else ["cargo", "run", "--quiet", "--"]
        text = compare_pyscf.run_command(
            [*prefix, "run", str(case.runfile)], env=dict(rustiq_env, NO_COLOR="1")
        )
        plans = re.findall(r"occupied (\d+)/(\d+), virtual \d+/\d+, block (\d+);", text)
        assert len(plans) == (1 if case.method == "rhf" else 3), text
        for left, _, block in plans:
            if budget == "32 KiB":
                assert int(block) == 2 < int(left)
            else:
                assert int(block) == int(left)
        result = compare_pyscf.rustiq_result(case, rustiq_env)
        results.append(result["calculation"]["mp2"]["correlation_energy"])
    # Each budget is also independently compared with PySCF by the canonical
    # frozen-core parametrization above; this checks the two Rust executions.
    assert results[0] == pytest.approx(results[1], abs=1e-12, rel=0)


@pytest.mark.parametrize(
    "name", ["co-sto-3g-rhf-mp2", "h2o-6-31g-rhf-mp2", "oh-6-31g-uhf-mp2"]
)
def test_restored_frozen_core_mp2_matches_fresh_and_pyscf(
    name: str,
    tmp_path: Path,
    rustiq_env: dict[str, str],
) -> None:
    original = next(case for case in compare_pyscf.CASES if case.name == name)
    budget = "32 KiB"
    case = compare_pyscf.frozen_core_case(original, budget, tmp_path)
    command = (
        [os.environ["RUSTIQ_BIN"]]
        if "RUSTIQ_BIN" in os.environ
        else ["cargo", "run", "--quiet", "--"]
    )
    artifact = tmp_path / "reference.rustiq"
    fresh = json.loads(
        compare_pyscf.run_command(
            [
                *command,
                "run",
                str(case.runfile),
                "--artifact",
                str(artifact),
                "--format",
                "json",
            ],
            env=rustiq_env,
        )
    )["calculation"]["mp2"]
    settings = tmp_path / "postscf.toml"
    settings.write_text(
        f'[method.mp2]\nfrozen_orbitals = {case.frozen_orbitals}\nmemory_limit = "{budget}"\n',
        encoding="utf-8",
    )
    report = json.loads(
        compare_pyscf.run_command(
            [
                *command,
                "run",
                str(artifact),
                "--post-scf",
                str(settings),
                "--format",
                "json",
            ],
            env=rustiq_env,
        )
    )
    assert report["summary"] == {"succeeded": 1, "skipped": 0, "failed": 0}
    restored = report["calculations"][0]["methods"][0]["result"]
    assert restored["reference"] == case.method.upper()
    for field in ("correlation_energy", "electronic_energy", "total_energy"):
        assert restored[field] == pytest.approx(fresh[field], abs=1e-12, rel=0)
    hf, correlation, _ = compare_pyscf.pyscf_result(case)
    assert correlation is not None
    assert case.mp2_tolerance is not None
    assert restored["correlation_energy"] == pytest.approx(
        correlation, abs=case.mp2_tolerance, rel=0
    )
    assert restored["total_energy"] == pytest.approx(
        hf + correlation, abs=case.tolerance + case.mp2_tolerance, rel=0
    )


@pytest.mark.parametrize(
    "name",
    [
        "h2-sto-3g-rhf",
        "h2o-cc-pvdz-rhf",
        "oh-sto-3g-uhf",
        "h2-plus-sto-3g-uhf",
        2,
        3,
        4,
        "mixed-d",
        "spherical-f",
        "spherical-g",
    ],
)
def test_molden_export_matches_pyscf(
    name: str | int, tmp_path: Path, rustiq_env: dict[str, str]
) -> None:
    import io
    import json
    import os
    import subprocess
    import zipfile

    import numpy as np
    from pyscf import scf
    from pyscf.tools import molden

    if isinstance(name, int) or name in ("mixed-d", "spherical-f", "spherical-g"):
        basis = json.loads(
            (compare_pyscf.REPO_ROOT / "tests/data/sto-3g.json").read_text()
        )
        helium = basis["elements"]["1"]
        angular = (
            name
            if isinstance(name, int)
            else {"mixed-d": 2, "spherical-f": 3, "spherical-g": 4}[name]
        )
        helium["electron_shells"].append(
            {
                "function_type": "gto_spherical"
                if str(name).startswith("spherical-")
                else "gto_cartesian",
                "region": "",
                "angular_momentum": [angular],
                "exponents": ["1.2"] if name == "spherical-g" else ["1.2", "0.35"],
                "coefficients": [["1.0"]]
                if name == "spherical-g"
                else [["0.7", "0.4"]],
            }
        )
        if name == "mixed-d":
            helium["electron_shells"].append(
                dict(helium["electron_shells"][-1], function_type="gto_spherical")
            )
        basis["elements"] = {"2": helium}
        basis_name = f"molden-cart-{name}"
        store = Path(rustiq_env["RUSTIQ_DATA_HOME"]) / "rustiq/basis_sets"
        (store / f"{basis_name}.json").write_text(json.dumps(basis))
        (tmp_path / "molecule.xyz").write_text("1\nHe\nHe 0 0 0\n")
        runfile = tmp_path / "calculation.toml"
        runfile.write_text(f'[basis]\nname = "{basis_name}"\n')
        charge = 0
        ao_dimension = 1 + (
            2 * angular + 1
            if str(name).startswith("spherical-")
            else (angular + 1) * (angular + 2) // 2
        )
        electron_counts = (1, 1)
        unrestricted = False
    else:
        case = next(case for case in compare_pyscf.CASES if case.name == name)
        runfile = case.runfile
        charge = case.charge
        ao_dimension = case.ao_dimension
        electron_counts = compare_pyscf.electron_counts(case)
        unrestricted = case.method == "uhf"

    binary = os.environ.get("RUSTIQ_BIN")
    prefix = [binary] if binary else ["cargo", "run", "--quiet", "--"]
    bundle = tmp_path / "calculation.rustiq"
    output = compare_pyscf.run_command(
        [
            *prefix,
            "run",
            str(runfile),
            "--artifact",
            str(bundle),
            "--format",
            "json",
        ],
        env=rustiq_env,
    )
    hf = json.loads(output)["calculation"]["hf"]
    assert hf["converged"]
    filename = tmp_path / "orbitals.molden"
    export_args = [
        *prefix,
        "artifact",
        "export",
        str(bundle),
        "--format",
        "molden",
        "--calculation",
        "0",
        "-o",
        str(filename),
    ]
    if name == "mixed-d":
        failed = subprocess.run(
            export_args, check=False, env=rustiq_env, capture_output=True, text=True
        )
        assert failed.returncode == 1
        assert "mixed Cartesian and spherical representations" in failed.stderr
        assert not filename.exists()
        return
    stdout = compare_pyscf.run_command(export_args, env=rustiq_env)
    assert stdout == ""
    mol, energies, coefficients, occupations, _, _ = molden.load(filename)
    mol.charge = charge  # Molden encodes electron counts through MO occupations.
    assert mol.nao_nr() == ao_dimension
    assert mol.nelec == electron_counts

    overlap = mol.intor_symmetric("int1e_ovlp")
    channels = (
        zip(energies, coefficients, occupations, strict=True)
        if unrestricted
        else [(energies, coefficients, occupations)]
    )
    for index, (orbital_energies, orbitals, occupation) in enumerate(channels):
        count = mol.nelec[index]
        np.testing.assert_array_equal(
            occupation,
            np.r_[
                np.full(count, 1 if unrestricted else 2),
                np.zeros(len(occupation) - count),
            ],
        )
        np.testing.assert_allclose(
            orbitals.T @ overlap @ orbitals,
            np.eye(orbitals.shape[1]),
            atol=1e-10,
            rtol=0,
        )
        assert np.isfinite(orbital_energies).all()

    # Evaluate the stored and imported basis functions independently at off-axis
    # points. This catches AO permutations and phases even for virtual orbitals.
    points = np.array([[0.28, -0.35, 0.93], [1.11, 0.62, -0.74], [-0.85, 0.41, 1.52]])
    with zipfile.ZipFile(bundle) as archive:
        entry = "calculations/calculation-0"
        context = json.loads(archive.read(f"{entry}/calculation.json"))
        ao_values = []
        for ao in context["basis"]:
            delta = points - ao["center"]
            radius_squared = (delta**2).sum(axis=1)
            value = np.zeros(len(points))
            for component in ao["components"]:
                angular = np.prod(delta ** component["angular_momentum"], axis=1)
                for primitive in component["primitives"]:
                    value += (
                        angular
                        * primitive["coefficient"]
                        * np.exp(-primitive["exponent"] * radius_squared)
                    )
            ao_values.append(value)
        stored_ao = np.array(ao_values).T
        imported_ao = mol.eval_gto("GTOval_cart" if mol.cart else "GTOval_sph", points)
        paths = (
            ["coefficients/alpha.npy", "coefficients/beta.npy"]
            if unrestricted
            else ["coefficients.npy"]
        )
        energy_paths = (
            ["energies/alpha.npy", "energies/beta.npy"]
            if unrestricted
            else ["energies.npy"]
        )
        imported_channels = coefficients if unrestricted else (coefficients,)
        imported_energies = energies if unrestricted else (energies,)
        for path, energy_path, imported, orbital_energies in zip(
            paths, energy_paths, imported_channels, imported_energies, strict=True
        ):
            stored = np.load(io.BytesIO(archive.read(f"{entry}/orbitals/{path}")))
            stored_energies = np.load(
                io.BytesIO(archive.read(f"{entry}/orbitals/{energy_path}"))
            )
            np.testing.assert_array_equal(orbital_energies, stored_energies)
            np.testing.assert_allclose(
                imported_ao @ imported, stored_ao @ stored, atol=1e-10, rtol=0
            )

    # Evaluate the exported density directly, then compare with an independent SCF.
    mf = scf.UHF(mol) if unrestricted else scf.RHF(mol)
    density = mf.make_rdm1(coefficients, occupations)
    reconstructed = mf.energy_tot(dm=density)
    assert reconstructed == pytest.approx(hf["total_energy"], abs=1e-8, rel=0)
    if isinstance(name, int) or name in ("spherical-f", "spherical-g"):
        assert reconstructed == pytest.approx(mf.kernel(), abs=1e-8, rel=0)
        assert mf.converged
    else:
        reference, _, _ = compare_pyscf.pyscf_result(case)
        assert reconstructed == pytest.approx(reference, abs=case.tolerance, rel=0)


@pytest.mark.parametrize("l", [3, 4], ids=["f", "g"])
def test_synthetic_helium_hf_matches_pyscf(l: int, tmp_path: Path) -> None:
    """Check RHF in an s plus spherical f or g basis on helium."""
    import json
    import os

    pytest.importorskip("pyscf")
    from pyscf import gto, scf

    basis_name = f"synthetic-he-l{l}"
    source = json.loads(
        (
            compare_pyscf.REPO_ROOT
            / "tests/data/reference/RustiQ/basis_sets/sto-3g.json"
        ).read_text()
    )
    shell = lambda angular, exponent: {
        "function_type": "gto_spherical",
        "region": "",
        "angular_momentum": [angular],
        "exponents": [str(exponent)],
        "coefficients": [["1.0"]],
    }
    source["name"] = basis_name
    source["names"] = [basis_name]
    source["elements"] = {"2": {"electron_shells": [shell(0, 1.0), shell(l, 0.7)]}}
    store = tmp_path / "basis"
    store.mkdir()
    (store / f"{basis_name}.json").write_text(json.dumps(source))
    (tmp_path / "helium.xyz").write_text("1\nSynthetic helium\nHe 0 0 0\n")
    runfile = tmp_path / "calculation.toml"
    runfile.write_text(
        f'[basis]\nname = "{basis_name}"\n[molecule]\ngeometry = "helium.xyz"\n'
        '[method.hf]\nmethod = "Rhf"\nconvergence_threshold = 1e-10\n'
    )
    binary = os.environ.get("RUSTIQ_BIN")
    prefix = [binary] if binary else ["cargo", "run", "--quiet", "--"]
    env = dict(os.environ, RUSTIQ_DATA_BASIS=str(store), RUSTIQ_AUTO_DOWNLOAD="0")
    result = json.loads(
        compare_pyscf.run_command(
            [*prefix, "run", str(runfile), "--format", "json"], env=env
        )
    )
    hf = result["calculation"]["hf"]
    mol = gto.M(
        atom="He 0 0 0",
        unit="Bohr",
        basis={"He": [[0, [1.0, 1.0]], [l, [0.7, 1.0]]]},
        verbose=0,
    )
    mf = scf.RHF(mol)
    mf.conv_tol = 1e-12
    energy = mf.kernel()
    assert mf.converged and hf["converged"]
    assert hf["orthogonalization"]["effective_rank"] == mol.nao == 2 * l + 2
    assert hf["total_energy"] == pytest.approx(energy, abs=1e-10, rel=0)


@pytest.mark.parametrize(
    "name",
    [
        "h2-sto-3g-rhf-mp2",
        pytest.param("h2o-cc-pvdz-rhf-mp2", marks=pytest.mark.direct_mp2_exhaustive),
        "oh-6-31g-uhf-mp2",
        pytest.param("oh-cc-pvdz-uhf-mp2", marks=pytest.mark.direct_mp2_exhaustive),
        pytest.param(
            "oh-cc-pvdz-uhf-mp2-frozen", marks=pytest.mark.direct_mp2_exhaustive
        ),
        pytest.param("o2-cc-pvdz-uhf-mp2", marks=pytest.mark.direct_mp2_exhaustive),
        pytest.param("h2o-cc-pvtz-spherical", marks=pytest.mark.direct_mp2_exhaustive),
        pytest.param("h2o-cc-pvtz-cart", marks=pytest.mark.direct_mp2_exhaustive),
    ],
)
@pytest.mark.parametrize("strategy", ["stored", "direct"])
def test_mp2_integral_strategies_match_pyscf(
    name: str, strategy: str, tmp_path: Path, rustiq_env: dict[str, str]
) -> None:
    """Use identical inputs and reference tolerances for both ERI strategies."""
    import re
    from dataclasses import replace

    if name.startswith("h2o-cc-pvtz"):
        base = next(
            case for case in compare_pyscf.CASES if case.name == "h2o-cc-pvdz-rhf-mp2"
        )
        cart = name.endswith("cart")
        basis_name = "cc-pvtz-cart" if cart else "cc-pvtz"
        basis_data = json.loads(
            (
                compare_pyscf.REPO_ROOT
                / "tests/data/reference/RustiQ/basis_sets/cc-pvtz.json"
            ).read_text()
        )
        if cart:
            for element in basis_data["elements"].values():
                for shell in element["electron_shells"]:
                    shell["function_type"] = "gto_cartesian"
        basis_data["name"] = basis_name
        store = Path(rustiq_env["RUSTIQ_DATA_HOME"]) / "rustiq/basis_sets"
        (store / f"{basis_name}.json").write_text(json.dumps(basis_data))
        original = replace(
            base,
            name=name,
            basis=basis_name,
            cartesian=cart,
            ao_dimension=65 if cart else 58,
            conv_tol=1e-10,
        )
        source = base.runfile.read_text(encoding="utf-8").replace(
            'name = "cc-pvdz"', f'name = "{basis_name}"'
        )
        source = source.replace(
            "convergence_threshold = 1e-12", "convergence_threshold = 1e-10"
        )
    elif name.startswith(("oh-cc-pvdz", "o2-cc-pvdz")):
        base = next(
            case for case in compare_pyscf.CASES if case.name == "oh-6-31g-uhf-mp2"
        )
        is_o2 = name.startswith("o2-")
        xyz = tmp_path / "o2.xyz" if is_o2 else base.xyz
        if is_o2:
            xyz.write_text("2\nO2 triplet\nO 0 0 0\nO 0 0 1.21\n", encoding="utf-8")
        original = replace(
            base,
            name=name,
            xyz=xyz,
            basis="cc-pvdz",
            spin=2 if is_o2 else 1,
            ao_dimension=28 if is_o2 else 19,
            frozen_orbitals=1 if name.endswith("frozen") else 0,
        )
        source = base.runfile.read_text(encoding="utf-8").replace(
            'name = "6-31g"', 'name = "cc-pvdz"'
        )
        source = source.replace(
            "multiplicity = 2", f"multiplicity = {original.spin + 1}"
        )
        source = source.replace(
            "frozen_orbitals = 0", f"frozen_orbitals = {original.frozen_orbitals}"
        )
    else:
        original = next(case for case in compare_pyscf.CASES if case.name == name)
        source = original.runfile.read_text(encoding="utf-8")
    source = re.sub(
        r"^geometry = .*$",
        lambda _: f"geometry = {json.dumps(str(original.xyz))}",
        source,
        flags=re.MULTILINE,
    )
    assert "[integrals]" not in source
    source += f'\n[integrals]\nstrategy = "{strategy}"\n'
    runfile = tmp_path / f"{strategy}.toml"
    runfile.write_text(source, encoding="utf-8")
    case = replace(original, runfile=runfile, tolerance=1e-9, mp2_tolerance=1e-8)
    if strategy != "direct" or not name.startswith("h2o-cc-pvtz"):
        assert_rustiq_matches_pyscf(case, rustiq_env)
        return

    artifact = tmp_path / "direct.rustiq"
    fresh = assert_rustiq_matches_pyscf(case, rustiq_env, artifact)
    assert fresh is not None
    binary = os.environ.get("RUSTIQ_BIN")
    prefix = [binary] if binary else ["cargo", "run", "--quiet", "--"]
    settings = tmp_path / "postscf.toml"
    settings.write_text("[method.mp2]\n", encoding="utf-8")
    result = json.loads(
        compare_pyscf.run_command(
            [
                *prefix,
                "run",
                str(artifact),
                "--post-scf",
                str(settings),
                "--format",
                "json",
            ],
            env=rustiq_env,
        )
    )
    assert result["summary"] == {"succeeded": 1, "skipped": 0, "failed": 0}
    restored = result["calculations"][0]["methods"][0]["result"]
    assert restored["correlation_energy"] == pytest.approx(
        fresh["correlation_energy"], abs=1e-10, rel=0
    )
