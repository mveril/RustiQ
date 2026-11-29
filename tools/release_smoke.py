#!/usr/bin/env python3
"""Validate a cargo-dist RustiQ archive by running its packaged executable."""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import time
import tomllib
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


def check_command_result(returncode, stderr, expected_exit, diagnostic):
    require(returncode == expected_exit, f"exit {returncode}, expected {expected_exit}")
    if diagnostic:
        codes = re.findall(r"rustiq::[a-z_]+(?:::[a-z_]+)*", stderr)
        require(diagnostic in codes, f"expected diagnostic {diagnostic}, got {codes}")


def run(
    binary, args, cwd, env, log, *, redirect=None, expected_exit=0, diagnostic=None
):
    command = [str(binary), *args]
    display = f"{binary.name} {' '.join(args)}"
    try:
        result = subprocess.run(
            command,
            cwd=cwd,
            env=env,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            timeout=180,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired) as error:
        stdout = getattr(error, "stdout", None) or b""
        stderr = getattr(error, "stderr", None) or b""
        log.write_bytes(
            f"$ {display}\n{error}\n--- stdout ---\n".encode()
            + stdout
            + b"\n--- stderr ---\n"
            + stderr
        )
        raise RuntimeError(f"{display}: {error}; see {log}") from error

    log.write_bytes(
        f"$ {display}\n--- stdout ---\n".encode()
        + result.stdout
        + b"\n--- stderr ---\n"
        + result.stderr
        + f"\nexit={result.returncode}\n".encode()
    )
    if redirect:
        (cwd / redirect).write_bytes(result.stdout)
    try:
        check_command_result(
            result.returncode,
            result.stderr.decode("utf-8", errors="replace"),
            expected_exit,
            diagnostic,
        )
        return result.stdout.decode("utf-8")
    except ValueError as error:
        raise RuntimeError(f"{display}: {error}; see {log}") from error


class ManualSnippets(HTMLParser):
    """Read explicitly identified examples and links from a packaged chapter."""

    def __init__(self, chapter: Path):
        super().__init__()
        self.chapter = chapter
        self.examples = {}
        self.links = {}
        self.commands = set()
        self.images = set()
        self.example_id = None
        self.language = None
        self.parts = []
        self.feed(chapter.read_text(encoding="utf-8"))
        self.close()

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        identity = attrs.get("id") or ""
        if tag == "a" and identity.startswith("example-"):
            self.example_id = identity.removeprefix("example-")
        if tag == "a" and identity and attrs.get("href"):
            self.links.setdefault(identity, []).append(attrs["href"])
        if tag == "img" and attrs.get("src"):
            self.images.add(attrs["src"])
        language = attrs.get("class") or ""
        if tag == "code":
            self.language = language.removeprefix("language-")
            self.parts = []

    def handle_data(self, data):
        if self.language is not None:
            self.parts.append(data)

    def handle_endtag(self, tag):
        if tag != "code" or self.language is None:
            return
        block = "".join(self.parts)
        if self.language in ("", "sh"):
            self.commands.update(
                " ".join(line.split())
                for line in block.splitlines()
                if line.lstrip().startswith("rustiq ")
            )
        if self.language and self.example_id is not None:
            self.examples.setdefault(self.example_id, []).append((self.language, block))
            self.example_id = None
        self.language = None

    def example(self, identity: str, language: str) -> str:
        matches = self.examples.get(identity, [])
        if len(matches) != 1 or matches[0][0] != language:
            raise ValueError(
                f"{self.chapter.name}: expected one {language} example "
                f"with ID example-{identity}, found {matches and [kind for kind, _ in matches]}"
            )
        return matches[0][1]

    def check_command(self, command: str) -> None:
        if command not in self.commands:
            raise ValueError(
                f"{self.chapter.name}: missing documented command {command!r}"
            )

    def local_asset(self, href: str, manual: Path) -> Path:
        asset = (self.chapter.parent / href).resolve()
        if not asset.is_relative_to(manual.resolve()) or not asset.is_file():
            raise ValueError(
                f"{self.chapter.name}: missing or invalid packaged asset {href!r}"
            )
        return asset



