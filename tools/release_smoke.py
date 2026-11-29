#!/usr/bin/env python3
"""Validate a cargo-dist RustiQ archive by running its packaged executable."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import tarfile
import tempfile
import zipfile
from html.parser import HTMLParser
from pathlib import Path


def verify_checksum(archive: Path, checksum_file: Path) -> None:
    # cargo-dist may insert blank separator lines into .sha256 sidecars.
    # Ignore only empty/whitespace-only lines; malformed nonempty lines must
    # continue to fail the strict checksum validation below.
    lines = [
        line
        for line in checksum_file.read_text(encoding="utf-8").splitlines()
        if line.strip()
    ]
    if not lines:
        raise ValueError(
            f"SHA-256 checksum file contains no entries: {checksum_file.name}"
        )
    entries: list[tuple[str, str]] = []
    digest_only = len(lines) == 1 and re.fullmatch(r"[0-9a-fA-F]{64}", lines[0])
    if digest_only:
        if checksum_file.resolve() != Path(str(archive) + ".sha256").resolve():
            raise ValueError(
                "digest-only checksum is only valid in the archive's .sha256 sidecar"
            )
        entries.append((lines[0].lower(), archive.name))
    else:
        for line in lines:
            # dist's sha256.sum uses the standard sha256sum format.
            match = re.fullmatch(r"([0-9a-fA-F]{64}) ([ *])(.+)", line)
            if not match or "\\" in match.group(3):
                raise ValueError(
                    f"malformed SHA-256 checksum entry in {checksum_file.name}: {line!r}"
                )
            entries.append((match.group(1).lower(), match.group(3)))

    matching = [(value, name) for value, name in entries if name == archive.name]
    if len(matching) != 1:
        raise ValueError(
            f"expected one exact checksum entry for {archive.name} in {checksum_file.name}, found {len(matching)}"
        )
    digest = hashlib.sha256()
    with archive.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    if digest.hexdigest() != matching[0][0]:
        raise ValueError(
            f"SHA-256 mismatch for {archive.name} using {checksum_file.name}"
        )


def safe_extract(archive: Path, destination: Path) -> None:
    if zipfile.is_zipfile(archive):
        with zipfile.ZipFile(archive) as bundle:
            for member in bundle.infolist():
                target = (destination / member.filename).resolve()
                if not target.is_relative_to(destination.resolve()):
                    raise ValueError(f"unsafe archive path: {member.filename}")
            bundle.extractall(destination)
        return
    if tarfile.is_tarfile(archive):
        with tarfile.open(archive, "r:*") as bundle:
            for member in bundle.getmembers():
                target = (destination / member.name).resolve()
                if (
                    not target.is_relative_to(destination.resolve())
                    or member.issym()
                    or member.islnk()
                ):
                    raise ValueError(f"unsafe archive member: {member.name}")
            bundle.extractall(destination, filter="data")
        return
    raise ValueError(f"unsupported or invalid archive: {archive}")


def run(
    binary: Path, args: list[str], cwd: Path, env: dict[str, str], log: Path
) -> str:
    result = subprocess.run(
        [str(binary), *args],
        cwd=cwd,
        env=env,
        encoding="utf-8",
        capture_output=True,
        timeout=120,
        check=False,
    )
    log.write_text(
        f"$ {binary.name} {' '.join(args)}\n--- stdout ---\n{result.stdout}\n--- stderr ---\n{result.stderr}\nexit={result.returncode}\n",
        encoding="utf-8",
    )
    if result.returncode:
        raise RuntimeError(
            f"{binary.name} {' '.join(args)} failed ({result.returncode}); see {log.name}: {result.stderr.strip()}"
        )
    return result.stdout


class ManualSnippets(HTMLParser):
    """Read the code examples rendered into a chapter of the packaged manual."""

    def __init__(self, chapter: Path):
        super().__init__()
        self.chapter = chapter
        self.blocks: list[tuple[str, str]] = []
        self.language = None
        self.parts: list[str] = []
        self.feed(chapter.read_text(encoding="utf-8"))
        self.close()

    def handle_starttag(self, tag, attrs):
        language = dict(attrs).get("class") or ""
        if tag == "code" and language.startswith("language-"):
            self.language = language.removeprefix("language-")
            self.parts = []

    def handle_data(self, data):
        if self.language is not None:
            self.parts.append(data)

    def handle_endtag(self, tag):
        if tag == "code" and self.language is not None:
            self.blocks.append((self.language, "".join(self.parts)))
            self.language = None

    def example(self, language: str, prefix: str = "") -> str:
        matches = [
            block
            for kind, block in self.blocks
            if kind == language and block.startswith(prefix)
        ]
        if len(matches) != 1:
            raise ValueError(
                f"{self.chapter.name}: expected one {language} example "
                f"starting with {prefix!r}, found {len(matches)}"
            )
        return matches[0]

    def check_command(self, command: str) -> None:
        if not any(
            command in block.splitlines() for kind, block in self.blocks if kind == "sh"
        ):
            raise ValueError(
                f"{self.chapter.name}: missing documented command {command!r}"
            )


def exercise_manual(manual: Path, work: Path, invoke) -> str:
    first = ManualSnippets(manual / "getting-started/first-calculation.html")
    geometry = ManualSnippets(manual / "user-guide/geometry.html")
    bundles = ManualSnippets(manual / "user-guide/portable-bundles.html")
    (work / "h2.xyz").write_text(first.example("text", "2\n"), encoding="utf-8")
    (work / "sto-3g.json").write_text(first.example("json"), encoding="utf-8")
    (work / "postscf.toml").write_text(
        bundles.example("toml", "[method.mp2]"), encoding="utf-8"
    )
    expected_report = first.example("text", "SCF converged").splitlines()

    def example(chapter, command, log, cwd=work):
        chapter.check_command("rustiq " + command)
        return invoke(command.split(), log, cwd)

    def check_report(report, step, expected=expected_report):
        for line in expected:
            if line not in report:
                raise ValueError(f"{step}: missing documented report line {line!r}")

    example(geometry, "geometry info h2.xyz", "geometry-info")
    example(
        geometry,
        "geometry translate h2.xyz --dz 1 -o h2-shifted.xyz",
        "geometry-translate",
    )
    if not (work / "h2-shifted.xyz").is_file():
        raise ValueError("geometry translation did not write h2-shifted.xyz")
    example(first, "init h2.xyz -o calculation.toml", "init")
    example(first, "basis import sto-3g.json", "basis-import")
    report = example(first, "run calculation.toml", "calculation")
    check_report(report, "first calculation")

    example(bundles, "run calculation.toml --artifact h2.rustiq", "bundle-create")
    # Move the bundle away from the original inputs and give it an empty basis store.
    portable = work / "portable"
    portable.mkdir()
    (work / "h2.rustiq").rename(portable / "h2.rustiq")
    (work / "postscf.toml").rename(portable / "postscf.toml")
    inspect = json.loads(
        example(
            bundles,
            "artifact inspect h2.rustiq --format json",
            "bundle-inspect",
            portable,
        )
    )
    if inspect.get("schema_version") != 1 or len(inspect["calculations"]) != 1:
        raise ValueError("bundle inspection did not report one saved calculation")
    verification = example(
        bundles, "artifact verify h2.rustiq", "bundle-verify", portable
    )
    check_report(
        verification,
        "bundle verification",
        bundles.example("text", "Verification successful").splitlines(),
    )
    check_report(
        example(bundles, "run h2.rustiq", "bundle-rerun", portable), "bundle rerun"
    )
    rerun = example(
        bundles,
        "run h2.rustiq --format json --pretty --color never",
        "bundle-json",
        portable,
    )
    if "\x1b[" in rerun:
        raise ValueError("ANSI escape sequence in calculation JSON")
    result = json.loads(rerun)
    hf = result["calculation"]["hf"]
    if (
        result.get("schema_version") != 1
        or hf["method"] != "RHF"
        or hf["converged"] is not True
    ):
        raise ValueError("calculation JSON did not report a converged RHF result")
    check_report(
        f"SCF converged after {hf['iterations']} iterations.\n"
        f"Total Energy (including nuclear repulsion): {hf['total_energy']:.6f} Hartree",
        "JSON bundle rerun",
    )
    mp2 = example(
        bundles, "run h2.rustiq --post-scf postscf.toml", "bundle-mp2", portable
    )
    if "MP2 correlation energy:" not in mp2:
        raise ValueError("Post-SCF report did not contain the MP2 correlation energy")
    example(
        bundles,
        "artifact export h2.rustiq --format molden --calculation 0 -o h2.molden",
        "bundle-molden",
        portable,
    )
    if "[MO]" not in (portable / "h2.molden").read_text(encoding="utf-8"):
        raise ValueError("Molden export did not contain molecular orbitals")
    return expected_report[-1]


def validate(
    archive: Path,
    log_dir: Path,
    checksum: Path | None = None,
    command_runner=run,
) -> dict[str, object]:
    archive = archive.resolve()
    log_dir.mkdir(parents=True, exist_ok=True)
    try:
        if checksum:
            verify_checksum(archive, checksum.resolve())
        elif Path(str(archive) + ".sha256").exists():
            checksum = Path(str(archive) + ".sha256")
            verify_checksum(archive, checksum)
        elif (archive.parent / "sha256.sum").exists():
            checksum = archive.parent / "sha256.sum"
            verify_checksum(archive, checksum)
        else:
            raise ValueError("dist archive checksum file was not found")
    except (OSError, ValueError) as error:
        raise ValueError(f"CHECKSUM_FAILURE: {error}") from error

    with tempfile.TemporaryDirectory(prefix="rustiq-release-smoke-") as temporary:
        root = Path(temporary)
        extracted = root / "extracted"
        work = root / "work"
        basis = root / "basis"
        extracted.mkdir()
        work.mkdir()
        basis.mkdir()
        try:
            safe_extract(archive, extracted)
        except (OSError, ValueError, tarfile.TarError, zipfile.BadZipFile) as error:
            raise ValueError(f"EXTRACTION_FAILURE: {error}") from error
        relocated = root / "relocated archive with spaces"
        extracted.rename(relocated)
        extracted = relocated
        binaries = [
            p
            for p in extracted.rglob("rustiq*")
            if p.is_file() and p.name.lower() in {"rustiq", "rustiq.exe"}
        ]
        if len(binaries) != 1:
            raise ValueError(
                f"EXTRACTION_FAILURE: expected one rustiq executable in archive, found {len(binaries)}"
            )
        binary = binaries[0]
        for name in (
            "LICENSE-MIT",
            "LICENSE-APACHE",
            "COPYING",
            "DISTRIBUTION.md",
            "THIRD-PARTY-NOTICES.txt",
        ):
            if not any(p.is_file() for p in extracted.rglob(name)):
                raise ValueError(f"EXTRACTION_FAILURE: archive lacks {name}")
        clean_path = os.pathsep.join(
            [
                str(Path(os.environ.get("SystemRoot", "C:/Windows")) / "System32")
                if os.name == "nt"
                else "/usr/bin",
                "/bin",
            ]
        )
        env = {
            "PATH": clean_path,
            "HOME": str(root),
            "USERPROFILE": str(root),
            "TEMP": str(root),
            "TMP": str(root),
            "APPDATA": str(root / "appdata"),
            "XDG_CACHE_HOME": str(root / "cache"),
            "RUSTIQ_DATA_BASIS": str(basis),
            "RUSTIQ_CACHE_HOME": str(root / "cache"),
            "RUSTIQ_AUTO_DOWNLOAD": "0",
            "RUSTIQ_COLOR": "never",
            "NO_COLOR": "1",
        }
        if os.name == "nt":
            env["SystemRoot"] = os.environ.get("SystemRoot", "C:\\Windows")
        try:
            help_output = command_runner(
                binary, ["--help"], work, env, log_dir / "help.log"
            )
        except (OSError, RuntimeError, subprocess.SubprocessError) as error:
            raise RuntimeError(f"EXECUTABLE_STARTUP_FAILURE: {error}") from error
        if not help_output.strip():
            raise ValueError(
                "EXECUTABLE_STARTUP_FAILURE: rustiq --help produced no output"
            )
        try:
            manual = binary.parent / "manual/html"
            index = manual / "index.html"
            if not index.is_file() or not (manual / "mathjax/MathJax.js").is_file():
                raise ValueError("archive lacks the complete offline manual")
            if not list(manual.glob("mermaid-*.min.js")) or not list(
                manual.glob("mermaid-init-*.js")
            ):
                raise ValueError("archive lacks Mermaid assets")
            local = command_runner(
                binary, ["docs", "--print-path"], work, env, log_dir / "docs-local.log"
            ).strip()
            if Path(local) != index:
                raise ValueError(
                    f"relocated executable resolved the wrong manual: {local}"
                )
            online = command_runner(
                binary,
                ["docs", "--web", "--print-path"],
                work,
                env,
                log_dir / "docs-web.log",
            ).strip()
            version_line = command_runner(
                binary, ["--version"], work, env, log_dir / "docs-version.log"
            ).strip()
            version = version_line.split()[-1]
            development = "dev" in version.partition("-")[2].split("+", 1)[0].split(".")
            channel = "dev" if development else f"v{version}"
            expected = f"https://mveril.github.io/RustiQ/{channel}/"
            if online != expected:
                raise ValueError(f"unexpected online manual URL: {online}")
        except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
            raise ValueError(f"DOCUMENTATION_FAILURE: {error}") from error
        try:
            version_output = command_runner(
                binary, ["--version", "--verbose"], work, env, log_dir / "version.log"
            )
        except (OSError, RuntimeError, subprocess.SubprocessError) as error:
            raise RuntimeError(f"EXECUTABLE_STARTUP_FAILURE: {error}") from error
        if not re.search(
            r"^  Git commit\s+(?:[0-9a-f]{40}|[0-9a-f]{64})(?: \(dirty\))?$",
            version_output,
            re.MULTILINE,
        ):
            raise ValueError(
                "EXECUTABLE_STARTUP_FAILURE: packaged executable lacks Git provenance"
            )

        def invoke(args: list[str], step: str, cwd: Path) -> str:
            command_env = (
                env
                if cwd == work
                else {
                    **env,
                    "RUSTIQ_DATA_BASIS": str(root / "empty-basis"),
                }
            )
            return command_runner(
                binary, args, cwd, command_env, log_dir / f"{step}.log"
            )

        try:
            report = exercise_manual(manual, work, invoke)
        except (
            OSError,
            ValueError,
            KeyError,
            TypeError,
            RuntimeError,
            subprocess.SubprocessError,
        ) as error:
            raise ValueError(f"MANUAL_WORKFLOW_FAILURE: {error}") from error
        return {"checksum": "verified", "startup": "passed", "h2": report}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--checksum", type=Path)
    parser.add_argument("--logs", type=Path, default=Path("release-smoke-logs"))
    args = parser.parse_args()
    try:
        status = validate(
            args.archive,
            args.logs,
            args.checksum,
        )
        print(f"PASS: {args.archive.name}: {status['h2']}; SHA-256 verified")
        return 0
    except Exception as error:  # noqa: BLE001 - diagnostic boundary for CI
        print(f"FAIL: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
