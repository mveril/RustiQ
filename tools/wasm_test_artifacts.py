"""Collect Cargo's WebAssembly test executables and run the same set in each host."""

from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import sys
from pathlib import Path
from typing import TextIO

ROOT = Path(__file__).resolve().parents[1]
PACKAGES = {"crates/rustiq-core", "crates/rustiq-input", "crates/rustiq-types"}


def collect(messages: TextIO, output: Path, runner: Path, root: Path = ROOT) -> None:
    output.mkdir()
    tests = output / "tests"
    tests.mkdir()
    shutil.copyfile(runner, output / "wasm-bindgen-test-runner")
    entries = []
    seen = set()
    build_finished = False
    for line in messages:
        message = json.loads(line)
        if message.get("reason") == "compiler-message":
            diagnostic = message["message"].get("rendered")
            if diagnostic:
                print(diagnostic, file=sys.stderr, end="")
        if message.get("reason") == "build-finished":
            build_finished = message.get("success") is True
        if (
            message.get("reason") != "compiler-artifact"
            or not message.get("profile", {}).get("test")
            or not message.get("executable")
        ):
            continue
        binary = Path(message["executable"]).resolve(strict=True)
        if binary.suffix != ".wasm":
            raise ValueError(f"Unexpected test executable: {binary}")
        if binary in seen:
            continue
        seen.add(binary)
        package = (
            Path(message["manifest_path"]).resolve().parent.relative_to(root).as_posix()
        )
        if package not in PACKAGES:
            raise ValueError(f"Unexpected test package: {package}")
        name = f"{len(entries):02d}-{binary.name}"
        shutil.copyfile(binary, tests / name)
        entries.append({"package": package, "file": name})
    if not build_finished:
        raise ValueError("Cargo did not report a successful test build")
    if {entry["package"] for entry in entries} != PACKAGES:
        raise ValueError("Expected WebAssembly test executables for core, input and types")
    (output / "manifest.json").write_text(json.dumps(entries, indent=2) + "\n")
    print(f"Collected {len(entries)} WebAssembly test executables")


def run(directory: Path, root: Path = ROOT) -> None:
    directory = directory.resolve(strict=True)
    entries = json.loads((directory / "manifest.json").read_text())
    if {entry["package"] for entry in entries} != PACKAGES:
        raise ValueError("Expected WebAssembly test executables for core, input and types")
    files = [entry["file"] for entry in entries]
    if (
        len(files) != len(set(files))
        or set(files) != {file.name for file in (directory / "tests").iterdir()}
        or any(Path(name).name != name or not name.endswith(".wasm") for name in files)
    ):
        raise ValueError("Artifact files do not match test manifest")
    runner = directory / "wasm-bindgen-test-runner"
    runner.chmod(0o755)
    failed = []
    for entry in entries:
        name = entry["file"]
        print(f"Running {entry['package']} / {name}", flush=True)
        result = subprocess.run(
            [str(runner), str(directory / "tests" / name)],
            cwd=root / entry["package"],
            check=False,
        )
        if result.returncode:
            failed.append(name)
    if failed:
        raise SystemExit(f"WebAssembly test executable failures: {', '.join(failed)}")
    print(f"All {len(entries)} WebAssembly test executables passed")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    pack = sub.add_parser("collect")
    pack.add_argument("output", type=Path)
    pack.add_argument("runner", type=Path)
    execute = sub.add_parser("run")
    execute.add_argument("directory", type=Path)
    args = parser.parse_args()
    if args.command == "collect":
        collect(sys.stdin, args.output, args.runner)
    else:
        run(args.directory)


if __name__ == "__main__":
    main()
