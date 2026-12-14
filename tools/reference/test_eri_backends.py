"""Compare native and experimental stored ERIs built in separate Cargo configurations."""

import json
import os
import subprocess

import numpy as np
import pytest

from integrals import ATOL, CASES


@pytest.mark.requires_rust
def test_native_and_experimental_stored_eri_agree(tmp_path):
    outputs = []
    for name, features in (("native", []), ("experimental", ["--features", "experimental-stored-integral"])):
        directory = tmp_path / name
        directory.mkdir()
        env = dict(os.environ, RUSTIQ_INTEGRAL_OUTPUT=str(directory))
        subprocess.run(
            ["cargo", "test", "-p", "rustiq-chem-core", "--no-default-features", "--lib", *features,
             "integral_reference_tests::export_integral_validation"],
            env=env,
            check=True,
        )
        outputs.append(directory)

    for case, *_ in CASES:
        native, experimental = (
            json.loads((directory / f"{case}.json").read_text())
            for directory in outputs
        )
        assert native["nao"] == experimental["nao"]
        np.testing.assert_allclose(
            experimental["ERI"], native["ERI"], rtol=0, atol=ATOL,
            err_msg=f"{case}: stored ERI engines disagree",
        )