def require(condition, message):
    if not condition:
        raise ValueError(message)


def number(value, label):
    require(
        type(value) in (int, float) and math.isfinite(value),
        f"{label}: expected a finite number, got {value!r}",
    )
    return value


def close_to(value, expected, tolerance, label):
    value = number(value, label)
    require(
        abs(value - expected) <= tolerance,
        f"{label}: got {value:.12g}, expected {expected:.12g} (absolute tolerance {tolerance:g})",
    )
    return value


def result_json(output):
    require("\x1b" not in output, "ANSI escape in redirected JSON")

    def reject_constant(token):
        raise ValueError(f"invalid JSON numeric constant {token}")

    result = json.loads(output, parse_constant=reject_constant)
    require(
        isinstance(result, dict) and result.get("schema_version") == 1,
        "expected a version 1 JSON object",
    )
    return result


def hf_result(result, method, energy, tolerance, dimension, rank=None):
    hf = result["calculation"]["hf"]
    require(hf.get("method") == method, f"expected {method}, got {hf.get('method')!r}")
    require(hf.get("converged") is True, f"{method} did not converge")
    orthogonalization = hf["orthogonalization"]
    rank = dimension if rank is None else rank
    require(
        (
            orthogonalization.get("ao_basis_dimension"),
            orthogonalization.get("effective_rank"),
        )
        == (dimension, rank),
        f"expected AO dimension/rank {dimension}/{rank}, got {orthogonalization}",
    )
    total = close_to(
        hf.get("total_energy"), energy, tolerance, f"{method} total energy"
    )
    close_to(
        number(hf.get("electronic_energy"), "HF electronic energy")
        + number(hf.get("nuclear_repulsion_energy"), "HF nuclear repulsion"),
        total,
        1e-10,
        "HF energy components",
    )
    return hf


def post_scf_result(output, hf, correlation, total, tolerance):
    result = result_json(output)
    require(
        result.get("summary") == {"succeeded": 1, "skipped": 0, "failed": 0},
        f"unexpected Post-SCF summary {result.get('summary')!r}",
    )
    [calculation] = result["calculations"]
    [outcome] = calculation["methods"]
    require(
        calculation.get("source_index") == 0
        and outcome.get("method") == "mp2"
        and outcome.get("status") == "succeeded",
        "expected successful MP2 for saved reference 0",
    )
    mp2 = outcome["result"]
    require(mp2.get("reference") == hf["method"], "wrong saved HF reference")
    correction = close_to(
        mp2.get("correlation_energy"), correlation, tolerance, "MP2 correlation energy"
    )
    mp2_total = close_to(mp2.get("total_energy"), total, tolerance, "MP2 total energy")
    nuclear = close_to(
        mp2.get("nuclear_repulsion_energy"),
        hf["nuclear_repulsion_energy"],
        1e-10,
        "preserved nuclear repulsion",
    )
    close_to(
        number(mp2.get("electronic_energy"), "MP2 electronic energy") + nuclear,
        mp2_total,
        1e-10,
        "MP2 energy components",
    )
    close_to(
        hf["total_energy"] + correction, mp2_total, 1e-10, "HF plus MP2 correlation"
    )
    return mp2


def read_xyz(path):
    lines = path.read_text(encoding="utf-8").splitlines()
    count = int(lines[0])
    atoms = [
        (fields[0], tuple(number(float(v), "XYZ coordinate") for v in fields[1:]))
        for line in lines[2:]
        if (fields := line.split())
    ]
    require(
        count > 0
        and len(atoms) == count
        and all(len(coords) == 3 for _, coords in atoms),
        f"{path.name}: invalid XYZ atom count or coordinate columns",
    )
    return atoms


def check_coordinates(atoms, expected, tolerance):
    require(
        [element for element, _ in atoms] == [element for element, _ in expected],
        "atom identities or count differ",
    )
    for (_, coords), (_, reference) in zip(atoms, expected, strict=True):
        for axis, (actual, target) in enumerate(zip(coords, reference, strict=True)):
            close_to(actual, target, tolerance, f"atom coordinate axis {axis}")


