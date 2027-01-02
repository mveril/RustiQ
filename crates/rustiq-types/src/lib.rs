//! Shared configuration values re-exported by RustiQ's input and core APIs.

use serde::{Deserialize, Serialize};

/// Requested Hartree–Fock method.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
pub enum HfMethod {
    /// Select a method from the molecular electronic state.
    #[default]
    Auto,
    /// Restricted Hartree–Fock.
    Rhf,
    /// Unrestricted Hartree–Fock.
    Uhf,
}

/// Unit of molecular coordinates.
#[derive(Debug, Hash, PartialEq, Eq, Clone, Copy, Deserialize, Serialize)]
pub enum Units {
    Bohr,
    Angstrom,
}

/// Requested strategy for evaluating electron-repulsion integrals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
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
