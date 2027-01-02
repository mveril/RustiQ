"""Build packages extracted from the Cargo archives used for release."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile


def main():
    packages = ("rustiq-chem-types", "rustiq-chem-input", "rustiq-chem-core", "rustiq-chem")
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
        root = Path(directory).resolve()
        archives = {name: root / f"{name}-{versions[name]}" for name in packages}
        for path in archives.values():
            with tarfile.open(target / "package" / f"{path.name}.crate") as archive:
                archive.extractall(root, filter="data")

        # Use the packaged manifests and resolve their package-name dependencies
        # against sibling archives. Cargo only changes the extracted lockfiles.
        env = {**os.environ, "CARGO_TARGET_DIR": str(target / "archive-verification")}
        overrides = []
        for name in packages[:-1]:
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

        verify_consumers(root, archives, versions, overrides, env)


def verify_consumers(root, archives, versions, overrides, env):
    input_package = "rustiq-chem-input"
    core_package = "rustiq-chem-core"
    sources = Path(__file__).with_name("package-consumers")
    env = {**env, "RUSTIQ_ARCHIVE_CORE": str(archives[core_package])}
    for variant, dependency, features, forbidden in (
        ("input", input_package, "[]", (core_package,)),
        ("core", core_package, "[]", (input_package, "nickel-lang-core")),
        ("core_input", core_package, '["input"]', ()),
    ):
        project = root / f"consumer-{variant}"
        (project / "src").mkdir(parents=True)
        shutil.copyfile(sources / f"{variant}.rs", project / "src/main.rs")
        (project / "Cargo.toml").write_text(
            f'[package]\nname = "archive-consumer-{variant}"\n'
            'version = "0.0.0"\nedition = "2021"\n'
            f'[dependencies.{dependency}]\n'
            f'version = "={versions[dependency]}"\n'
            f'path = {json.dumps(str(archives[dependency]))}\n'
            f'default-features = false\nfeatures = {features}\n',
            encoding="utf-8",
        )
        metadata = json.loads(subprocess.check_output(
            ["cargo", "metadata", *overrides, "--format-version", "1"],
            cwd=project, env=env,
        ))
        for package in metadata["packages"]:
            name = package["name"]
            if name in forbidden:
                raise ValueError(f"{variant} unexpectedly depends on {name}")
            if name in archives and Path(package["manifest_path"]).parent.resolve() != archives[name]:
                raise ValueError(f"{variant} resolved {name} outside the package archives")
        # Cargo metadata has now locked the verified package graph. In
        # particular, do not build or run a consumer with a registry copy.
        subprocess.run(
            ["cargo", "run", "--locked", *overrides], cwd=project, env=env, check=True
        )


if __name__ == "__main__":
    main()
