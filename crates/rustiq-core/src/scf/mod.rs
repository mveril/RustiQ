//! Shared self-consistent-field infrastructure and method-specific models.
//!
//! The driver owns the iteration and convergence protocol; each method
//! implements its physical operator, density, energy, and residual.

pub(crate) mod driver;
pub(crate) mod hf;
pub(crate) mod iteration;
