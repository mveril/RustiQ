"""Check that a built CLI works offline, without repeating live PySCF comparisons."""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

from release_smoke import (
    H2_ENERGY,
    H2_MP2_CORRELATION,
    H2_TOLERANCE,
    close_to,
    hf_result,
    require,
    result_json,
)

ROOT = Path(__file__).resolve().parents[1]


def smoke(binary: Path) -> None:
    binary = binary.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="rustiq-ci-smoke-") as directory:
        data = Path(directory)
        store = data / "rustiq/basis_sets"
        store.mkdir(parents=True)
        shutil.copyfile(
            ROOT / "tests/data/reference/RustiQ/basis_sets/sto-3g.json",
            store / "sto-3g.json",
        )
        env = os.environ.copy()
        env.pop("RUSTIQ_DATA_BASIS", None)
        env.update(
            RUSTIQ_DATA_HOME=str(data),
            RUSTIQ_CACHE_HOME=str(data / "cache"),
            RUSTIQ_AUTO_DOWNLOAD="0",
        )
        runfile = ROOT / "samples/h2/sto-3g/mp2_calculation.toml"
        report = subprocess.run(
            [
                str(binary),
                "run",
                str(runfile),
                "--format",
                "json",
                "--no-auto-download",
            ],
            env=env,
            stdout=subprocess.PIPE,
            text=True,
            check=True,
            timeout=60,
        )
        result = result_json(report.stdout)
        hf = hf_result(result, "RHF", H2_ENERGY, H2_TOLERANCE, 2)
        mp2 = result["calculation"]["mp2"]
        require(mp2["method"] == "RHF-MP2", "expected RHF-MP2")
        correlation = close_to(
            mp2["correlation_energy"], H2_MP2_CORRELATION, 5.1e-7, "MP2 correlation"
        )
        close_to(
            mp2["total_energy"], hf["total_energy"] + correlation, 1e-10, "MP2 total"
        )
        print(f"Offline RHF-MP2 smoke passed: {mp2['total_energy']:.12f} Eh")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    smoke(parser.parse_args().binary)
