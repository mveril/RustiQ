"""Cache Crane outputs through Nix's binary-cache format, never its SQLite DB."""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

MAX_CACHE_BYTES = 2 * 1024**3


def restore(cache: Path) -> bool:
    if not (cache / "nix-cache-info").is_file():
        return False
    # Only the repository's developer-branch CI can save this cache. The
    # signature exception is scoped to importing these local CI artifacts;
    # all other Nix builds/substituters keep their normal signature policy.
    subprocess.run(
        ["nix", "copy", "--from", cache.as_uri(), "--all", "--no-check-sigs"],
        check=True,
    )
    return True


def prepare(cache: Path, artifact: Path, max_bytes: int = MAX_CACHE_BYTES) -> bool:
    root = artifact.resolve(strict=True)
    if root.parent != Path("/nix/store"):
        raise ValueError(f"Expected a Nix store output, got {root}")

    with tempfile.TemporaryDirectory(
        prefix="rustiq-nix-cache-", dir=cache.parent
    ) as tmp:
        staged = Path(tmp) / "cache"
        # Copy the dependency closure, including NAR metadata and references.
        # Do not keep old prefix-hit contents when generating a new cache.
        subprocess.run(
            ["nix", "copy", "--to", staged.as_uri() + "?compression=zstd", str(root)],
            check=True,
        )
        if not (staged / "nix-cache-info").is_file():
            raise ValueError("Nix did not create a binary cache")
        size = sum(path.stat().st_size for path in staged.rglob("*") if path.is_file())
        if size > max_bytes:
            print(
                f"::warning::Nix CI binary cache is {size} bytes; skipping oversized cache"
            )
            return False
        if cache.exists():
            shutil.rmtree(cache)
        staged.rename(cache)
    return True


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("restore", "prepare"))
    parser.add_argument("--artifact", type=Path, default=Path("result-cargo-artifacts"))
    args = parser.parse_args()
    cache = Path(os.environ["RUNNER_TEMP"]).resolve() / "rustiq-nix-binary-cache"
    ready = False
    try:
        if args.mode == "restore":
            if not restore(cache):
                print("No Nix CI binary cache to import")
        else:
            ready = prepare(cache, args.artifact)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        # A cache is an optimization. Nix's native import validates each
        # object; no raw database replacement can leave a half-merged store.
        print(f"::warning::Nix CI cache {args.mode} failed: {error}")
    if args.mode == "prepare":
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            print(f"ready={str(ready).lower()}", file=output)


if __name__ == "__main__":
    main()