def read_molden(path, dimension, expected_atoms):
    lines = path.read_text(encoding="utf-8").splitlines()
    require(
        lines and lines[0] == "[Molden Format]", f"{path.name}: missing Molden header"
    )
    atom_lines = lines[lines.index("[Atoms] AU") + 1 : lines.index("[GTO]")]
    atoms = []
    atomic_numbers = {"H": 1, "C": 6, "O": 8}
    for index, line in enumerate(atom_lines, start=1):
        element, serial, atomic_number, *coordinates = line.split()
        require(
            int(serial) == index and int(atomic_number) == atomic_numbers.get(element),
            f"{path.name}: invalid atom index or atomic number",
        )
        atoms.append(
            (element, tuple(float(value) * 0.529177210903 for value in coordinates))
        )
    check_coordinates(atoms, expected_atoms, 1e-8)

    orbitals = []
    fields = {}
    indices = []

    def finish_orbital():
        require(
            set(fields) == {"Sym", "Ene", "Spin", "Occup"},
            f"{path.name}: incomplete orbital metadata {fields}",
        )
        require(
            indices == list(range(1, dimension + 1)),
            f"{path.name}: invalid coefficient indices for orbital {len(orbitals) + 1}",
        )
        spin = fields["Spin"]
        require(
            spin in ("Alpha", "Beta"), f"{path.name}: invalid orbital spin {spin!r}"
        )
        orbitals.append(
            (
                spin,
                number(float(fields["Ene"]), "orbital energy"),
                number(float(fields["Occup"]), "orbital occupation"),
            )
        )

    for line in lines[lines.index("[MO]") + 1 :]:
        if not line.strip():
            continue
        if "=" in line:
            key, value = (part.strip() for part in line.split("=", 1))
            if key == "Sym" and fields:
                finish_orbital()
                fields = {}
                indices = []
            require(
                key not in fields and not indices,
                f"{path.name}: invalid orbital metadata order",
            )
            fields[key] = value
        else:
            index, coefficient = line.split()
            indices.append(int(index))
            number(float(coefficient), "orbital coefficient")
    finish_orbital()
    return orbitals


def occupied_orbitals(orbitals, spin, dimension, occupied, occupation):
    channel = [(energy, actual) for label, energy, actual in orbitals if label == spin]
    require(
        len(channel) == dimension,
        f"expected {dimension} {spin} orbitals, got {len(channel)}",
    )
    require(
        all(actual in (0, occupation) for _, actual in channel),
        f"{spin}: invalid orbital occupation",
    )
    filled = [energy for energy, actual in channel if actual == occupation]
    empty = [energy for energy, actual in channel if actual == 0]
    require(
        len(filled) == occupied,
        f"{spin}: expected {occupied} occupied orbitals, got {len(filled)}",
    )
    return filled, empty


class Scenario:
    def __init__(self, manual, work, invoke):
        self.manual = manual
        self.work = work
        self.invoke = invoke

    def chapter(self, name):
        return ManualSnippets(self.manual / f"{name}.html")

    def write(self, filename, text):
        path = self.work / filename
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def input(self, chapter, identity, language, filename):
        self.write(filename, chapter.example(identity, language))

    def command(
        self,
        chapter,
        command,
        log,
        *,
        cwd=None,
        redirect=None,
        expected_exit=0,
        diagnostic=None,
    ):
        documented = f"rustiq {command}"
        if redirect:
            documented += f" > {redirect}"
        chapter.check_command(documented)
        work = self.work if cwd is None else cwd
        return self.invoke(
            command.split(),
            log,
            work,
            redirect=redirect,
            expected_exit=expected_exit,
            diagnostic=diagnostic,
        )

    def download_basis(self, name="sto-3g"):
        chapter = self.chapter(
            "user-guide/examples" if name == "sto-3g" else "user-guide/nickel-studies"
        )
        self.command(chapter, f"basis download {name}", f"download-{name}")

    def setup_h2(self, *, basis=True):
        first = self.chapter("getting-started/first-calculation")
        self.input(first, "h2-xyz", "text", "h2.xyz")
        self.command(first, "init h2.xyz -o calculation.toml", "init")
        if basis:
            self.download_basis()
        return first

    def setup_tutorial(self, name, xyz):
        chapter = self.chapter(f"user-guide/examples/{name}")
        self.input(chapter, "xyz", "text", xyz)
        self.input(chapter, "hf", "toml", "inputs/calculation.toml")
        self.download_basis()
        return chapter


