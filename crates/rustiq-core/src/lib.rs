#![cfg_attr(docsrs, feature(doc_cfg))]
// Numerical accuracy and terminal output isolation are library-specific requirements.
#![deny(
    clippy::host_endian_bytes,
    clippy::imprecise_flops,
    clippy::redundant_clone,
    clippy::print_stdout,
    clippy::print_stderr
)]
#![allow(
    dead_code,
    non_snake_case,
    reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use; Symbols follow established matrix and Gaussian integral notation"
)]
#![allow(
    clippy::doc_markdown,
    reason = "The crate introduction uses MathJax equations; child modules re-enable Markdown linting"
)]

//! Reusable domain and scientific implementation used by the CLI and benchmarks.
//!
//! Start with [`prelude`] for direct Rust calculations. Explicit imports use
//! [`molecules`] for molecular inputs, [`basis`] for basis data, [`config`] for
//! scientific options, and [`calculation`] for execution and results. Storage
//! and raw-integral workflows use [`persistence`]. Runfile parsing,
//! user environment and filesystem policy belong to the application, as do source
//! text for scientific diagnostics and terminal presentation. Machine-resource
//! discovery used by scientific execution is isolated from scientific configuration.
//!
//! # Optional runfile integration
//!
//! Enable the `input` Cargo feature to parse, edit, validate and serialize TOML
//! or Nickel runfiles. The `rustiq_core::input` namespace is a direct re-export
//! of the `rustiq_input` crate (Cargo package `rustiq-chem-input`). Both paths
//! expose the same types and functions. Without this feature, the core does
//! not depend on the input crate or its Nickel evaluator.
//!
//! The molecular model and shared configuration types are defined in
//! `rustiq-chem-types` and re-exported through this crate and the input crate.
//! They have the same type identity, so geometry and configuration values
//! can be passed directly between the APIs. The core enables the common
//! crate's `rayon` feature to preserve parallel iteration over owned
//! `Geometry` values.
//!
//! Parsing produces validated records describing one or more calculations.
//! Use `into_editable()` to modify a record or batch and `validate()` to
//! obtain a new validated snapshot. Only validated records can configure
//! a calculation builder or be exported through checked runfile serializers.
//! Nickel evaluation is intended for trusted sources because imports can
//! access the filesystem with the process's permissions.
//!
//! The application supplies geometry and basis data, resolves resource paths,
//! selects a cache policy and decides which calculations to execute. The
//! builder's preparation step checks scientific compatibility with the
//! loaded resources separately from runfile validation.
//!
//! ```
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # #[cfg(feature = "input")]
//! # {
//! use rustiq_core::input::Input;
//!
//! let input: Input = "[basis]\nname = 'sto-3g'\n".parse()?;
//! let mut draft = input.into_editable();
//! draft[0].molecule.charge = 1;
//! let validated = draft.validate()?;
//! assert_eq!(validated.single_calculation()?.molecule.charge, 1);
//! # }
//! # Ok(())
//! # }
//! ```
//!
//! With the feature enabled, see `CalculationBuilder::with_input` for
//! applying a validated record and `MoleculeConfig::to_input` for exporting
//! molecular settings back to a runfile record.
//!
//! # Scientific conventions
//!
//! RustiQ uses atomic units throughout the electronic-structure calculation:
//! $\hbar = m_e = e = 4\pi\varepsilon_0 = 1$. Input coordinates are converted
//! to Bohr before basis construction. AO indices are written as
//! $\mu, \nu, \lambda, \sigma$, occupied spatial-orbital indices as $i, j$,
//! and virtual-orbital indices as $a, b$.
//!
//! The one-electron core Hamiltonian and AO overlap matrix are
//!
//! $$
//! H_{\mu\nu}^{\mathrm{core}} = T_{\mu\nu} + V_{\mu\nu},
//! \qquad S_{\mu\nu} = \braket{\chi_\mu | \chi_\nu}.
//! $$
//!
//! Electron-repulsion integrals use chemists' notation,
//!
//! $$
//! (\mu\nu\mid\lambda\sigma) =
//! \iint \chi_\mu(\mathbf r_1)\chi_\nu(\mathbf r_1)
//! \frac{1}{r_{12}}
//! \chi_\lambda(\mathbf r_2)\chi_\sigma(\mathbf r_2)
//! \\, d\mathbf r_1\\, d\mathbf r_2.
//! $$
//!
//! Restricted and unrestricted Hartree--Fock use an SCF procedure with overlap
//! orthogonalization; near-linear dependencies may be discarded. See
//! [`calculation`] for the RHF/UHF equations, orthogonalization convention, and
//! MP2 correction. MP2 is available only from converged, canonical HF orbitals.

