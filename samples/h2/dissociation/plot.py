#!/usr/bin/env python3
"""Plot RustiQ batch JSON from rhf-uhf.ncl without guessing calculation identity."""

import argparse
import json
from collections import defaultdict
from pathlib import Path

import matplotlib.pyplot as plt


def read_results(path: Path):
    document = json.loads(path.read_text(encoding="utf-8"))
    if (document.get("schema_version") != 1 or document.get("kind") != "batch"
            or not isinstance(document.get("calculations"), list)):
        raise ValueError("expected a RustiQ batch JSON document")

    points = defaultdict(dict)
    failures = []
    for index, entry in enumerate(document["calculations"]):
        status = entry.get("status")
        result = entry.get("result")
        metadata = result.get("metadata") if isinstance(result, dict) else None
        if status not in {"success", "non_converged"} or not isinstance(metadata, dict):
            failures.append((index, f"{status or 'missing status'}; metadata unavailable"))
            continue
        try:
            distance = float(metadata["bond_length"])
            scan_index = int(metadata["scan_index"])
            method = metadata["method"]
            units = metadata["units"]
            basis = metadata["basis"]
            hf = result["calculation"]["hf"]
        except (KeyError, TypeError, ValueError) as error:
            failures.append((index, f"invalid result metadata: {error}"))
            continue
        if units != "Angstrom" or basis != "sto-3g" or method not in {"RHF", "UHF"}:
            failures.append((index, "unexpected method, basis, or coordinate unit"))
            continue
        if hf.get("method") != method:
            failures.append((index, "metadata method does not match the HF result"))
            continue
        if status != "success" or not hf.get("converged", False):
            failures.append((index, f"{method} at {distance:g} Å did not converge"))
            continue
        if scan_index in points[method]:
            raise ValueError(f"duplicate {method} scan index {scan_index}")
        points[method][scan_index] = {
            "distance": distance,
            "energy": float(hf["total_energy"]),
            "s_squared": (hf.get("spin") or {}).get("s_squared"),
        }

    return points, failures


def plot(points, failures, output: Path | None):
    if not any(points.values()):
        raise ValueError("no converged RHF or UHF results are available to plot")
    if failures:
        print(f"{len(failures)} calculation(s) failed or did not converge:")
        for index, reason in failures:
            print(f"  batch entry {index}: {reason}")

    fig, (energy_axis, spin_axis) = plt.subplots(2, 1, figsize=(8, 7), sharex=True)
    for method, color in [("RHF", "#2563eb"), ("UHF", "#dc2626")]:
        ordered = sorted(points[method].items())
        if not ordered:
            continue
        # A failed batch entry can omit metadata. Split by the stored scan
        # index so lines never bridge a missing calculation.
        segments = []
        segment = []
        for scan_index, result in ordered:
            if segment and scan_index != segment[-1][0] + 1:
                segments.append(segment)
                segment = []
            segment.append((scan_index, result["distance"], result))
        if segment:
            segments.append(segment)
        for segment in segments:
            distances = [point[1] for point in segment]
            energies = [point[2]["energy"] for point in segment]
            energy_axis.plot(distances, energies, marker="o", markersize=2.5,
                             linewidth=1.5, color=color, label=method if segment is segments[0] else None)
            spin = [(point[1], point[2]["s_squared"]) for point in segment
                    if point[2]["s_squared"] is not None]
            if spin:
                spin_axis.plot([point[0] for point in spin], [point[1] for point in spin],
                               marker="o", markersize=2.5, linewidth=1.5,
                               color=color, label=method if segment is segments[0] else None)

    energy_axis.set_ylabel("Total HF energy (Hartree)")
    energy_axis.set_title("H₂ dissociation in STO-3G")
    energy_axis.grid(alpha=0.25)
    energy_axis.legend()
    spin_axis.set_xlabel("H–H distance (Å)")
    spin_axis.set_ylabel("⟨S²⟩")
    spin_axis.grid(alpha=0.25)
    if points["UHF"]:
        spin_axis.axhline(0, color="#555", linestyle=":", linewidth=1, label="singlet target")
        spin_axis.legend()
    fig.tight_layout()
    if output:
        fig.savefig(output, dpi=180)
    else:
        plt.show()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("results", type=Path, help="RustiQ batch JSON file")
    parser.add_argument("--output", type=Path, help="save plot to this path instead of showing it")
    arguments = parser.parse_args()
    plot(*read_results(arguments.results), arguments.output)