# Published values from the first-calculation and Nickel chapters.
H2_ENERGY = -1.116759307506
H2_TOLERANCE = 1e-9
# Rounded STO-3G correlation energy from the MP2 chapter.
H2_MP2_CORRELATION = -0.013138


def exercise_first_calculation(scenario):
    first = scenario.setup_h2()
    atoms = read_xyz(scenario.work / "h2.xyz")
    require(
        [symbol for symbol, _ in atoms] == ["H", "H"], "expected two hydrogen atoms"
    )
    config = tomllib.loads(
        (scenario.work / "calculation.toml").read_text(encoding="utf-8")
    )
    require(
        config["molecule"]["geometry"] == "h2.xyz",
        "init wrote an unexpected geometry path",
    )
    require(
        config["molecule"].get("charge", 0) == 0, "expected two electrons in neutral H₂"
    )
    require(
        config["method"]["hf"].get("method", "Auto") == "Auto",
        "init did not select Auto HF",
    )
    text = scenario.command(first, "run calculation.toml", "text")
    require(
        re.search(r"\bRHF\s+\(requested: Auto\)", text) and "SCF converged" in text,
        "terminal report did not show automatic RHF selection and convergence",
    )
    require(
        re.search(r"\bSTO-3G\s+\(2 functions\)", text),
        "terminal report did not show two basis functions",
    )
    energy = re.search(
        r"Total Energy \(including nuclear repulsion\):\s*([-+0-9.eE]+)\s+Hartree", text
    )
    require(energy is not None, "missing terminal HF total energy")
    json_report = scenario.command(first, "run calculation.toml --format json", "json")
    hf = hf_result(result_json(json_report), "RHF", H2_ENERGY, H2_TOLERANCE, 2)
    close_to(float(energy[1]), hf["total_energy"], 5.1e-7, "rounded terminal HF energy")
    return f"RHF {hf['total_energy']:.12f} Eh, two electrons and two basis functions"


def exercise_geometry(scenario):
    first = scenario.chapter("getting-started/first-calculation")
    geometry = scenario.chapter("user-guide/geometry")
    scenario.input(first, "h2-xyz", "text", "h2.xyz")
    scenario.command(geometry, "geometry info h2.xyz", "info")
    scenario.command(
        geometry, "geometry translate h2.xyz --dz 1 -o h2-shifted.xyz", "translate"
    )
    scenario.command(
        geometry,
        "geometry center h2-shifted.xyz --center geometry -o h2-centered.xyz",
        "center",
    )
    original = read_xyz(scenario.work / "h2.xyz")
    shifted = read_xyz(scenario.work / "h2-shifted.xyz")
    centered = read_xyz(scenario.work / "h2-centered.xyz")
    check_coordinates(
        shifted, [(symbol, (x, y, z + 1)) for symbol, (x, y, z) in original], 1e-6
    )
    check_coordinates(centered, original, 1e-6)
    for atoms in (shifted, centered):
        close_to(
            math.dist(atoms[0][1], atoms[1][1]),
            math.dist(original[0][1], original[1][1]),
            2e-6,
            "preserved H–H distance",
        )
    return "translation and geometric centering preserved the H–H distance"


def verify_bundle(scenario, chapter, filename, log, *, cwd=None):
    report = scenario.command(chapter, f"artifact verify {filename}", log, cwd=cwd)
    require(
        "Verification successful" in report
        and re.search(r"(?m)^\s*Verified:\s+2\s*$", report),
        f"{filename}: expected two verified payloads",
    )


