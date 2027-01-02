# Releasing RustiQ

RustiQ uses [dist](https://axodotdev.github.io/cargo-dist/) to build and
publish binary archives to GitHub Releases. crates.io publication runs in a
separate workflow. Registry lookup or dry-run failures block promotion; once
promoted, a registry publishing failure does not block the binary workflow.
Neither workflow creates a release from a GitHub Release event; both are
explicitly dispatched by promotion after a merge into `main`, and crates.io publication can also be
started manually for an existing tag.

## Beta.3 review

Rehearse the integrated candidate after the scientific workflow, diagnostic,
and onboarding changes have been reviewed. In addition to the portable-bundle,
MP2 and Molden smoke tests, repeat the DF-JK checks for the two large HF cases
in [issue #312](https://github.com/mveril/RustiQ/issues/312) with the final
candidate. Record the version, settings, runtime, memory usage and comparison
against the corresponding density-fitted reference. These are separate from
the six-target release rehearsal and do not establish validation in Molchanica.
Inspect each archive and its checksum, and verify relocated offline manuals and
platform executables before promotion.

## Binary releases

The repository-root `dist-workspace.toml` pins dist 0.34.0, selects only the
`rustiq-chem` CLI package, and lists the six supported targets. Pull requests
run `dist plan`; this checks the release plan without building or publishing
artifacts. The generated workflow also runs on non-main pull requests because
dist 0.34.0 does not expose a pull-request base-branch filter. A pull request
cannot enter the publishing jobs.

All six target builds use native GitHub-hosted runners: Linux x64 on
`ubuntu-22.04`, Linux ARM64 on `ubuntu-24.04-arm`, macOS Intel on
`macos-15-intel`, Apple Silicon on `macos-latest`, Windows x64 on `windows-2025`,
and Windows ARM64 on `windows-11-arm`. The configuration explicitly selects
the ARM runners and preserves the native Windows runners.

The
`rustiq-chem-core` library remains a build dependency and is not packaged as an
application. The generated workflow is `.github/workflows/release.yml`. It pins
`actions/upload-artifact` to an exact version. Because cargo-dist emits a major
version reference for that action, `dist-workspace.toml` sets
`allow-dirty = ["ci"]` so `dist plan` does not reject the exact pin as an
out-of-date generated workflow. Keep the pin synchronized with the intended
upload-artifact release when updating the workflow or cargo-dist. Preserve the
custom `build-manual` job, the local-build dependency on it, and the download
into `manual/html/` when regenerating the release workflow; generated defaults do
not contain this offline-manual integration. Preserve the static local-build job
name, `Build platform artifacts`, so pull requests that skip artifact builds
display a readable name before the target matrix is expanded.

### Release rehearsal

The **Release artifact smoke test** workflow runs automatically on pull requests
targeting `main`, testing the prospective merge commit. To rehearse another
revision, run **Actions → Release artifact smoke test → Run workflow** and select
the commit, branch, or tag. New runs cancel older rehearsals for the same pull
request or selected workflow ref. The six native build jobs use the
cargo-dist version pinned in `dist-workspace.toml` and upload the target
archives and checksums as `rustiq-packages-<target>`. The global job assembles
`rustiq-release-packages`, including the corresponding source archive and the
combined `sha256.sum`. Each smoke job downloads that same combined artifact
and verifies its target archive against the combined checksum before extraction.
The job summaries link the downloadable packages. GitHub requires a login to
download workflow artifacts before they expire.

The validator relocates the extracted archive to a directory with spaces.
It checks distribution notices, executable startup and Git provenance, and
the offline manual and its local assets. The scientific scenarios then run the
extracted executable from separate temporary working directories outside the
repository. Each has isolated basis and cache paths and disables automatic
basis downloading. The bundle relocation checks also remove the original
inputs and use a separate empty store and cache.

The scenarios read XYZ, TOML and Nickel snippets from identified examples in the
packaged HTML. They download each required basis once with the documented `rustiq basis download`
commands, then copy the downloaded data into the isolated scenario stores.
The test selects documented RustiQ commands and invokes them directly, capturing
redirected output without a shell. The scenario runs need only Python 3.12 or
newer, an internet connection, and the release archive with its checksum.
The rehearsal explicitly selects Python 3.12 on the Ubuntu x86-64 runner.

| Scenario | Main observations |
| --- | --- |
| First H₂ calculation | Generated TOML, automatic RHF selection, convergence, two basis functions, and agreement between terminal and JSON energies |
| Geometry | XYZ inspection, translation and geometric centering, with atom identities and H–H distance preserved |
| Portable bundles | Creation, inspection and payload verification, relocated direct SCF rerun, saved-reference MP2 and Molden export |
| Water | RHF and saved-reference MP2 energies and energy sums, with both bundles verified |
| Hydroxyl radical | Neutral doublet UHF, spin-squared expectation, and Molden alpha and beta occupations |
| Benzene | RHF and Molden frontier energies, gap and occupations, plus the packaged figures and scripts |
| Nickel study | Two ordered basis outcomes, dimensions and ranks, energies and differences, and redirected pretty JSON with default color handling |
| Own molecule | Generated and edited TOML, optional MP2, JSON results and verified portable bundle |
| Diagnostics | Invalid configuration, missing basis, invalid molecular state, SCF non-convergence and invalid bundle, with expected exit statuses and codes |

The suite compares energies and coordinates with explicit absolute tolerances
and checks consistency between values in a report. For example, the H₂ basis
study uses 1e-9 Hartree, and benzene frontier energies use 1e-6 Hartree. The
[reference comparisons](../scientific-scope.md#reference-comparisons) provide
independent scientific validation for their documented cases. The release
rehearsal covers the six GitHub runner environments. Browser rendering and
third-party visualization use [separate checks](documentation.md#external-visualization-checks).

Each native smoke job reports the outcome and elapsed time for every scenario,
including benzene. The uploaded `release-smoke-<target>` diagnostics include
`validation.log`, `release-smoke-logs/scenarios.json`, and command logs by
scenario with stdout, stderr and exit status or timeout details. A scenario
failure fails the job after the other scenarios have run. The corresponding
source archive requires a clean committed checkout.

The rehearsal has read-only repository permissions and supports `pull_request`
events targeting `main` and manual `workflow_dispatch` runs. It does not run dist's `host` command, upload
release assets, create a GitHub Release, create tags, or publish crates. It
complements `.github/workflows/release.yml`, whose dispatched release path builds
and publishes the release assets. Pull requests targeting `develop` continue
to use the generated plan-only check without the six-target rehearsal.

Each executable archive includes `rustiq` (named `rustiq.exe` on Windows),
the README, `LICENSE-MIT`, `LICENSE-APACHE`, `COPYING`, `DISTRIBUTION.md`, and
`THIRD-PARTY-NOTICES.txt`, and the complete offline manual in `manual/html/`.
The release workflow builds the validated Nix book once and downloads that
artifact into every native archive build. Archive rehearsals check the manual
after relocating the extracted tree. See [documentation checks](documentation.md)
for local archive preparation and the offline build process. RustiQ-authored source retains MIT OR Apache-2.0;
Malachite and ansi_colours retain their LGPL terms. `COPYING` supplies the GPLv3
text referenced by LGPLv3, rather than imposing GPLv3 on all RustiQ code. Unix archives use `.tar.gz`
and Windows archives use `.zip`. Dist adds a `.sha256` file for each archive
and a `sha256.sum` manifest. Installers are disabled. Tutorial inputs and basis downloads are available
inside the manual. The repository sample tree is distributed in the
corresponding source archive.

Each release also includes `rustiq-corresponding-source.tar.gz`, generated by
the dist extra-artifact command before publication. The command stages the
archive in `target/release-source/` so dist can copy it into `target/distrib/`.
The archive supplies the committed repository tree and all locked dependency
sources. The generated Cargo configuration allows registry-free
rebuilding. Dist's repository-only source tarball is disabled because it would
omit the dependency sources.
Dist treats this file as an extra artifact; it does not emit a separate
checksum for it in the release plan. Before publishing, verify that the source
archive is actually present in the release assets and corresponds to the tagged
commit. Its checksum can be calculated separately when verifying distribution
integrity.
See [licenses and redistribution](licensing.md) for rebuild instructions and
the requirements for package maintainers. The Nix package installs the same
notice documents into `share/doc/rustiq/manual/html`; its metadata describes RustiQ's
MIT/Apache terms and the bundled LGPL/MPL components.

To verify the assets listed in `sha256.sum` on Linux, download it and all listed
assets into one directory, then run:

```sh
sha256sum --check sha256.sum
```

On macOS, use the built-in `shasum` command:

```sh
shasum -a 256 --check sha256.sum
```

On Windows PowerShell, use the explicit manifest comparison in the
[installation guide](../getting-started/installation.md#verify-and-run-the-executable),
replacing its example archive filename with the archive for your target.

The archive target identifies the operating system and CPU architecture; it
does not guarantee compatibility with every Linux distribution or older
system library. The Linux GNU archives require a compatible glibc runtime.

## Maintaining the changelog

Maintain the repository-root [CHANGELOG.md](https://github.com/mveril/RustiQ/blob/develop/CHANGELOG.md)
by hand using Keep a Changelog categories and concise, user-facing entries.

1. Add notable implemented changes under `Unreleased` during development.
2. Review and edit the entries before each release, checking capabilities and
   limitations against the current code, tests, and documentation.
3. During release preparation, move the relevant entries into a versioned
   section, such as `## [0.1.0-beta.1] - YYYY-MM-DD`.
4. Replace `YYYY-MM-DD` with the actual release date and update the changelog's
   version and comparison links.
5. Leave an empty `## [Unreleased]` section for future changes, omitting empty
   categories.
6. After updating package versions as described below, run
   `dist plan --tag v0.1.0-beta.1 --output-format=json` (substitute the intended
   tag). Check that `announcement_github_body` contains the intended version's
   changelog entries and limitations, rather than only artifact download notes.
7. Finalize and commit the changelog with the release preparation changes
   before creating the release tag.

The first public beta should document the capabilities available at launch.
For subsequent beta releases, describe incremental changes instead of repeating
the complete feature inventory.

Before the first release, preserve the existing `Unreleased` link to the develop
branch's commit history: no beta release tag exists yet. When preparing
`v0.1.0-beta.1`, finalize the entries under a dated version heading and leave
`Unreleased` ready for future changes:

```markdown
## [Unreleased]

## [0.1.0-beta.1] - YYYY-MM-DD
```

Replace `YYYY-MM-DD` with the actual publication date. As part of that release
preparation, set the reference links to the following convention, which applies
after the first release:

```markdown
[Unreleased]: https://github.com/mveril/RustiQ/compare/v0.1.0-beta.1...HEAD
[0.1.0-beta.1]: https://github.com/mveril/RustiQ/releases/tag/v0.1.0-beta.1
```

For each subsequent release, add its version link and update the `Unreleased`
comparison to start from the latest published version. Until release preparation
begins, do not finalize the beta section or add links to an unpublished release.

Dist 0.34.0 has [built-in changelog support](https://axodotdev.github.io/cargo-dist/book/workspaces/simple-guide.html).
It discovers the root changelog and selects the matching version section for
release notes. It can also use `Unreleased` for prereleases, but release
preparation should still finalize a dated version section. The existing
workflow passes dist's `announcement_github_body` to `gh release create`;
no separate release-note generator or workflow change is needed.

## Preparing a release

Start from `develop` on a dedicated release preparation branch:

```sh
git switch -c chore/prepare-version develop
```


From the repository root, synchronize all three package versions, their internal
dependency requirements and the citation metadata:

- `Cargo.toml` (`rustiq-chem`)
- `crates/rustiq-core/Cargo.toml` (`rustiq-chem-core`)
- `crates/rustiq-input/Cargo.toml` (`rustiq-chem-input`)
- `crates/rustiq-types/Cargo.toml` (`rustiq-chem-types`)
- `Cargo.toml`'s `rustiq-core` and `rustiq-input` dependencies
- `crates/rustiq-core/Cargo.toml`'s `rustiq-input` dependency
- The `rustiq-chem-types` dependencies in the core and input manifests
- `CITATION.cff`

Update the installation examples in `README.md` and the installation chapter.

After editing the manifests, regenerate `Cargo.lock` and the corresponding
notices. The distribution script needs Python with `tarfile` extraction filters:
Python 3.12 or later, or the backported filters in Python 3.10.12+/3.11.4+.
This is independent of the optional PySCF environment. Enter the Nix `rust` or
`full` shell for the pinned notice generator, or install cargo-about 0.9.2
outside Nix, then run:

```sh
cargo update --workspace
cargo check --workspace --locked
cargo install cargo-about --version 0.9.2 --locked --features cli
python3 tools/distribution.py notices
python3 tools/distribution.py check
cargo deny --locked --workspace --all-features check
git add CHANGELOG.md CITATION.cff Cargo.toml crates/rustiq-core/Cargo.toml crates/rustiq-input/Cargo.toml crates/rustiq-types/Cargo.toml Cargo.lock README.md docs/src/getting-started/installation.md THIRD-PARTY-NOTICES.txt THIRD-PARTY-NOTICES.sha256
git commit -m "Prepare release X.Y.Z"
```

The publishing workflow checks all three package versions, internal dependency
requirements and the citation version against the version tag. After committing
the version change, build the workspace:

```sh
cargo check --workspace --locked
```

Promotion requires registry availability and a successful workspace build and package rehearsal.
There is currently no local Nickel patch or corresponding crates.io
publication block. Before publishing crates, review the acknowledged
upstream advisories described in [crates.io publication](#cratesio-publication)
and run `python3 tools/check-release.py --dry-run`.

Regenerate and commit notices after changing dependencies, license
configuration, the notice template or generator. Review supplemental upstream
notices when updating crates whose published packages omit their licenses.
CI checks their package inventory, input hashes and generated-file integrity.
This catches stale or accidentally edited output; it does not independently
verify every license clause or certify legal compliance. Review generated
notices and supplemental attribution when changing dependencies.
To rehearse the complete source delivery from a clean committed checkout:

```sh
python3 tools/distribution.py source
```

The command rejects source changes and untracked files, except the dist
workflow's generated JSON manifests. It verifies offline Cargo resolution from
the archive staging tree. Before a release, also extract the source artifact
and run the reconstruction command documented in [licensing](licensing.md).

Review the dist release plan and regenerate the workflow after changing the
dist configuration or updating dist. The `allow-dirty = ["ci"]` setting means
the generator does not check whether the checked-in release workflow matches
its current template. Preserve the exact upload-artifact pin if you regenerate
the workflow:

```sh
dist plan
dist generate --mode ci
dist generate --mode ci --check
```

The Rust development shell includes the Nixpkgs `cargo-dist` package. The
generated workflow installs the exact dist version recorded in
`dist-workspace.toml`. Before regenerating locally, install that same version
if the Nixpkgs package differs:

```sh
cargo install cargo-dist --version 0.34.0 --locked
```

Development takes place on the `develop` branch. Use a version ending
in `.dev`, keeping all crate versions and internal dependencies synchronized.
Prepare a release on a dedicated branch from `develop`: remove the development
identifier, finalize the dated changelog, and update `Cargo.lock`. Integrate the
latest approved `develop` changes before final qualification.

Push the task branch and open a pull request targeting `main`:

```sh
git push -u origin chore/prepare-version
gh pr create --base main --head chore/prepare-version
```

The required Release eligibility check
rejects development versions, mismatched package versions, and versions already
present as a tag, GitHub Release, crates.io package, or published manual. Lookup
failures block release eligibility. The check also runs:

```sh
python3 tools/check-release.py --dry-run
```

Cargo packages and compiles all four crates, including the unpublished core dependency.
Keep package verification enabled. A failure blocks the merge. Update the branch
with `main` before merging so checks apply to the prospective merged result.
Every merge into `main`, including documentation changes, requires a fresh version.
Alpha and beta versions are allowed; a complete `dev` prerelease identifier is not.

After merging, Promote release repeats validation and the package rehearsal,
creates `vVERSION` at the merged commit, and explicitly dispatches the binary,
crates.io, and documentation workflows at that tag. Do not create or push tags
manually. Tag creation with the Actions token does not itself start push workflows.
The three publications run independently; inspect each workflow for completion.

Resume development with the next intended version ending in `.dev` on `develop`.
Check the matching `/RustiQ/vVERSION/` manual
and `versions.json` after publication. Versioned manuals remain immutable.
The documentation homepage opens the latest stable version, otherwise the latest
prerelease, otherwise `/dev/`. Pushes to `develop` update only `/dev/`.

## crates.io publication

Nickel 0.19's published dependency graph currently includes
`imbl-sized-chunks` 0.1.3, affected by the **unfixed security advisory**
RUSTSEC-2026-0292, and the unmaintained `bitmaps` 3.2.1
(RUSTSEC-2026-0247). RustiQ intentionally uses Nickel's published releases:
it does **not** fork Nickel or backport its transitive dependencies.
`deny.toml` records explicit exceptions for these advisories. Passing
`cargo deny check` does not indicate that the vulnerability is fixed.
Review these exceptions and upstream fixes before each release; see
[dependency review](licensing.md#dependency-review).

The crates.io workflow is **not blocked** by these exceptions. A merge into `main`
can trigger publication of all four crates while the upstream vulnerability remains
present. Decide whether to publish that version with the documented risk or
hold the release pull request until Nickel publishes a compatible fix.

`.github/workflows/publish-crates.yml` publishes all four workspace crates when a
release is promoted from `main`. Cargo publishes workspace members in dependency
order. The workflow publishes `rustiq-chem-types`, `rustiq-chem-input`,
`rustiq-chem-core`, then `rustiq-chem`. The registry copy of the internal types
crate lets Cargo resolve the dependencies of the published libraries. Before publishing, the
workflow uses the crates.io API to exclude package versions that already
exist. If a run publishes the core crate and then fails while publishing the
CLI, rerunning the same tag skips the existing core version and retries the
CLI. For a retry, open **Actions → Publish crates.io packages → Run
workflow**, enter the existing `v…` tag, and start the workflow.
This workflow remains separate from the dist binary release workflow and can
also be run manually for an existing tag.

The workflow uses [crates.io Trusted Publishing](https://crates.io/docs/trusted-publishing)
by default. GitHub Actions exchanges its identity for a short-lived publish
token. In the **Trusted Publishing** settings for each crate, add a GitHub
publisher with these values.

| Setting | Value |
| --- | --- |
| Repository owner | `mveril` |
| Repository name | `RustiQ` |
| Workflow filename | `publish-crates.yml` |
| Environment | Leave blank |

The release rehearsal builds the actual extracted crate archives with
`tools/verify-package-archives.py`. Cargo 1.99.1 can fail workspace package
verification with a missing checksum for the locally staged core package
when it verifies the CLI. The rehearsal builds the normalized manifests
from the archives and resolves their RustiQ dependencies against the other
extracted archives. The rehearsal also runs three independent Cargo
consumers against those archives: the frontend alone, core alone, and core
with its frontend re-export enabled. This checks packaged sources and assets without using
Cargo's temporary staging registry for the builds. Individual packages
are verified again by Cargo during ordered publication.

Before merging a release that introduces a crate name on crates.io, configure
its GitHub Actions bootstrap secret. Use `CRATES_IO_TYPES_BOOTSTRAP_TOKEN` for
`rustiq-chem-types` and `CRATES_IO_INPUT_BOOTSTRAP_TOKEN` for `rustiq-chem-input`.
Use a crates.io API token with `publish-new` permission. Promotion checks for
the corresponding secret before tagging the release when the crate name is
absent from the registry index. After its first release, configure Trusted
Publishing for that crate and remove its bootstrap secret.

Cargo may time out while waiting for a published version to appear in the
registry index even when the upload succeeded. Check the version on crates.io
before retrying; the workflow's existence check will skip a version already
published.

All package formats derive their online documentation channel from the Cargo
version. Build a tagged release with `nix build github:mveril/RustiQ/vX.Y.Z`;
no package selector or release flag is required.

If tag creation succeeds but a dispatch fails, run the missing publication workflow
manually at that existing tag. Do not rerun promotion to create the tag again.
Rerun failed publication jobs for the same tag; never move the tag. Cargo skips
already published crates, and the documentation publisher checks immutable content.
For binaries, inspect an existing GitHub Release and its assets before retrying.

Resume development through a task pull request to `develop`. Port any release-only
fixes or changelog changes, then synchronize all crate versions, the internal
dependencies, and `Cargo.lock` with the next version ending in `.dev`. Do not merge
release versions back without restoring the development suffix.

For an existing release tag, explicitly select that tag when retrying:

```sh
gh workflow run release.yml --ref vVERSION
gh workflow run docs-publish.yml --ref vVERSION
gh workflow run publish-crates.yml --ref vVERSION -f tag=vVERSION
```

Dispatch only the missing publication. A default-branch dispatch does not select
the release revision. Rerun failed jobs in the original binary workflow when
some assets already exist; do not create a competing GitHub Release. The host
job creates new releases as drafts, uploads each asset with up to three attempts,
and publishes only after every upload succeeds. Retrying the host job reuses the
existing release and replaces matching assets. Tag validation explicitly installs
Python 3.12 because the release checker requires `tomllib` (Python 3.11 or newer).
Preserve these steps when regenerating the workflow.
