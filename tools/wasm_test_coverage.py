"""Summarize which native test cases also ran in the WebAssembly CI job."""

import argparse
import re
from html import escape
from pathlib import Path


ANSI = re.compile(r"\x1b\[[0-?]*[ -/]*[@-~]")
RUNNING = re.compile(r"Running .+ \((.+)\)$")
CARGO_HASH = re.compile(r"-[0-9a-f]{16}(?:\.wasm|\.exe)?$")
NATIVE_TEST = re.compile(r"(.+): test$")
WASM_TEST = re.compile(r"test (.+) \.\.\. (ok|FAILED|ignored)(?:, (.*))?$")
WASM_RESULT = re.compile(r"test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored;")


def inventory(log, *, wasm):
    """Match by Cargo test executable and fully qualified test name."""
    suites = {}
    current = None
    pattern = WASM_TEST if wasm else NATIVE_TEST
    for raw in log.splitlines():
        line = ANSI.sub("", raw).strip()
        if line.startswith("Doc-tests "):
            current = None
            continue
        if suite := RUNNING.fullmatch(line):
            executable = Path(suite[1]).name
            name = CARGO_HASH.sub("", executable)
            if name == executable or name in suites:
                raise ValueError(f"Unrecognized or duplicate Cargo test suite: {executable}")
            current = suites[name] = {}
        elif current is not None and (test := pattern.fullmatch(line)):
            name = test[1]
            if name in current:
                raise ValueError(f"Duplicate test name in suite: {name}")
            current[name] = (test[2], test[3]) if wasm else ("listed", None)
        elif wasm and current is not None and (result := WASM_RESULT.match(line)):
            if sum(map(int, result.groups())) != len(current):
                raise ValueError("WASM runner totals do not match parsed test cases")
    if not suites or (not wasm and not any(suites.values())):
        raise ValueError("No native test cases or WASM test executables found")
    return suites


def markdown(native, wasm):
    names = sorted(native.keys() | wasm.keys())
    lines = [
        "## Native vs. WebAssembly test coverage",
        "",
        "Native cases are listed, not executed again. WASM counts are from Node.js runs.",
        "Unit and integration tests only; doctests are excluded from this report.",
        "An absent WASM case is not necessarily incompatible.",
        "",
        "| Suite | Native listed | Also ran on WASM | Native absent on WASM | WASM ignored | WASM-only run |",
        "| --- | ---: | ---: | ---: | ---: | ---: |",
    ]
    missing, ignored = [], []
    for suite in names:
        local = native.get(suite, {}).keys()
        remote = wasm.get(suite, {})
        skipped = {name for name, (status, _) in remote.items() if status == "ignored"}
        ran = remote.keys() - skipped
        absent = local - remote.keys()
        lines.append(
            f"| <code>{escape(suite)}</code> | {len(local)} | {len(local & ran)} "
            f"| {len(absent)} | {len(skipped)} | {len(ran - local)} |"
        )
        missing.extend(f"{suite}::{name}" for name in sorted(absent))
        for name in sorted(skipped):
            reason = remote[name][1]
            ignored.append(f"{suite}::{name}" + (f" ({reason})" if reason else ""))

    for title, cases in (
        ("Native cases absent on WASM", missing),
        ("Explicitly ignored on WASM", ignored),
    ):
        if cases:
            lines += [
                "",
                f"<details><summary>{title} ({len(cases)})</summary>",
                "",
                *[f"- <code>{escape(case)}</code>" for case in cases],
                "",
                "</details>",
            ]
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("native_log", type=Path)
    parser.add_argument("wasm_log", type=Path)
    args = parser.parse_args()
    print(
        markdown(
            inventory(args.native_log.read_text(encoding="utf-8"), wasm=False),
            inventory(args.wasm_log.read_text(encoding="utf-8"), wasm=True),
        ),
        end="",
    )


if __name__ == "__main__":
    main()
