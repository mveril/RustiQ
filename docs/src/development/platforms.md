# Known supported platforms

RustiQ is written almost entirely in Rust, which makes it portable across a
wide range of operating systems and processor architectures. The CLI and the
`rustiq-chem-core` library are known to work on the platforms below. Automated build
and test checks help maintain that compatibility as the project evolves.

| Operating system | Processor architecture | Available setup |
| --- | --- | --- |
| Linux | x86_64 | Cargo, Nix, or the Dev Container |
| Linux | AArch64 (ARM64) | Cargo, Nix, or the Dev Container |
| Windows | x86_64 | Native Cargo, or a Linux environment through WSL2 or the Dev Container |
| Windows | AArch64 (ARM64) | Native Cargo, or a Linux environment through WSL2 or the Dev Container |
| macOS | Apple Silicon (AArch64) | Cargo, Nix, or the Dev Container |
| macOS | Intel (x86_64) | Cargo or the Dev Container |

Other Rust targets may also work. This table describes known compatibility;
it is not an exhaustive list of every platform on which RustiQ could run.
Native dependencies and optional tools can impose additional requirements.

## Choosing an environment

The Cargo workflow builds RustiQ directly on your operating system. It is
available on all the platforms listed above. The Nix flake provides a prepared
Rust and scientific Python environment for these systems:

- `x86_64-linux`;
- `aarch64-linux`;
- `aarch64-darwin` (Apple Silicon).

The pinned nixpkgs revision no longer supports Intel macOS, so use native
Cargo or the Linux Dev Container on that platform. Native Windows users can also use Cargo; Nix requires a Linux
environment such as WSL2.

The optional VS Code Dev Container provides a Linux environment through
Docker. It is an option on all the host platforms in the table, including
Linux and Windows ARM64, provided Docker can run Linux containers on the host.
Inside the container, Nix uses `x86_64-linux` or `aarch64-linux` according to
the container architecture, even when the host runs Windows or macOS. See
[Development environments](environments.md) for installation instructions,
Windows troubleshooting, and the configured VS Code extensions.

The optional scientific Python tools have their own platform requirements.
The project configures `uv` for Linux, macOS, and native Windows. The locked
PySCF 2.15.0 release includes native Windows x86-64 wheels; Windows ARM64
remains excluded. The Nix environment provides PySCF on every declared Nix
system. For PySCF comparisons on Windows ARM64, use WSL2 or the Linux Dev Container.

## How compatibility is checked

The [regular CI workflow](https://github.com/mveril/RustiQ/actions/workflows/ci.yml)
provides ongoing evidence for this support:

- Native Cargo checks cover Linux x86_64, Windows x86_64 and ARM64, and macOS
  Apple Silicon and Intel. They run Clippy, workspace tests with and without
  the online feature, and standalone core checks. Formatting runs once on
  Linux x86_64.
- Nix is a distinct supported environment on Linux x86_64, Linux AArch64
  and macOS Apple Silicon. Every regular CI run evaluates the flake and runs
  all-feature workspace tests on each of the three systems, builds the
  installable RustiQ package, exercises the development shells, and runs an
  offline H₂ RHF-MP2 smoke test against the packaged executable.
- The Dev Container is built and tested on Linux x86_64. It checks the
  development tools and Python imports, compiles the release CLI once, and runs
  the same offline smoke test against that binary.
  Separate Windows and macOS host integrations are not exercised by these
  checks. The complete native Cargo and scientific suites are not repeated
  in the container.
- The standalone `uv` environment is checked on Linux and Windows x86_64 with
  Python 3.12 and 3.14. A native PySCF job runs the reference suite on Linux
  x86-64 and ARM64, macOS Intel and Apple Silicon, and Windows x86-64.
  Windows also checks
  Rust/NumPy persistence interoperability with Python 3.12.

The [full Nix workflow](https://github.com/mveril/RustiQ/actions/workflows/nix-full.yml)
runs all native flake checks on the three declared Nix systems and retains
the extended PySCF comparisons (complete on Linux, representative on macOS)
and the PySCF application integration check. Changes to packaging or
toolchain inputs trigger it on `develop` after merging. Its weekly schedule
checks out `develop` explicitly when that workflow definition is deployed
on the default branch; it can also be dispatched manually on `develop`.
Regular CI runs live scientific comparisons only in the dedicated native
PySCF jobs.
The dedicated documentation workflow validates the manual, Rust snippets
and local rendering. These checks validate known configurations; they do not
limit the possible platforms for the Rust application.

## WebAssembly tests

The core does not discover host or cgroup memory on WebAssembly, including
WASI. An automatic memory budget uses the 512 MiB fallback, a fixed budget
works without discovery, and an explicit percentage reports a memory discovery
error. These budgets do not reserve or guarantee available browser memory.

CI builds the core, input and shared types test suites for `wasm32-unknown-unknown` once with
all features except `online` and `bench`. The build job collects Cargo's
test executables and the checksum-verified, pinned wasm-bindgen runner in a
single artifact. The test profile retains debug assertions and overflow checks
but omits debug information to keep the shared artifact small. Independent
Node.js and headless Chrome jobs then execute the
identical registered unit and integration tests using `wasm-bindgen-test`;
they fail if the compilation job fails. Tests that cannot run on WebAssembly remain registered
and are explicitly ignored with a reason; the runner reports them alongside
the executed tests. No separate native test inventory is required.

Use the same test attribute for both native and WebAssembly builds:

```rust,ignore
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn portable_test() {
    assert_eq!(2 + 2, 4);
}
```

Keep tests enabled by default. When platform behavior is unavailable or a
workflow has not yet been qualified, document the reason with a conditional
ignore before the test attribute:

```rust,ignore
#[cfg_attr(target_family = "wasm", ignore = "Requires native filesystem")]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn native_filesystem_test() {
    // Native filesystem assertions.
}
```

For parameterized tests, apply the test attribute to the generated cases via
`rstest` or `proptest`. Remove the conditional ignore when the corresponding
functionality works on WebAssembly. Feature-gated tests only appear when their
features are enabled; doctests are outside the WebAssembly runner.

Run the same check from the repository root with Node.js 20 or newer on
`PATH`:

```sh
rustup target add wasm32-unknown-unknown
cargo install --locked --version 0.2.130 wasm-bindgen-cli
cargo test --locked -p rustiq-chem-core -p rustiq-chem-input -p rustiq-chem-types --no-default-features --features density-fitting,direct-scf,experimental-stored-integral,input --target wasm32-unknown-unknown
```

Scientific elapsed-time measurements use `web_time::Instant` only on
`wasm32-unknown-unknown`; native targets and WASI keep `std::time::Instant`.
The public timing fields remain standard Rust durations. In-memory scientific
tests can exercise preparation and SCF without native file access. Browser
filesystem access, host memory reporting and native thread pools remain
separate portability concerns.

Cargo uses `wasm-bindgen-test-runner` for this target. The runner's
`wasm-bindgen` version must match the one in `Cargo.lock`.
The core tests explicitly request `getrandom`'s `wasm_js` backend as a
target-specific development dependency, following the [Rand platform
guidance](https://rust-random.github.io/book/crate-platforms.html).
