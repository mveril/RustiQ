"""Build packages extracted from the Cargo archives used for release."""

import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile


def main():
    packages = ("rustiq-chem-input", "rustiq-chem-core", "rustiq-chem")
    metadata = json.loads(
        subprocess.check_output(
            ["cargo", "metadata", "--locked", "--format-version", "1", "--no-deps"]
        )
    )
    versions = {package["name"]: package["version"] for package in metadata["packages"]}
    target = Path(metadata["target_directory"])
    subprocess.run(
        ["cargo", "package", "--workspace", "--locked", "--no-verify"], check=True
    )
    with tempfile.TemporaryDirectory(prefix="rustiq-packages-") as directory:
        root = Path(directory)
        archives = {name: root / f"{name}-{versions[name]}" for name in packages}
        for path in archives.values():
            with tarfile.open(target / "package" / f"{path.name}.crate") as archive:
                archive.extractall(root, filter="data")

        # Use the packaged manifests and resolve their package-name dependencies
        # against sibling archives. Cargo only changes the extracted lockfiles.
        env = {**os.environ, "CARGO_TARGET_DIR": str(target / "archive-verification")}
        overrides = []
        for name in packages[:2]:
            overrides.extend(
                ["--config", f'patch.crates-io.{name}.path={json.dumps(str(archives[name]))}']
            )
        for name, options in (
            ("rustiq-chem-input", ["--examples", "--lib"]),
            ("rustiq-chem-core", ["--no-default-features", "--lib"]),
            ("rustiq-chem-core", ["--features", "input", "--example", "parse_input"]),
            ("rustiq-chem", ["--all-features", "--bin", "rustiq"]),
        ):
            subprocess.run(
                ["cargo", "build", *overrides, "--manifest-path",
                 str(archives[name] / "Cargo.toml"), *options],
                cwd=root,
                env=env,
                check=True,
            )


if __name__ == "__main__":
    main()