def exercise_portable_bundles(scenario):
    scenario.setup_h2()
    chapter = scenario.chapter("user-guide/portable-bundles")
    scenario.command(chapter, "run calculation.toml --artifact h2.rustiq", "create")
    portable = scenario.work / "relocated bundle"
    portable.mkdir()
    (scenario.work / "h2.rustiq").rename(portable / "h2.rustiq")
    for filename in ("h2.xyz", "sto-3g.json", "calculation.toml"):
        (scenario.work / filename).unlink()
    scenario.input(chapter, "post-scf", "toml", "relocated bundle/postscf.toml")

    inspection = result_json(
        scenario.command(
            chapter, "artifact inspect h2.rustiq --format json", "inspect", cwd=portable
        )
    )
    require(
        inspection.get("kind") == "artifact-inspection"
        and inspection.get("payloads_verified") is False,
        "expected structural inspection of the unverified bundle",
    )
    [calculation] = inspection["calculations"]
    require(
        calculation.get("source_index") == 0,
        "bundle must contain one H₂ calculation at index 0",
    )
    require(
        {source["original_name"] for source in inspection["sources"]}
        == {"calculation.toml", "h2.xyz"},
        "bundle must contain the original runfile and geometry as provenance",
    )
    artifacts = calculation["artifacts"]
    require(
        len(artifacts) == 2
        and {artifact["name"] for artifact in artifacts} == {"ao_eri", "converged_hf"},
        "bundle must declare saved AO integrals and a converged HF reference",
    )
    verify_bundle(scenario, chapter, "h2.rustiq", "verify", cwd=portable)
    text = scenario.command(chapter, "run h2.rustiq", "rerun-text", cwd=portable)
    require(
        "SCF converged" in text, "direct rerun did not report fresh SCF convergence"
    )
    rerun = scenario.command(
        chapter,
        "run h2.rustiq --format json --pretty --color never",
        "rerun-json",
        cwd=portable,
    )
    hf = hf_result(result_json(rerun), "RHF", H2_ENERGY, H2_TOLERANCE, 2)
    report = scenario.command(
        chapter,
        "run h2.rustiq --post-scf postscf.toml --format json",
        "post-scf",
        cwd=portable,
    )
    post_scf_result(
        report, hf, H2_MP2_CORRELATION, H2_ENERGY + H2_MP2_CORRELATION, 5.1e-7
    )
    scenario.command(
        chapter,
        "artifact export h2.rustiq --format molden --calculation 0 -o h2.molden",
        "molden",
        cwd=portable,
    )
    expected = [("H", (0, 0, -0.37)), ("H", (0, 0, 0.37))]
    orbitals = read_molden(portable / "h2.molden", 2, expected)
    require(len(orbitals) == 2, "expected two H₂ spatial orbitals")
    occupied_orbitals(orbitals, "Alpha", 2, 1, 2)
    return "relocated and verified two payloads, reran SCF, restored HF for MP2, exported Molden"


def exercise_water(scenario):
    chapter = scenario.setup_tutorial("water", "h2o.xyz")
    scenario.input(chapter, "post-scf", "toml", "postscf.toml")
    output = scenario.command(
        chapter,
        "run inputs/calculation.toml --artifact hf.rustiq --format json",
        "hf",
        redirect="hf.json",
    )
    hf = hf_result(result_json(output), "RHF", -74.9630631541, 1e-8, 7)
    verify_bundle(scenario, chapter, "hf.rustiq", "verify-hf")
    output = scenario.command(
        chapter,
        "run hf.rustiq --post-scf postscf.toml --artifact mp2.rustiq --format json",
        "post-scf",
        redirect="mp2.json",
    )
    reference = json.loads(chapter.example("mp2-result", "json"))["result"]
    mp2 = post_scf_result(
        output, hf, reference["correlation_energy"], reference["total_energy"], 1e-8
    )
    close_to(
        mp2["electronic_energy"],
        reference["electronic_energy"],
        1e-8,
        "water MP2 electronic energy",
    )
    verify_bundle(scenario, chapter, "mp2.rustiq", "verify-mp2")
    return (
        f"RHF {hf['total_energy']:.10f} Eh, restored MP2 {mp2['total_energy']:.10f} Eh"
    )


