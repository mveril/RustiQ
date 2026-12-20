#!/usr/bin/env bash
# Run from the repository root with cc-pVDZ already installed.
set -euo pipefail

output=$(mkdir -p "${1:?Supply an output directory}" && cd "$1" && pwd)
export RAYON_NUM_THREADS="${RAYON_NUM_THREADS:-12}"
export RUSTIQ_BENCH_STAGES=1
export LC_ALL=C
time_command=${GNU_TIME:-time}
"$time_command" --version > "$output/time-version.txt"
build_dir=${CARGO_TARGET_DIR:-target}
sample=samples/chorismic-acid/cc-pvdz
cp "$sample/molecule.xyz" "$output/molecule.xyz"
# Keep these comparisons conventional even though the public sample uses DF-JK.
awk '
    /^\[integrals\]$/ { in_integrals = 1; next }
    /^\[/ { in_integrals = 0 }
    !in_integrals { print }
    END {
        print "[integrals]"
        print "representation = \"conventional\""
        print "strategy = \"direct\""
        print "schwarz_threshold = 1e-12"
        print "memory_limit = \"8 GiB\""
    }
' "$sample/calculation.toml" > "$output/direct.toml"
sed 's/^strategy = "direct"/strategy = "stored"/' "$output/direct.toml" > "$output/stored.toml"
{
    git rev-parse HEAD
    rustc -vV
    uname -sm
    printf 'RAYON_NUM_THREADS=%s\n' "$RAYON_NUM_THREADS"
} > "$output/environment.txt"

cargo build --locked --release --features bench,experimental-stored-integral
cp "$build_dir/release/rustiq" "$output/rustiq-integral"
cargo build --locked --release --features bench
cp "$build_dir/release/rustiq" "$output/rustiq-native"

run_case() {
    local name=$1 binary=$2 strategy=$3
    "$time_command" -f '%e %M' -o "$output/$name.resources" \
        "$output/$binary" run "$output/$strategy.toml" --no-auto-download --format json \
        > "$output/$name.json" 2> "$output/$name.stages"
}

# Omitting --cache-dir, --reuse and --artifact forces fresh ERI generation.
run_case integral-stored rustiq-integral stored
run_case integral-direct rustiq-native direct
run_case native-stored rustiq-native stored

python3 - "$output" <<'PYTHON'
import json
import sys
from pathlib import Path

output = Path(sys.argv[1])
summary = []
for name in ("native-stored", "integral-stored", "integral-direct"):
    stages = {}
    scf_fock = 0.0
    for line in (output / f"{name}.stages").read_text().splitlines():
        if line.startswith("rustiq-bench "):
            _, stage, seconds = line.split()
            stages[stage] = stages.get(stage, 0.0) + float(seconds)
            if stage == "fock_contraction" and "hf_setup" in stages:
                scf_fock += float(seconds)
    wall, peak_rss = (output / f"{name}.resources").read_text().split()
    hf = json.loads((output / f"{name}.json").read_text())["calculation"]["hf"]
    summary.append({
        "configuration": name,
        "wall_seconds": float(wall),
        "peak_rss_kib": int(peak_rss),
        "total_hf_energy_hartree": hf["total_energy"],
        "converged": hf["converged"],
        "iterations": hf["iterations"],
        "scf_seconds_excluding_fock": stages["hf_scf"] - scf_fock,
        "stage_seconds": stages,
    })

(output / "comparison.json").write_text(json.dumps(summary, indent=2) + "\n")
PYTHON
