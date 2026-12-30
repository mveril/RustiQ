"""Regression tests for the CI Nix binary-cache boundary."""

import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import nix_ci_cache


class TestNixCiCache(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.directory = Path(self.temp.name).resolve()
        self.cache = self.directory / "cache"
        self.artifact = self.directory / "result-cargo-artifacts"

    def test_missing_cache_is_a_miss(self):
        with patch("nix_ci_cache.subprocess.run") as run:
            self.assertFalse(nix_ci_cache.restore(self.cache))
        run.assert_not_called()

    def test_import_uses_nix_and_only_the_local_cache(self):
        self.cache.mkdir()
        (self.cache / "nix-cache-info").touch()
        with patch("nix_ci_cache.subprocess.run") as run:
            self.assertTrue(nix_ci_cache.restore(self.cache))
        run.assert_called_once_with(
            ["nix", "copy", "--from", self.cache.as_uri(), "--all", "--no-check-sigs"],
            check=True,
        )

    def prepare(self, max_bytes=1024, copy_error=None):
        # Simulate the Nix store path and export without creating /nix locally.
        root = Path("/nix/store/0123456789-crane-artifacts")

        def copy(args, *, check):
            self.assertTrue(check)
            self.assertEqual(args[:3], ["nix", "copy", "--to"])
            self.assertTrue(args[3].endswith("?compression=zstd"))
            self.assertEqual(args[4], str(root))
            staged = next(self.directory.glob("rustiq-nix-cache-*")) / "cache"
            staged.mkdir()
            (staged / "nix-cache-info").write_text("StoreDir: /nix/store\n")
            (staged / "example.narinfo").write_bytes(b"data")
            if copy_error:
                raise copy_error

        with (
            patch.object(Path, "resolve", return_value=root),
            patch("nix_ci_cache.subprocess.run", side_effect=copy),
        ):
            return nix_ci_cache.prepare(self.cache, self.artifact, max_bytes)

    def test_prepare_replaces_stale_prefix_cache(self):
        self.cache.mkdir()
        (self.cache / "stale").touch()
        self.assertTrue(self.prepare())
        self.assertTrue((self.cache / "example.narinfo").is_file())
        self.assertFalse((self.cache / "stale").exists())

    def test_oversized_cache_is_not_published(self):
        self.assertFalse(self.prepare(max_bytes=1))
        self.assertFalse(self.cache.exists())

    def test_failed_copy_is_not_published(self):
        with self.assertRaises(subprocess.CalledProcessError):
            self.prepare(copy_error=subprocess.CalledProcessError(1, "nix"))
        self.assertFalse(self.cache.exists())
        self.assertFalse(list(self.directory.glob("rustiq-nix-cache-*")))

    @unittest.skipUnless(os.environ.get("RUSTIQ_TEST_NIX_CACHE") == "1", "requires Nix")
    def test_native_round_trip(self):
        fixture = self.directory / "cache-smoke.txt"
        fixture.write_text("RustiQ Nix CI cache round trip\n")
        root = Path(
            subprocess.check_output(
                ["nix", "store", "add-path", str(fixture)], text=True
            ).strip()
        )
        self.artifact.symlink_to(root)
        self.assertTrue(nix_ci_cache.prepare(self.cache, self.artifact))
        self.assertTrue(nix_ci_cache.restore(self.cache))
        self.assertEqual(root.read_bytes(), fixture.read_bytes())


if __name__ == "__main__":
    unittest.main()