def exercise_hydroxyl(scenario):
    chapter = scenario.setup_tutorial("hydroxyl-radical", "oh.xyz")
    config = tomllib.loads(
        (scenario.work / "inputs/calculation.toml").read_text(encoding="utf-8")
    )
    require(
        config["molecule"].get("charge") == 0
        and config["molecule"].get("multiplicity") == 2
        and config["method"]["hf"].get("method") == "Auto",
        "expected neutral doublet and Auto HF",
    )
    output = scenario.command(
        chapter,
        "run inputs/calculation.toml --artifact hf.rustiq --format json",
        "hf",
        redirect="hf.json",
    )
    hf = hf_result(result_json(output), "UHF", -74.3626692217, 5e-8, 6)
    spin = close_to(hf["spin"].get("s_squared"), 0.75326194, 2e-5, "OH spin squared")
    scenario.command(
        chapter, "artifact export hf.rustiq --format molden -o oh.molden", "molden"
    )
    atoms = read_xyz(scenario.work / "oh.xyz")
    orbitals = read_molden(scenario.work / "oh.molden", 6, atoms)
    occupied_orbitals(orbitals, "Alpha", 6, 5, 1)
    occupied_orbitals(orbitals, "Beta", 6, 4, 1)
    return f"UHF {hf['total_energy']:.10f} Eh, S² {spin:.8f}, five alpha and four beta electrons"


def exercise_benzene(scenario):
    chapter = scenario.setup_tutorial("benzene", "benzene.xyz")
    output = scenario.command(
        chapter,
        "run inputs/calculation.toml --artifact hf.rustiq --format json",
        "hf",
        redirect="hf.json",
    )
    hf = hf_result(result_json(output), "RHF", -227.8908322166, 1e-8, 36)
    scenario.command(
        chapter, "artifact export hf.rustiq --format molden -o benzene.molden", "molden"
    )
    orbitals = read_molden(
        scenario.work / "benzene.molden", 36, read_xyz(scenario.work / "benzene.xyz")
    )
    require(len(orbitals) == 36, "expected 36 restricted spatial orbitals")
    filled, virtual = occupied_orbitals(orbitals, "Alpha", 36, 21, 2)
    # Compare energies without matching coefficients, phases, or orbital indices.
    homo = close_to(max(filled), -0.27978734, 1e-6, "benzene HOMO")
    lumo = close_to(min(virtual), 0.26875127, 1e-6, "benzene LUMO")
    gap = close_to(lumo - homo, 0.54853861, 2e-6, "benzene frontier gap")
    script = chapter.example("jmol-script", "text")
    require(
        'load "benzene.molden"' in script
        and "mo 21" in script.splitlines()
        and "mo 22" in script.splitlines(),
        "packaged Jmol script does not select the frontier orbitals",
    )
    for name in ("benzene-homo-jmol.png", "benzene-lumo-jmol.png", "benzene-homo.png"):
        href = f"../images/{name}"
        require(href in chapter.images, f"benzene chapter does not reference {name}")
        image = chapter.local_asset(href, scenario.manual).read_bytes()
        require(
            image.startswith(b"\x89PNG\r\n\x1a\n") and len(image) > 33,
            f"{name}: invalid PNG",
        )
        if name.endswith("-jmol.png"):
            require(
                struct.unpack(">II", image[16:24]) == (1400, 1100),
                f"{name}: unexpected dimensions",
            )
            require(name in script, f"Jmol script does not write {name}")
    chapter.example("pyscf-script", "python")
    return f"RHF {hf['total_energy']:.10f} Eh, 21 occupied and 15 virtual orbitals, gap {gap:.8f} Eh"


def nickel_results(output):
    result = result_json(output)
    require(result.get("kind") == "batch", "expected a Nickel batch JSON document")
    outcomes = result["calculations"]
    require(len(outcomes) == 2, f"expected two Nickel outcomes, got {len(outcomes)}")
    energies = []
    for item, basis, dimension, expected in zip(
        outcomes, ("STO-3G", "6-31G"), (2, 4), (H2_ENERGY, -1.126755313457), strict=True
    ):
        require(
            item.get("status") == "success",
            f"{basis}: unexpected batch outcome {item.get('status')!r}",
        )
        hf = hf_result(item["result"], "RHF", expected, H2_TOLERANCE, dimension)
        energies.append(hf["total_energy"])
    return close_to(
        energies[0] - energies[1],
        0.009996005951,
        H2_TOLERANCE,
        "H₂ basis energy difference",
    )


