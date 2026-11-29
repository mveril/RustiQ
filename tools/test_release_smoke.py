import hashlib
import json
import subprocess
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from release_smoke import (
    H2_ENERGY,
    H2_TOLERANCE,
    ManualSnippets,
    check_command_result,
    exercise_manual,
    hf_result,
    nickel_results,
    occupied_orbitals,
    read_molden,
    result_json,
    run,
    validate,
    verify_checksum,
)


class ReleaseSmokeTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.archive = self.root / "bundle.tar.gz"
        content = self.root / "archive-content"
        content.mkdir()
        (content / "rustiq").write_text("controlled executable placeholder")
        manual = content / "manual/html"
        (manual / "mathjax").mkdir(parents=True)
        for name in [
            "index.html",
            "mathjax/MathJax.js",
            "mermaid-test.min.js",
            "mermaid-init-test.js",
        ]:
            (manual / name).write_text("controlled manual asset")
        for name in (
            "LICENSE-MIT",
            "LICENSE-APACHE",
            "COPYING",
            "DISTRIBUTION.md",
            "THIRD-PARTY-NOTICES.txt",
        ):
            (content / name).write_text("document")
        with tarfile.open(self.archive, "w:gz") as bundle:
            bundle.add(content / "rustiq", arcname="rustiq")
            bundle.add(manual, arcname="manual/html")
            for name in (
                "LICENSE-MIT",
                "LICENSE-APACHE",
                "COPYING",
                "DISTRIBUTION.md",
                "THIRD-PARTY-NOTICES.txt",
            ):
                bundle.add(content / name, arcname=name)
        self.checksum = self.root / "bundle.tar.gz.sha256"
        self.checksum.write_text(
            hashlib.sha256(self.archive.read_bytes()).hexdigest() + "  bundle.tar.gz\n"
        )

    def tearDown(self):
        self.temp.cleanup()

    def runner(self):
        def execute(binary, args, cwd, env, log):
            log.write_text("controlled\n")
            if args == ["--version"]:
                return "rustiq 0.1.0-alpha.1.dev\n"
            if args == ["--help"]:
                return "usage: rustiq"
            if args == ["--version", "--verbose"]:
                return (
                    "rustiq 0.1.0-alpha.1\n  Git commit                "
                    + "a" * 40
                    + "\n"
                )
            if args == ["docs", "--print-path"]:
                return str(binary.parent / "manual/html/index.html") + "\n"
            if args == ["docs", "--web", "--print-path"]:
                return "https://mveril.github.io/RustiQ/dev/\n"
            return "ok"

        return execute

    def validate(self, runner=None):
        return validate(
            self.archive,
            self.root / "logs",
            self.checksum,
            command_runner=runner or self.runner(),
        )

    def test_missing_git_provenance(self):
        original = self.runner()

        def execute(binary, args, cwd, env, log):
            if args == ["--version", "--verbose"]:
                return "rustiq 0.1.0-alpha.1\n  Git commit                unknown\n"
            return original(binary, args, cwd, env, log)

        with self.assertRaisesRegex(ValueError, "lacks Git provenance"):
            self.validate(runner=execute)

    def test_wrong_relocated_manual_is_rejected(self):
        original = self.runner()

        def execute(binary, args, cwd, env, log):
            if args == ["docs", "--print-path"]:
                return "https://mveril.github.io/RustiQ/\n"
            return original(binary, args, cwd, env, log)

        with self.assertRaisesRegex(ValueError, "DOCUMENTATION_FAILURE"):
            self.validate(runner=execute)

    def test_missing_manual_is_rejected(self):
        binary = self.root / "archive-content/rustiq"
        with tarfile.open(self.archive, "w:gz") as bundle:
            bundle.add(binary, arcname="rustiq")
            for name in (
                "LICENSE-MIT",
                "LICENSE-APACHE",
                "COPYING",
                "DISTRIBUTION.md",
                "THIRD-PARTY-NOTICES.txt",
            ):
                bundle.add(binary.parent / name, arcname=name)
        self.checksum.write_text(hashlib.sha256(self.archive.read_bytes()).hexdigest())
        with self.assertRaisesRegex(ValueError, "lacks the complete offline manual"):
            self.validate()

    def test_missing_executable(self):
        empty = self.root / "empty.tar.gz"
        with tarfile.open(empty, "w:gz"):
            pass
        checksum = Path(str(empty) + ".sha256")
        checksum.write_text(hashlib.sha256(empty.read_bytes()).hexdigest())
        with self.assertRaisesRegex(ValueError, "expected one rustiq"):
            validate(
                empty,
                self.root / "empty-logs",
                checksum,
                command_runner=self.runner(),
            )

    def test_invalid_archive(self):
        bad = self.root / "bad.zip"
        bad.write_text("not an archive")
        checksum = Path(str(bad) + ".sha256")
        checksum.write_text(hashlib.sha256(bad.read_bytes()).hexdigest())
        with self.assertRaisesRegex(ValueError, "invalid archive"):
            validate(
                bad,
                self.root / "bad-logs",
                checksum,
                command_runner=self.runner(),
            )

    def test_corrupted_checksum(self):
        self.checksum.write_text("0" * 64)
        with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
            self.validate()

    def test_checksum_exact_filename_and_gnu_format(self):
        digest = hashlib.sha256(self.archive.read_bytes()).hexdigest()
        self.checksum.write_text(f"{digest} *{self.archive.name}\n")
        verify_checksum(self.archive, self.checksum)
        self.checksum.write_text(f"{digest}  prefix-{self.archive.name}\n")
        with self.assertRaisesRegex(ValueError, "exact checksum entry"):
            verify_checksum(self.archive, self.checksum)

    def test_checksum_rejects_ambiguous_and_malformed_entries(self):
        digest = hashlib.sha256(self.archive.read_bytes()).hexdigest()
        self.checksum.write_text(
            f"{digest}  {self.archive.name}\n{digest} *{self.archive.name}\n"
        )
        with self.assertRaisesRegex(ValueError, "found 2"):
            verify_checksum(self.archive, self.checksum)
        self.checksum.write_text(f"{digest}  {self.archive.name}\nnot a checksum\n")
        with self.assertRaisesRegex(ValueError, "malformed"):
            verify_checksum(self.archive, self.checksum)

    def test_digest_only_checksum_requires_matching_sidecar(self):
        digest = hashlib.sha256(self.archive.read_bytes()).hexdigest()
        self.checksum.write_text(digest)
        verify_checksum(self.archive, self.checksum)
        wrong_name = self.root / "checksums.txt"
        wrong_name.write_text(digest)
        with self.assertRaisesRegex(ValueError, "digest-only checksum"):
            verify_checksum(self.archive, wrong_name)

    def test_checksum_accepts_blank_lines_in_dist_sidecar(self):
        digest = hashlib.sha256(self.archive.read_bytes()).hexdigest()
        for text in (
            f"{digest}  {self.archive.name}\n\n",
            f"\n{digest}  {self.archive.name}\n  \n",
            f"{digest}\n\n",
        ):
            with self.subTest(text=text):
                self.checksum.write_text(text, encoding="utf-8")
                verify_checksum(self.archive, self.checksum)

    def test_checksum_accepts_blank_lines_in_sha256_sum(self):
        digest = hashlib.sha256(self.archive.read_bytes()).hexdigest()
        summed = self.root / "sha256.sum"
        summed.write_text(f"\n{digest} *{self.archive.name}\n\n", encoding="utf-8")
        verify_checksum(self.archive, summed)

    def test_checksum_rejects_empty_and_malformed_contents(self):
        with self.assertRaisesRegex(ValueError, "contains no entries"):
            self.checksum.write_text("\n   \n", encoding="utf-8")
            verify_checksum(self.archive, self.checksum)
        self.checksum.write_text("not a digest\n", encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "malformed"):
            verify_checksum(self.archive, self.checksum)

    def test_missing_distribution_documents(self):
        for missing in (
            "LICENSE-MIT",
            "LICENSE-APACHE",
            "COPYING",
            "DISTRIBUTION.md",
            "THIRD-PARTY-NOTICES.txt",
        ):
            with self.subTest(missing=missing):
                content = self.root / "archive-content"
                with tarfile.open(self.archive, "w:gz") as bundle:
                    for path in content.iterdir():
                        if path.name != missing:
                            bundle.add(path, arcname=path.name)
                self.checksum.write_text(
                    hashlib.sha256(self.archive.read_bytes()).hexdigest()
                    + "  bundle.tar.gz\n"
                )
                with self.assertRaisesRegex(ValueError, missing):
                    self.validate()

    def test_success(self):
        with patch(
            "release_smoke.SCENARIOS", (("fixture-scenario", lambda _: "tested"),)
        ):
            result = self.validate()
        [scenario] = result["scenarios"]
        self.assertEqual(scenario["scenario"], "fixture-scenario")
        self.assertEqual(scenario["outcome"], "PASS")
        self.assertEqual(result["checksum"], "verified")
        self.assertEqual(result["startup"], "passed")


class ScenarioTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)

    def chapter(self, html):
        chapter = self.root / "tutorial.html"
        chapter.write_text(html, encoding="utf-8")
        return ManualSnippets(chapter)

    def test_missing_and_ambiguous_examples(self):
        example = (
            '<a id="example-geometry"></a>\n'
            '<pre><code class="language-text">2\nH2\nH 0 0 0\nH 0 0 1</code></pre>'
        )
        self.assertIn("H 0 0 1", self.chapter(example).example("geometry", "text"))
        for html in ("", example + example):
            with (
                self.subTest(html=html),
                self.assertRaisesRegex(
                    ValueError,
                    "tutorial.html: expected one text example with ID example-geometry",
                ),
            ):
                self.chapter(html).example("geometry", "text")

    def test_missing_packaged_basis_asset(self):
        chapter = self.chapter('<a id="offline-sto-3g" href="sto-3g.json">STO-3G</a>')
        with self.assertRaisesRegex(ValueError, "missing or invalid packaged asset"):
            chapter.linked_asset("offline-sto-3g", self.root)
        basis = self.root / "sto-3g.json"
        basis.write_text("{}")
        self.assertEqual(
            chapter.linked_asset("offline-sto-3g", self.root), basis.resolve()
        )

    def test_missing_documented_command(self):
        chapter = self.chapter(
            '<pre><code class="language-sh">rustiq run study.ncl  --pretty &gt; out.json</code></pre>'
        )
        chapter.check_command("rustiq run study.ncl --pretty > out.json")
        with self.assertRaisesRegex(ValueError, "missing documented command"):
            chapter.check_command("rustiq run arbitrary.toml")

    def hf(self, energy=H2_ENERGY, dimension=2):
        return {
            "schema_version": 1,
            "calculation": {
                "hf": {
                    "method": "RHF",
                    "converged": True,
                    "total_energy": energy,
                    "electronic_energy": energy - 0.7,
                    "nuclear_repulsion_energy": 0.7,
                    "orthogonalization": {
                        "ao_basis_dimension": dimension,
                        "effective_rank": dimension,
                    },
                },
            },
        }

    def test_reject_invalid_hf_results(self):
        for key, value in (
            ("method", "UHF"),
            ("converged", False),
            ("total_energy", -1),
            ("total_energy", None),
            ("total_energy", "invalid"),
            ("total_energy", float("nan")),
            ("total_energy", float("inf")),
            ("electronic_energy", float("-inf")),
        ):
            with self.subTest(key=key, value=value), self.assertRaises(ValueError):
                result = self.hf()
                result["calculation"]["hf"][key] = value
                hf_result(result, "RHF", H2_ENERGY, H2_TOLERANCE, 2)

    def test_invalid_json(self):
        for output in ("{broken", "\x1b[0m{}", "[]", '{"schema_version":2}'):
            with self.subTest(output=output), self.assertRaises(ValueError):
                result_json(output)

    def test_invalid_molden_and_occupations(self):
        path = self.root / "orbitals.molden"
        text = (
            "[Molden Format]\n[Atoms] AU\nH 1 1 0 0 0\n[GTO]\n[MO]\n"
            "Sym= A\nEne= -0.5\nSpin= Alpha\nOccup= 1\n1 1.0\n"
        )
        atoms = [("H", (0, 0, 0))]
        path.write_text(text)
        orbitals = read_molden(path, 1, atoms)
        occupied_orbitals(orbitals, "Alpha", 1, 1, 1)
        with self.assertRaisesRegex(ValueError, "invalid orbital occupation"):
            occupied_orbitals(orbitals, "Alpha", 1, 1, 2)
        with self.assertRaisesRegex(ValueError, "occupied orbitals"):
            occupied_orbitals(orbitals, "Alpha", 1, 0, 1)
        for invalid in (
            text.replace("Ene= -0.5", "Ene= inf"),
            text.replace("Alpha", "unknown"),
            text.replace("1 1.0", "2 1.0"),
            text.replace("H 1 1", "O 1 1"),
        ):
            path.write_text(invalid)
            with self.assertRaises(ValueError):
                read_molden(path, 1, atoms)

    def test_unexpected_exit_or_diagnostic(self):
        check_command_result(
            3, "Error: rustiq::scf::non_convergence", 3, "rustiq::scf::non_convergence"
        )
        with self.assertRaisesRegex(ValueError, "exit 0, expected 3"):
            check_command_result(0, "", 3, "rustiq::scf::non_convergence")
        with self.assertRaisesRegex(
            ValueError, "expected diagnostic rustiq::run::input_read_failed"
        ):
            check_command_result(
                1,
                "Error: rustiq::run::input_read_failed_extra",
                1,
                "rustiq::run::input_read_failed",
            )

    def test_timeout_preserves_partial_output(self):
        log = self.root / "timeout.log"
        timeout = subprocess.TimeoutExpired(
            "rustiq", 180, output=b"partial stdout", stderr=b"partial stderr"
        )
        with (
            patch("release_smoke.subprocess.run", side_effect=timeout),
            self.assertRaisesRegex(RuntimeError, "timeout.log"),
        ):
            run(Path("rustiq"), ["run", "test.toml"], self.root, {}, log)
        saved = log.read_bytes()
        self.assertIn(b"partial stdout", saved)
        self.assertIn(b"partial stderr", saved)

    def test_incorrect_batch_outcomes(self):
        result = {
            "schema_version": 1,
            "kind": "batch",
            "calculations": [
                {"status": "success", "result": self.hf()},
                {"status": "success", "result": self.hf(-1.126755313457, 4)},
            ],
        }
        self.assertAlmostEqual(nickel_results(json.dumps(result)), 0.009996005951)
        result["calculations"][0]["status"] = "error"
        with self.assertRaisesRegex(ValueError, "STO-3G: unexpected batch outcome"):
            nickel_results(json.dumps(result))
        result["calculations"].pop()
        with self.assertRaisesRegex(ValueError, "expected two Nickel outcomes"):
            nickel_results(json.dumps(result))

    def test_failures_do_not_hide_remaining_scenario_results(self):
        work = self.root / "work"
        work.mkdir()
        logs = self.root / "logs"
        logs.mkdir()

        def fail(_):
            raise ValueError("invalid scientific artifact")

        def succeed(scenario):
            self.assertEqual(scenario.work, work / "independent")
            return "completed"

        with (
            patch(
                "release_smoke.SCENARIOS", (("failure", fail), ("independent", succeed))
            ),
            self.assertRaisesRegex(ValueError, "MANUAL_WORKFLOW_FAILURE: failure"),
        ):
            exercise_manual(self.root, work, logs, None)
        results = json.loads((logs / "scenarios.json").read_text(encoding="utf-8"))
        self.assertEqual([row["outcome"] for row in results], ["FAIL", "PASS"])
        self.assertIn("invalid scientific artifact", results[0]["detail"])


if __name__ == "__main__":
    unittest.main()
