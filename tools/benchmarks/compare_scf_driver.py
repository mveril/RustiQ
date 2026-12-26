"""Compare end-to-end CLI results and elapsed times for two builds."""

import json
import os
import statistics
import subprocess
import sys
import time
from pathlib import Path


if len(sys.argv) != 3:
    sys.exit("Usage: python tools/benchmarks/compare_scf_driver.py BEFORE AFTER")

binaries = {"before": Path(sys.argv[1]).resolve(), "after": Path(sys.argv[2]).resolve()}
cases = [
    "samples/h2o/sto-3g/calculation.toml",
    "samples/oh/sto-3g/calculation.toml",
    "samples/oh/6-31g/calculation.toml",
]
environment = dict(os.environ, RAYON_NUM_THREADS="1", RUSTIQ_AUTO_DOWNLOAD="false")
for case in cases:
    results = {name: [] for name in binaries}
    for iteration in range(8):
        order = ("before", "after") if iteration % 2 == 0 else ("after", "before")
        for name in order:
            started = time.perf_counter()
            process = subprocess.run(
                [binaries[name], "run", case, "--no-auto-download", "--format", "json"],
                env=environment,
                capture_output=True,
                text=True,
                check=False,
            )
            elapsed = time.perf_counter() - started
            if process.returncode:
                sys.exit(f"{case} {name}: {process.returncode} {process.stderr}")
            hf = json.loads(process.stdout)["calculation"]["hf"]
            results[name].append((elapsed, hf))
    print(case)
    for name in binaries:
        median = statistics.median(elapsed for elapsed, _ in results[name][1:])
        print(name, "median_s", median, json.dumps(results[name][-1][1]))