def exercise_nickel_study(scenario):
    chapter = scenario.chapter("user-guide/nickel-studies")
    study = chapter.example("study", "nickel")
    basis_list = re.search(r"\blet\s+bases\s*=\s*(\[[^\]]+\])", study)
    require(
        basis_list is not None and json.loads(basis_list[1]) == ["sto-3g", "6-31g"],
        "documented Nickel basis order changed",
    )
    scenario.write("study.ncl", study)
    scenario.input(chapter, "xyz", "text", "molecule.xyz")
    scenario.download_basis()
    scenario.download_basis("6-31g")
    output = scenario.command(
        chapter,
        "run study.ncl --format json --pretty",
        "study",
        redirect="results.json",
    )
    gap = nickel_results(output)
    return f"STO-3G then 6-31G, dimensions and ranks 2 then 4, energy difference {gap:.12f} Eh"


def exercise_own_molecule(scenario):
    first = scenario.chapter("getting-started/first-calculation")
    chapter = scenario.chapter("getting-started/own-molecule")
    scenario.input(first, "h2-xyz", "text", "molecule.xyz")
    scenario.command(chapter, "init molecule.xyz -o calculation.toml", "init")
    require(
        (scenario.work / "calculation.toml").is_file(), "init did not create a runfile"
    )
    config = chapter.example("hf", "toml") + "\n" + chapter.example("mp2", "toml")
    scenario.write("calculation.toml", config)
    scenario.download_basis()
    output = scenario.command(
        chapter,
        "run calculation.toml --format json --pretty --artifact molecule.rustiq",
        "run",
        redirect="results.json",
    )
    result = result_json(output)
    hf = hf_result(result, "RHF", H2_ENERGY, H2_TOLERANCE, 2)
    mp2 = result["calculation"]["mp2"]
    require(mp2.get("method") == "RHF-MP2", "optional method did not run RHF-MP2")
    correlation = close_to(
        mp2.get("correlation_energy"),
        H2_MP2_CORRELATION,
        5.1e-7,
        "H₂ MP2 correlation energy",
    )
    close_to(
        mp2.get("total_energy"),
        hf["total_energy"] + correlation,
        1e-10,
        "HF plus MP2 correlation",
    )
    close_to(
        mp2.get("electronic_energy"),
        hf["electronic_energy"] + correlation,
        1e-10,
        "HF electronic energy plus MP2 correlation",
    )
    scenario.command(chapter, "artifact inspect molecule.rustiq", "inspect")
    verify_bundle(scenario, chapter, "molecule.rustiq", "verify")
    return (
        "generated and edited a runfile, ran RHF-MP2, inspected and verified its bundle"
    )


def exercise_diagnostics(scenario):
    scenario.setup_h2(basis=False)
    chapter = scenario.chapter("user-guide/diagnostic-codes")
    scenario.write("invalid.toml", "[molecule\n")
    scenario.command(
        chapter,
        "run invalid.toml",
        "invalid-input",
        expected_exit=1,
        diagnostic="rustiq::runfile::nickel",
    )
    scenario.command(
        chapter,
        "run calculation.toml --no-auto-download",
        "missing-basis",
        expected_exit=1,
        diagnostic="rustiq::basis::missing_offline",
    )
    scenario.download_basis()
    original = (scenario.work / "calculation.toml").read_text(encoding="utf-8")
    scenario.write(
        "invalid-state.toml",
        re.sub(r"(?m)^multiplicity\s*=.*\n", "", original).replace(
            "[molecule]", "[molecule]\nmultiplicity = 2"
        ),
    )
    scenario.command(
        chapter,
        "run invalid-state.toml",
        "invalid-state",
        expected_exit=1,
        diagnostic="rustiq::calculation::molecule",
    )
    limited = re.sub(r"(?m)^max_iterations\s*=.*\n", "", original)
    limited = limited.replace("[method.hf]", "[method.hf]\nmax_iterations = 1")
    scenario.write("one-iteration.toml", limited)
    report = scenario.command(
        chapter,
        "run one-iteration.toml --format json",
        "non-convergence",
        expected_exit=3,
        diagnostic="rustiq::scf::non_convergence",
    )
    require(
        result_json(report)["calculation"]["hf"].get("converged") is False,
        "expected an unconverged HF JSON result",
    )
    scenario.write("invalid.rustiq", "This is not a RustiQ archive.\n")
    scenario.command(
        chapter,
        "artifact inspect invalid.rustiq",
        "invalid-bundle",
        expected_exit=1,
        diagnostic="rustiq::artifact::open_failed",
    )
    return "five expected failures returned the documented codes and exit statuses"


