from unittest import TestCase

from wasm_test_coverage import inventory, markdown


class WasmCoverageTests(TestCase):
    def test_compare_suites_ignores_doctests_and_preserves_ignored_reason(self):
        native = inventory(
            "\x1b[1m     Running\x1b[0m unittests src/lib.rs (target/debug/deps/core-1234567890abcdef)\n"
            "same: test\nnative: test\nunix_file: test\n"
            "     Running tests/extra.rs (target/debug/deps/extra-1234567890abcdef)\n"
            "same: test\n",
            wasm=False,
        )
        wasm = inventory(
            "     Running unittests src/lib.rs (target/wasm/debug/deps/core-abcdef1234567890.wasm)\n"
            "test same ... ok\ntest wasm ... ok\ntest unix_file ... ignored, needs <filesystem>\n"
            "test result: ok. 2 passed; 0 failed; 1 ignored; 0 filtered out\n"
            "     Running tests/extra.rs (target/wasm/debug/deps/extra-abcdef1234567890.wasm)\n"
            "no tests to run!\n"
            "   Doc-tests core\ntest src/lib.rs - sample (line 1) ... ok\n",
            wasm=True,
        )
        report = markdown(native, wasm)
        self.assertIn("| <code>core</code> | 3 | 1 | 1 | 1 | 1 |", report)
        self.assertIn("| <code>extra</code> | 1 | 0 | 1 | 0 | 0 |", report)
        self.assertIn("extra::same", report)
        self.assertIn("core::unix_file (needs &lt;filesystem&gt;)", report)
        self.assertNotIn("sample (line 1)", report)

    def test_wasm_zero_tests_still_produces_an_inventory(self):
        suites = inventory(
            "Running tests/extra.rs (target/wasm/debug/deps/extra-abcdef1234567890.wasm)\n"
            "no tests to run!\n",
            wasm=True,
        )
        self.assertEqual(suites, {"extra": {}})

    def test_rejects_mismatched_runner_totals(self):
        with self.assertRaisesRegex(ValueError, "totals"):
            inventory(
                "Running tests/extra.rs (target/wasm/debug/deps/extra-abcdef1234567890.wasm)\n"
                "test result: ok. 1 passed; 0 failed; 0 ignored; 0 filtered out\n",
                wasm=True,
            )
