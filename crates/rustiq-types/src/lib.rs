#![deny(
    clippy::host_endian_bytes,
    clippy::imprecise_flops,
    clippy::redundant_clone,
    clippy::print_stdout,
    clippy::print_stderr
)]

//! Shared molecular and configuration types re-exported by RustiQ's APIs.
//!
//! This crate owns the molecular model ([`molecules`]), XYZ parsing and
//! diagnostics, electronic-state validation, and common configuration values.
//! It is independent of Nickel and the electronic-structure engine.
//!
//! Applications normally use these types through `rustiq_core` or
//! `rustiq_input` rather than depending on this crate directly. The re-exports
//! refer to the same Rust types; they require no conversion.
//!
//! # Cargo features
//!
//! No features are enabled by default.
//!
//! - `rayon`: implements `rayon::iter::IntoParallelIterator` for owned
//!   `Geometry`, allowing its atoms to be consumed in parallel. The scientific
//!   core enables this feature; the input crate does not request it.
//!
//! XYZ parsing, electronic-state validation, coordinate transformations and
//! nuclear repulsion remain available without this feature.

pub mod molecules;

use serde::{Deserialize, Serialize};
use std::ops::{Div, Mul};

/// Requested Hartree–Fock method.
///
/// Downstream matches must remain open to future methods.
/// ```compile_fail
/// use rustiq_chem_types::HfMethod;
/// match HfMethod::Auto {
///     HfMethod::Auto | HfMethod::Rhf | HfMethod::Uhf => (),
/// }
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[non_exhaustive]
pub enum HfMethod {
    /// Select a method from the molecular electronic state.
    #[default]
    Auto,
    /// Restricted Hartree–Fock.
    Rhf,
    /// Unrestricted Hartree–Fock.
    Uhf,
}

/// Explicit Hartree–Fock method after resolving automatic selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ResolvedHfMethod {
    Rhf,
    Uhf,
}

impl From<ResolvedHfMethod> for HfMethod {
    fn from(method: ResolvedHfMethod) -> Self {
        match method {
            ResolvedHfMethod::Rhf => Self::Rhf,
            ResolvedHfMethod::Uhf => Self::Uhf,
        }
    }
}

impl std::fmt::Display for ResolvedHfMethod {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rhf => write!(f, "RHF"),
            Self::Uhf => write!(f, "UHF"),
        }
    }
}

/// A requested method is incompatible with the molecular electronic state.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum HfMethodResolutionError {
    #[error("RHF requires a closed-shell singlet: total electrons = {electrons}, multiplicity = {multiplicity}")]
    RhfRequiresClosedShellSinglet { electrons: usize, multiplicity: u8 },
    #[error("HF method {method:?} is unsupported by this version of RustiQ")]
    UnsupportedMethod { method: HfMethod },
}

impl HfMethod {
    /// Resolve an explicit or automatic HF method for the molecular electronic state.
    ///
    /// # Errors
    ///
    /// Returns an error if RHF is requested for a molecule that is not a closed-shell singlet.
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "Retain the public beta.3 resolution method receiver"
    )]
    pub fn resolve(
        &self,
        molecule: &molecules::Molecule,
    ) -> Result<ResolvedHfMethod, HfMethodResolutionError> {
        let closed_shell_singlet =
            molecule.multiplicity().get() == 1 && molecule.total_electrons().is_multiple_of(2);
        Ok(match self {
            Self::Rhf => {
                if !closed_shell_singlet {
                    return Err(HfMethodResolutionError::RhfRequiresClosedShellSinglet {
                        electrons: molecule.total_electrons(),
                        multiplicity: molecule.multiplicity().get(),
                    });
                }
                ResolvedHfMethod::Rhf
            }
            Self::Auto if closed_shell_singlet => ResolvedHfMethod::Rhf,
            Self::Uhf | Self::Auto => ResolvedHfMethod::Uhf,
        })
    }
}

/// Unit of molecular coordinates.
///
/// Downstream matches must remain open to future units.
/// ```compile_fail
/// use rustiq_chem_types::Units;
/// match Units::Bohr {
///     Units::Bohr | Units::Angstrom => (),
/// }
/// ```
#[derive(Debug, Hash, PartialEq, Eq, Clone, Copy, Deserialize, Serialize)]
#[non_exhaustive]
pub enum Units {
    // Serde uses declaration order for variant indices; preserve beta.3 input's
    // wire representation while retaining the core's Rust discriminants.
    Angstrom = 1,
    Bohr = 0,
}

/// CODATA revision used for RustiQ's Bohr-to-ångström conversion factor.
///
/// This does not imply that all of RustiQ's scientific data use this revision.
pub const BOHR_RADIUS_CODATA_REVISION: &str = "CODATA 2018";

/// NIST source for the Bohr radius used by RustiQ (page 1).
pub const BOHR_RADIUS_CODATA_URL: &str = "https://physics.nist.gov/cuu/pdf/all_2018.pdf";

// Keep the CODATA 2018 value and multiplication order to preserve existing conversions.
const BOHR_RADIUS_METRES: f64 = 5.291_772_109_03e-11;
const CONV_FACTOR: f64 = BOHR_RADIUS_METRES * 1e10;

/// Convert a length without changing the historical numerical convention.
#[must_use]
pub fn convert_length<T>(value: T, from_unit: Units, to_unit: Units) -> T
where
    T: Mul<f64, Output = T> + Div<f64, Output = T> + Copy,
{
    match (from_unit, to_unit) {
        (Units::Bohr, Units::Angstrom) => value * CONV_FACTOR,
        (Units::Angstrom, Units::Bohr) => value / CONV_FACTOR,
        (Units::Bohr, Units::Bohr) | (Units::Angstrom, Units::Angstrom) => value,
    }
}

/// Requested strategy for evaluating electron-repulsion integrals.
///
/// Downstream matches must remain open to future strategies.
/// ```compile_fail
/// use rustiq_chem_types::IntegralStrategy;
/// match IntegralStrategy::Auto {
///     IntegralStrategy::Auto | IntegralStrategy::Stored | IntegralStrategy::Direct => (),
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum IntegralStrategy {
    /// Prefer stored ERIs when the backend fits the budget, then try Direct HF
    /// if available.
    #[default]
    Auto,
    /// Materialize and reuse conventional AO integrals or density-fitting factors.
    Stored,
    /// Evaluate contractions directly without storing the AO ERI tensor.
    Direct,
}

/// An integer percentage of currently available memory, from 1 through 100.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryPercentage(u8);

impl MemoryPercentage {
    /// Constructs a percentage if it is in the supported range.
    #[must_use]
    pub const fn new(value: u8) -> Option<Self> {
        if value >= 1 && value <= 100 {
            Some(Self(value))
        } else {
            None
        }
    }

    /// Returns the integer percentage.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::Units;

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn units_preserve_beta3_serialization_and_core_discriminants() {
        // The beta.3 input enum declared Angstrom before Bohr. Bincode encodes
        // Serde's variant index as a little-endian u32.
        for (unit, bytes) in [(Units::Angstrom, [0, 0, 0, 0]), (Units::Bohr, [1, 0, 0, 0])] {
            assert_eq!(bincode::serialize(&unit).unwrap(), bytes);
            assert_eq!(bincode::deserialize::<Units>(&bytes).unwrap(), unit);
        }
        // The beta.3 core enum declared Bohr before Angstrom.
        assert_eq!(Units::Bohr as u8, 0);
        assert_eq!(Units::Angstrom as u8, 1);
    }
}
