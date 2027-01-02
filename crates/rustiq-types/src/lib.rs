//! Shared configuration values re-exported by RustiQ's input and core APIs.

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

/// Compatibility bridge for the former core-owned HF resolution method.
///
/// The scientific core implements this trait for its molecular type. It is
/// hidden because applications should use the core resolver directly.
#[doc(hidden)]
pub trait HfMethodResolver {
    type Resolved;
    type Error;

    /// Forward the requested method to the owning scientific resolver.
    ///
    /// # Errors
    ///
    /// Returns any error from that resolver.
    fn resolve_hf_method(&self, method: HfMethod) -> Result<Self::Resolved, Self::Error>;
}

impl HfMethod {
    /// Resolve this method using the scientific core's molecular resolver.
    ///
    /// # Errors
    ///
    /// Returns the resolver's errors unchanged.
    #[deprecated(
        since = "0.1.0-beta.4",
        note = "use rustiq_core::config::resolve_hf_method(method, molecule) instead"
    )]
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "Retain the original HfMethod::resolve receiver for existing callers"
    )]
    pub fn resolve<R: HfMethodResolver + ?Sized>(
        &self,
        molecule: &R,
    ) -> Result<R::Resolved, R::Error> {
        molecule.resolve_hf_method(*self)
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
    Bohr,
    Angstrom,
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
