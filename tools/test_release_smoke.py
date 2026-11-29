import hashlib
import json
import tarfile
import tempfile
import unittest
from html import escape
from pathlib import Path

from release_smoke import ManualSnippets, validate, verify_checksum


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
        chapters = {
            "getting-started/first-calculation": {
                "text": [
                    "2\nH2\nH 0 0 -0.37\nH 0 0 0.37\n",
                    (
                        "SCF converged after 2 iterations.\n"
                        "Total Energy (including nuclear repulsion): -1.116759 Hartree\n"
                    ),
                ],
                "json": ['{"name":"STO-3G"}'],
                "sh": [
                    (
                        "rustiq init h2.xyz -o calculation.toml\n"
                        "rustiq basis import sto-3g.json\n"
                        "rustiq run calculation.toml\n"
                    )
                ],
            },
            "user-guide/geometry": {
                "sh": [
                    (
                        "rustiq geometry info h2.xyz\n"
                        "rustiq geometry translate h2.xyz --dz 1 -o h2-shifted.xyz\n"
                    )
                ],
            },
            "user-guide/portable-bundles": {
                "text": ["Verification successful\n  Verified:     2\n"],
                "toml": ["[method.mp2]\nfrozen_orbitals = 0\n"],
                "sh": [
                    (
                        "rustiq run calculation.toml --artifact h2.rustiq\n"
                        "rustiq artifact inspect h2.rustiq --format json\n"
                        "rustiq artifact verify h2.rustiq\n"
                        "rustiq run h2.rustiq\n"
                        "rustiq run h2.rustiq --format json --pretty --color never\n"
                        "rustiq run h2.rustiq --post-scf postscf.toml\n"
                        "rustiq artifact export h2.rustiq --format molden --calculation 0 -o h2.molden\n"
                    ),
                ],
            },
        }
        for name, blocks in chapters.items():
            chapter = manual / (name + ".html")
            chapter.parent.mkdir(exist_ok=True)
            chapter.write_text(
                "".join(
                    f'<pre><code class="language-{language}">{escape(block)}</code></pre>'
                    for language, examples in blocks.items()
                    for block in examples
                ),
                encoding="utf-8",
            )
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

    def runner(self, *, json_output=None):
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
            if args[:2] == ["geometry", "translate"]:
                (cwd / "h2-shifted.xyz").touch()
            if args[:2] == ["basis", "import"]:
                self.assertEqual(
                    json.loads((cwd / args[2]).read_text()), {"name": "STO-3G"}
                )
            if "--artifact" in args:
                (cwd / "h2.rustiq").touch()
            if args[:2] == ["artifact", "inspect"]:
                self.assertFalse((cwd / "h2.xyz").exists())
                self.assertFalse(Path(env["RUSTIQ_DATA_BASIS"]).exists())
                return '{"schema_version":1,"calculations":[{}]}'
            if args[:2] == ["artifact", "verify"]:
                return "Verification successful\n  Verified:     2"
            if args[:2] == ["artifact", "export"]:
                (cwd / "h2.molden").write_text("[Molden Format]\n[MO]\n")
            if "--post-scf" in args:
                self.assertTrue((cwd / "postscf.toml").is_file())
                return "MP2 correlation energy: -0.013138 Hartree"
            if args[0] == "run" and "--format" not in args:
                return (
                    "SCF converged after 2 iterations.\n"
                    "Total Energy (including nuclear repulsion): -1.116759 Hartree"
                )
            if args[0] == "run":
                if isinstance(json_output, Exception):
                    raise json_output
                if json_output is not None:
                    return json_output
                return json.dumps(
                    {
                        "schema_version": 1,
                        "calculation": {
                            "hf": {
                                "converged": True,
                                "method": "RHF",
                                "iterations": 2,
                                "total_energy": -1.116759307396425,
                            }
                        },
                    }
                )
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

    def test_invalid_json(self):
        with self.assertRaisesRegex(ValueError, "MANUAL_WORKFLOW_FAILURE"):
            self.validate(self.runner(json_output="{broken"))

    def test_wrong_documented_energy(self):
        original = self.runner()

        def execute(binary, args, cwd, env, log):
            if args == ["run", "calculation.toml"]:
                return "SCF converged after 2 iterations."
            return original(binary, args, cwd, env, log)

        with self.assertRaisesRegex(ValueError, "missing documented report line"):
            self.validate(execute)

    def test_undocumented_command_is_rejected(self):
        with self.assertRaisesRegex(ValueError, "missing documented command"):
            chapter = self.root / "archive-content/manual/html/user-guide/geometry.html"
            ManualSnippets(chapter).check_command(
                "rustiq geometry info undocumented.xyz"
            )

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
        result = self.validate()
        self.assertEqual(result["checksum"], "verified")
        self.assertEqual(result["startup"], "passed")


if __name__ == "__main__":
    unittest.main()