SCENARIOS = (
    ("first-calculation", exercise_first_calculation),
    ("geometry", exercise_geometry),
    ("portable-bundles", exercise_portable_bundles),
    ("water-rhf-mp2", exercise_water),
    ("hydroxyl-uhf", exercise_hydroxyl),
    ("benzene-frontier-orbitals", exercise_benzene),
    ("nickel-study", exercise_nickel_study),
    ("own-molecule", exercise_own_molecule),
    ("diagnostics", exercise_diagnostics),
)


def exercise_manual(manual, work, log_dir, invoke):
    results = []
    for name, exercise in SCENARIOS:
        directory = work / name
        directory.mkdir()
        logs = log_dir / name
        logs.mkdir(exist_ok=True)

        def command(args, step, cwd, *, logs=logs, **kwargs):
            return invoke(args, logs / f"{step}.log", cwd, **kwargs)

        start = time.monotonic()
        try:
            detail = exercise(Scenario(manual, directory, command))
            outcome = "PASS"
        except (
            OSError,
            ValueError,
            KeyError,
            IndexError,
            TypeError,
            RuntimeError,
            subprocess.SubprocessError,
        ) as error:
            outcome = "FAIL"
            detail = f"{error} (logs: {logs})"
        elapsed = time.monotonic() - start
        print(f"{outcome} {name} ({elapsed:.2f} s) — {detail}", flush=True)
        results.append(
            {
                "scenario": name,
                "outcome": outcome,
                "seconds": round(elapsed, 3),
                "detail": detail,
            }
        )
    (log_dir / "scenarios.json").write_text(
        json.dumps(results, indent=2) + "\n", encoding="utf-8"
    )
    failed = [result["scenario"] for result in results if result["outcome"] == "FAIL"]
    if failed:
        raise ValueError(f"MANUAL_WORKFLOW_FAILURE: {', '.join(failed)}")
    return results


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

        downloaded_bases = set()

        def invoke(args, log, cwd, **kwargs):
            # Each scenario, including the relocated bundle directory, has its
            # own stores. The binary gets no inherited RustiQ configuration.
            stores = root / "stores" / cwd.relative_to(work)
            command_env = {
                **env,
                "HOME": str(stores),
                "USERPROFILE": str(stores),
                "APPDATA": str(stores / "appdata"),
                "XDG_CACHE_HOME": str(stores / "cache"),
                "RUSTIQ_DATA_BASIS": str(stores / "basis"),
                "RUSTIQ_CACHE_HOME": str(stores / "cache"),
            }
            if args[:2] == ["basis", "download"]:
                name = args[2]
                if name not in downloaded_bases:
                    shared_env = {**command_env, "RUSTIQ_DATA_BASIS": str(basis)}
                    result = command_runner(binary, args, cwd, shared_env, log, **kwargs)
                    downloaded_bases.add(name)
                else:
                    result = ""
                # Copy the downloaded store to preserve scenario isolation, including
                # the deliberately empty store used by the diagnostics scenario.
                shutil.copytree(basis, stores / "basis", dirs_exist_ok=True)
                return result
            return command_runner(binary, args, cwd, command_env, log, **kwargs)

        scenarios = exercise_manual(manual, work, log_dir, invoke)
        return {"checksum": "verified", "startup": "passed", "scenarios": scenarios}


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
        print(
            f"PASS: {args.archive.name}: {len(status['scenarios'])} scenarios; SHA-256 verified"
        )
        return 0
    except Exception as error:  # noqa: BLE001 - diagnostic boundary for CI
        print(f"FAIL: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stderr.reconfigure(encoding="utf-8")
    raise SystemExit(main())
