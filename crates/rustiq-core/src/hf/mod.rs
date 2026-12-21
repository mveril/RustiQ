//! Hartree--Fock self-consistent-field implementation.
//!
//! The public scientific conventions are documented in [`crate::calculation`].

pub(crate) mod core;
mod damping;
#[cfg(feature = "density-fitting")]
pub(crate) mod density_fitting;
pub(crate) mod density_guess;
pub(crate) mod diis;
#[cfg(feature = "direct-scf")]
mod direct;
pub(crate) mod fock;
pub(crate) mod integrals;
pub(crate) mod numerical_error;
pub(crate) mod orthogonalization;
pub(crate) mod reference;
pub(crate) mod scf;
pub(crate) mod scf_driver;
pub(crate) mod scf_energy_details;
pub(crate) mod scf_iteration;
pub(crate) mod scf_result;
pub(crate) mod scf_setup;
pub(crate) mod spin;
pub(crate) mod uhf;