/// Periodic-table element identifier used by atoms in the core API.
///
/// This is the same type as `mendeleev::Element`; callers do not need a direct
/// dependency on `mendeleev` to construct atoms.
pub use mendeleev::Element;

#[deny(clippy::doc_markdown)]
pub mod basis;
#[deny(clippy::doc_markdown)]
#[cfg(feature = "bench")]
mod bench_stage;
#[deny(clippy::doc_markdown)]
pub mod calculation;
#[deny(clippy::doc_markdown)]
pub mod cancellation;
#[deny(clippy::doc_markdown)]
pub mod config;
#[deny(clippy::doc_markdown)]
pub(crate) mod eri;
#[cfg(any(
    feature = "direct-scf",
    feature = "density-fitting",
    feature = "experimental-stored-integral"
))]
mod integral_adapter;
#[deny(clippy::doc_markdown)]
pub(crate) mod math_utils;
#[deny(clippy::doc_markdown)]
pub mod molecules;
#[deny(clippy::doc_markdown)]
pub(crate) mod mp2;
#[deny(clippy::doc_markdown)]
pub mod persistence;
#[deny(clippy::doc_markdown)]
pub mod prelude;
#[deny(clippy::doc_markdown)]
pub(crate) mod resources;
#[deny(clippy::doc_markdown)]
pub(crate) mod scf;

#[cfg(test)]
#[deny(clippy::doc_markdown)]
pub(crate) mod test_utils;

#[cfg(feature = "bench")]
#[deny(clippy::doc_markdown)]
pub mod bench_support {
    pub use crate::basis::BasisStore;
    #[cfg(not(feature = "experimental-stored-integral"))]
    pub use crate::eri::CacheSizeStats;
    pub use crate::eri::CompactEri;
    pub use crate::eri::EriError;
    pub use crate::mp2::{benchmark_mp2, Mp2BenchInput, Mp2BenchResult};
    use std::path::Path;
    #[cfg(not(feature = "experimental-stored-integral"))]
    use std::time::Duration;

    use crate::basis::{Basis, BasisFile};
    #[cfg(not(feature = "experimental-stored-integral"))]
    use crate::eri::electron_repulsion_ints_timed_with_observer;
    use crate::molecules::Geometry;

    /// Prepared shells for timing basis construction without parsing or I/O.
    #[derive(Clone)]
    pub struct BasisBenchInput {
        shells: Vec<crate::basis::gaussian::shell::Shell>,
    }

    impl BasisBenchInput {
        /// Creates one spherical shell for each specified angular momentum.
        #[must_use]
        pub fn spherical(angular_momenta: &[u8]) -> Self {
            use crate::basis::gaussian::{contraction::Contraction, shell::Shell};
            Self {
                shells: angular_momenta
                    .iter()
                    .map(|&l| {
                        Shell::new(
                            vec![0.4, 1.1],
                            vec![Contraction::new(l, true, vec![0.7, 0.3])],
                            nalgebra::Point3::origin(),
                        )
                    })
                    .collect(),
            }
        }

        /// Extracts prepared shells from a validated molecular basis.
        ///
        /// # Errors
        /// Returns an error if the geometry or basis cannot be loaded.
        pub fn load(
            geometry_path: impl AsRef<Path>,
            basis: &BasisFile,
        ) -> Result<Self, EriBenchInputError> {
            let geometry = Geometry::from_path(geometry_path.as_ref())?;
            Ok(Self {
                shells: Basis::try_load(basis, &geometry)?.shells,
            })
        }

        /// Builds and consumes a basis from the prepared shells.
        pub fn build(self) {
            std::hint::black_box(Basis::new(self.shells));
        }
    }

