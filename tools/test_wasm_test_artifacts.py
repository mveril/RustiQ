"""Regression tests for the shared WebAssembly test artifact."""

from __future__ import annotations

import io
import json
from pathlib import Path
from unittest.mock import patch

import pytest
from wasm_test_artifacts import PACKAGES, collect, run


def messages(root: Path, packages=PACKAGES, *, success=True):
    records = []
    for index, package in enumerate(sorted(packages)):
        manifest = root / package / "Cargo.toml"
        manifest.parent.mkdir(parents=True)
        manifest.touch()
        binary = root / f"test-{index}.wasm"
        binary.write_bytes(b"wasm")
        records.append(
            {
                "reason": "compiler-artifact",
                "profile": {"test": True},
                "executable": str(binary),
                "manifest_path": str(manifest),
            }
        )
    # Cargo can report the same artifact more than once.
    records.extend(records[:1])
    records.append({"reason": "build-finished", "success": success})
    return io.StringIO("\n".join(map(json.dumps, records)))


def stage(tmp_path):
    runner = tmp_path / "runner"
    runner.touch()
    directory = tmp_path / "artifact"
    collect(messages(tmp_path), directory, runner, root=tmp_path)
    return directory


def test_collect_and_run_each_binary_once_in_its_package(tmp_path):
    directory = stage(tmp_path)
    entries = json.loads((directory / "manifest.json").read_text())
    assert len(entries) == len(PACKAGES)
    with patch("wasm_test_artifacts.subprocess.run") as execute:
        execute.return_value.returncode = 0
        run(directory, root=tmp_path)
    assert execute.call_count == len(PACKAGES)
    for call, entry in zip(execute.call_args_list, entries, strict=True):
        assert call.kwargs["cwd"] == tmp_path / entry["package"]
        assert call.args[0][1] == str(directory / "tests" / entry["file"])


@pytest.mark.parametrize(
    "success,packages", [(False, PACKAGES), (True, {"crates/rustiq-core"})]
)
def test_reject_incomplete_build(tmp_path, success, packages):
    runner = tmp_path / "runner"
    runner.touch()
    with pytest.raises(ValueError):
        collect(
            messages(tmp_path, packages, success=success),
            tmp_path / "artifact",
            runner,
            root=tmp_path,
        )


def test_missing_artifact_fails_before_running(tmp_path):
    directory = stage(tmp_path)
    next((directory / "tests").iterdir()).unlink()
    with (
        pytest.raises(ValueError, match="manifest"),
        patch("wasm_test_artifacts.subprocess.run") as execute,
    ):
        run(directory, root=tmp_path)
    execute.assert_not_called()


def test_runtime_failure_is_not_hidden(tmp_path):
    directory = stage(tmp_path)
    with patch("wasm_test_artifacts.subprocess.run") as execute:
        execute.return_value.returncode = 1
        with pytest.raises(SystemExit, match="executable failures"):
            run(directory, root=tmp_path)
    assert execute.call_count == len(PACKAGES)
