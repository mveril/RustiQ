# Summary

[Introduction](introduction.md)

# Getting started

- [Installation](getting-started/installation.md)
  - [Installing with Nix](getting-started/installation-nix.md)
- [Understanding the RustiQ workflow](getting-started/workflow.md)
- [First H₂ calculation](getting-started/first-calculation.md)
- [Interpreting output](getting-started/output.md)
- [Running your own molecule](getting-started/own-molecule.md)

# User guides

- [Examples](user-guide/examples.md)
  - [Water — run MP2 from saved RHF orbitals](user-guide/examples/water.md)
  - [Hydroxyl radical — inspect an unrestricted solution](user-guide/examples/hydroxyl-radical.md)
  - [Benzene — export molecular orbitals](user-guide/examples/benzene.md)

- [Calculation inputs and execution](user-guide/calculation-inputs.md)
- [Geometry files and transformations](user-guide/geometry.md)
- [Gaussian basis sets](user-guide/basis-sets.md)
- [TOML calculation configuration](user-guide/configuration.md)
- [Hartree–Fock calculations](user-guide/hartree-fock.md)
  - [Choosing an integral strategy for larger HF calculations](user-guide/large-molecule-hf.md)
- [MP2 calculations](user-guide/mp2.md)
- [Nickel studies](user-guide/nickel-studies.md)
- [Error messages and exit codes](user-guide/diagnostic-codes.md)
- [JSON output](user-guide/json-output.md)
- [Portable calculation bundles](user-guide/portable-bundles.md)

- [Scientific scope and limitations](scientific-scope.md)
- [Glossary](glossary.md)

# Reference and development

- [Command-line reference](reference/cli.md)
- [Existing calculation workflows](reference/existing-workflows.md)
- [Authoritative references](reference/index.md)
- [Molecular and basis-set data sources](reference/data-sources.md)
- [Development environments](development/environments.md)
  - [Docker / Dev Container](development/docker-setup.md)
  - [Nix setup](development/nix-setup.md)
  - [Manual / Cargo setup](development/manual-setup.md)
- [Nix packages and shells](development/nix-packages.md)
- [Known supported platforms](development/platforms.md)
- [Releasing RustiQ](development/releasing.md)
- [Licenses and redistribution](development/licensing.md)
- [Embedding RustiQ in a Rust application](development/embedding.md)
- [Contributing and the Rust API](development/contributing.md)
  - [Implement an SCF method: high-spin ROHF](development/implement-scf-method.md)
    - [The shared SCF driver](development/scf-driver.md)
    - [DIIS acceleration in SCF](development/scf-diis.md)
  - [Implement a post-SCF method: MP2](development/implement-post-scf-method.md)
- [Documentation checks](development/documentation.md)