    /// Builds a compact ERI buffer using the former Vec-then-Arc allocation path.
    ///
    /// # Panics
    ///
    /// Panics if the generated buffer length disagrees with the compact ERI size.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        reason = "Benchmark dimensions are small enough for exact f64 integer representation"
    )]
    pub fn build_eri_storage_vec_then_arc(size: usize) -> CompactEri {
        let len = CompactEri::storage_len(size);
        let values = (0..len).map(|index| index as f64).collect();
        CompactEri::from_ordered_values(size, values)
            .expect("generated values must match compact ERI storage length")
    }

    /// Builds a compact ERI buffer using the current in-place Arc initialization path.
    ///
    /// # Panics
    ///
    /// Panics if the generated buffer length disagrees with the compact ERI size.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        reason = "Benchmark dimensions are small enough for exact f64 integer representation"
    )]
    pub fn build_eri_storage_in_place(size: usize) -> CompactEri {
        let len = CompactEri::storage_len(size);
        CompactEri::from_ordered_values_iter(size, (0..len).map(|index| index as f64))
            .expect("generated values must match compact ERI storage length")
    }

    #[derive(Debug, thiserror::Error)]
    pub enum EriBenchInputError {
        #[error(transparent)]
        Geometry(#[from] crate::molecules::GeometryParseError),
        #[error(transparent)]
        Basis(#[from] crate::basis::BasisError),
    }

    pub struct EriBenchInput {
        name: String,
        basis: Basis,
    }

    #[cfg(not(feature = "experimental-stored-integral"))]
    pub struct EriBenchResult {
        pub name: String,
        pub basis_functions: usize,
        pub pair_count: usize,
        pub compact_integrals: usize,
        pub pair_expansions: Duration,
        pub schwarz_bounds: Duration,
        pub compact_fill: Duration,
        pub elapsed: Duration,
        pub coulomb_cache_sizes: CacheSizeStats,
    }

    impl EriBenchInput {
        /// Counts screened ERIs without allocating an ERI tensor.
        ///
        /// Returns the number of AO pairs, logical quartets and retained quartets
        /// using the default screening threshold.
        ///
        /// # Errors
        /// Returns an error if dimensions overflow or a self-integral is invalid.
        #[cfg(not(feature = "experimental-stored-integral"))]
        pub fn estimate_screened_eri(&self) -> Result<(usize, usize, usize), EriError> {
            crate::eri::estimate_screened_eri(
                &self.basis,
                crate::config::DEFAULT_ERI_SCHWARZ_THRESHOLD,
            )
        }

        /// Loads a geometry and basis for repeated ERI benchmarks.
        ///
        /// # Errors
        ///
        /// Returns an error if the geometry cannot be read or parsed, or the basis is invalid or unsupported.
        #[allow(
            clippy::needless_pass_by_value,
            reason = "Preserve the public benchmark loader ownership contract"
        )]
        pub fn load(
            name: impl Into<String>,
            geometry_path: impl AsRef<Path>,
            basis: BasisFile,
        ) -> Result<Self, EriBenchInputError> {
            let geometry = Geometry::from_path(geometry_path.as_ref())?;
            let basis = Basis::try_load(&basis, &geometry)?;

            Ok(Self {
                name: name.into(),
                basis,
            })
        }

        /// Runs the production ERI path with an optional progress observer.
        ///
        /// # Errors
        /// Returns an error if ERI construction fails.
        pub fn run_for_progress_benchmark(
            &self,
            observer: Option<&mut dyn FnMut(crate::calculation::EriProgress)>,
        ) -> Result<usize, EriError> {
            let eri = crate::eri::electron_repulsion_ints_cancellable(
                &self.basis,
                crate::config::IntegralConfig::default()
                    .schwarz_threshold
                    .value,
                crate::resources::automatic_memory_limit(),
                crate::cancellation::CancellationToken::never(),
                observer,
            )?;
            Ok(std::hint::black_box(eri).len())
        }

        /// Computes ERIs once and returns the timing breakdown.
        ///
        /// # Errors
        ///
        /// Returns an error if ERI allocation, size calculations, or numerical evaluation fails.
        #[cfg(not(feature = "experimental-stored-integral"))]
        pub fn run_once(&self) -> Result<EriBenchResult, EriError> {
            self.run_once_with_observer(|_, _| {})
        }

        /// Computes ERIs once while reporting timings for each stage.
        ///
        /// # Errors
        ///
        /// Returns an error if ERI allocation, size calculations, or numerical evaluation fails.
        #[cfg(not(feature = "experimental-stored-integral"))]
        pub fn run_once_with_observer(
            &self,
            observer: impl FnMut(&'static str, Duration),
        ) -> Result<EriBenchResult, EriError> {
            let (integrals, breakdown) =
                electron_repulsion_ints_timed_with_observer(&self.basis, observer)?;
            let compact_integrals = integrals.len();
            // Keep the computed tensor observable before its storage is dropped.
            std::hint::black_box(integrals);

            Ok(EriBenchResult {
                name: self.name.clone(),
                basis_functions: breakdown.basis_functions,
                pair_count: breakdown.pair_count,
                compact_integrals,
                pair_expansions: breakdown.pair_expansions,
                schwarz_bounds: breakdown.schwarz_bounds,
                compact_fill: breakdown.compact_fill,
                elapsed: breakdown.total,
                coulomb_cache_sizes: breakdown.coulomb_cache_sizes,
            })
        }
    }
}

#[cfg(test)]
mod integral_reference_tests;

/// Runfile parsing, editable records, validation, and checked serialization.
///
/// Available with the `input` feature. This is the complete public API of
/// `rustiq_input`, not a separate set of input types. Resource loading and
/// execution remain the responsibility of the calling application.
#[cfg(feature = "input")]
pub use rustiq_input as input;

#[cfg(feature = "input")]
mod input_conversions;

mod diis;
