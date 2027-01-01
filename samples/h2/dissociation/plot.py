#!/usr/bin/env python3
"""Plot RustiQ batch JSON from rhf-uhf.ncl without guessing calculation identity."""

import argparse
import json
import math
from collections import defaultdict
from pathlib import Path

import matplotlib.pyplot as plt


def read_results(path: Path):
    document = json.loads(path.read_text(encoding="utf-8"))
    if (not isinstance(document, dict)
            or document.get("schema_version") not in {1, 2}
            or document.get("kind") != "batch"
            or not isinstance(document.get("calculations"), list)):
        raise ValueError("expected a RustiQ batch JSON document")

    points = defaultdict(dict)
    failures = []
    for index, entry in enumerate(document["calculations"]):
        if not isinstance(entry, dict):
            failures.append((index, "invalid batch entry"))
            continue
        status = entry.get("status")
        if status == "error":
            metadata = entry.get("metadata")
            label = metadata.get("label") if isinstance(metadata, dict) else None
            error = entry.get("error")
            message = error.get("message") if isinstance(error, dict) else None
            failures.append((index, f"{label or 'calculation failed'}: {message or 'no diagnostic'}"))
            continue
        result = entry.get("result")
        metadata = result.get("metadata") if isinstance(result, dict) else None
        if status not in {"success", "non_converged"} or not isinstance(metadata, dict):
            failures.append((index, f"{status or 'missing status'}; metadata unavailable"))
            continue
        try:
            distance = float(metadata["bond_length"])
            scan_index = metadata["scan_index"]
            method = metadata["method"]
            units = metadata["units"]
            basis = metadata["basis"]
            hf = result["calculation"]["hf"]
        except (KeyError, TypeError, ValueError) as error:
            failures.append((index, f"invalid result metadata: {error}"))
            continue
        if units != "Angstrom" or not isinstance(basis, str) or not basis.strip() or method not in ("RHF", "UHF"):
            failures.append((index, "unexpected method, basis, or coordinate unit"))
            continue
        if (type(scan_index) is not int or scan_index < 0
                or not math.isfinite(distance) or distance <= 0):
            failures.append((index, "invalid scan index or bond length"))
            continue
        if not isinstance(hf, dict) or hf.get("method") != method:
            failures.append((index, "metadata method does not match the HF result"))
            continue
        if status != "success" or not hf.get("converged", False):
            failures.append((index, f"{method} / {basis} at {distance:g} Å did not converge"))
            continue
        if scan_index in points[basis, method]:
            raise ValueError(f"duplicate {method} / {basis} scan index {scan_index}")
        energy = hf.get("total_energy")
        spin = hf.get("spin")
        s_squared = spin.get("s_squared") if isinstance(spin, dict) else None
        if (not isinstance(energy, (int, float)) or not math.isfinite(energy)
                or (method == "UHF" and (not isinstance(s_squared, (int, float))
                                          or not math.isfinite(s_squared)))):
            failures.append((index, "missing or invalid HF energy or spin value"))
            continue
        points[basis, method][scan_index] = {
            "distance": distance,
            "energy": energy,
            "s_squared": s_squared if method == "UHF" else None,
        }

    return points, failures


def plot(points, failures, output: Path | None, additional_output: Path | None = None):
    if failures:
        print(f"{len(failures)} calculation(s) failed or did not converge:")
        for index, reason in failures:
            print(f"  batch entry {index}: {reason}")

    if not any(points.values()):
        raise ValueError("no converged RHF or UHF results are available to plot")

    fig, axes = plt.subplots(2, 2, figsize=(12, 7), sharex="col")
    energy_axis, energy_zoom = axes[0]
    spin_axis, spin_zoom = axes[1]
    bases = sorted({basis for basis, _ in points})
    colors = dict(zip(bases, plt.rcParams["axes.prop_cycle"].by_key()["color"]))
    for (basis, method), series in sorted(points.items()):
        color = colors.get(basis)
        linestyle = "--" if method == "RHF" else "-"
        label = f"{basis} {method}"
        ordered = sorted(series.items())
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
            style = {
                "marker": "o",
                "markersize": 2.5,
                "linewidth": 1.5,
                "color": color,
                "linestyle": linestyle,
                "label": label if segment is segments[0] else None,
            }
            for axis in (energy_axis, energy_zoom):
                axis.plot(distances, energies, **style)
            spin = [(point[1], point[2]["s_squared"]) for point in segment
                    if point[2]["s_squared"] is not None]
            if spin:
                distances, values = zip(*spin)
                for axis in (spin_axis, spin_zoom):
                    axis.plot(distances, values, **style)

    energy_axis.set_ylabel("Total HF energy (Hartree)")
    fig.suptitle("H₂ dissociation")
    energy_axis.set_title("Full scan")
    energy_zoom.set_title("Zoom: 1.15–1.60 Å")
    energy_axis.legend()
    spin_axis.set_ylabel("⟨S²⟩")
    for axis in axes.flat:
        axis.grid(alpha=0.25)
    for axis in (spin_axis, spin_zoom):
        axis.set_xlabel("H–H distance (Å)")
        axis.axhline(0, color="#555", linestyle=":", linewidth=1, label="singlet target")
    spin_axis.legend()

    zoom_min, zoom_max = 1.15, 1.60
    spin_zoom.set_xlim(zoom_min, zoom_max)
    zoom_energies = [
        point["energy"]
        for series in points.values()
        for point in series.values()
        if zoom_min <= point["distance"] <= zoom_max
    ]
    if zoom_energies:
        low, high = min(zoom_energies), max(zoom_energies)
        padding = max((high - low) * 0.05, 1e-6)
        energy_zoom.set_ylim(low - padding, high + padding)

    fig.tight_layout()
    if output:
        fig.savefig(output, dpi=180)
        if additional_output and additional_output != output:
            fig.savefig(additional_output, dpi=180)
    else:
        plt.show()
    plt.close(fig)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("results", type=Path, help="RustiQ batch JSON file")
    parser.add_argument("--output", type=Path, help="save plot to this path instead of showing it")
    parser.add_argument("--zoom-output", type=Path, help="save an additional copy of the combined figure")
    arguments = parser.parse_args()
    try:
        plot(
            *read_results(arguments.results),
            arguments.output or arguments.zoom_output,
            arguments.zoom_output,
        )
    except (OSError, ValueError) as error:
        parser.exit(1, f"{parser.prog}: {error}\n")
