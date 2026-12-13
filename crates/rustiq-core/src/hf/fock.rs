//! Stored AO integral contractions used by the SCF implementations.

use nalgebra::DMatrix;
use rayon::prelude::*;

use super::numerical_error::NumericalError;
use super::spin::SpinMatrices;
use crate::{
    cancellation::{CancellationKind, CancellationToken},
    eri::{index::PairIndex, CompactEri},
};

/// Owns the sole operator used by an SCF calculation.
pub(crate) enum FockBackend<'a> {
    Stored(CompactEri),
    Direct(Box<dyn DirectFock + 'a>),
}

impl FockBackend<'_> {
    pub(crate) fn stored_eri(&self) -> Option<&CompactEri> {
        match self {
            Self::Stored(eri) => Some(eri),
            Self::Direct(_) => None,
        }
    }

    pub(crate) fn into_stored_eri(self) -> Option<CompactEri> {
        match self {
            Self::Stored(eri) => Some(eri),
            Self::Direct(_) => None,
        }
    }

    pub(crate) fn restricted(
        &self,
        core: &DMatrix<f64>,
        density: &DMatrix<f64>,
        token: CancellationToken<'_>,
    ) -> Result<DMatrix<f64>, NumericalError> {
        match self {
            Self::Stored(eri) => match token.kind() {
                CancellationKind::Never(never) => {
                    restricted(core, eri, density, &never).map_err(|never| match never {})
                }
                CancellationKind::Cancellable(token) => {
                    restricted(core, eri, density, token).map_err(Into::into)
                }
            },
            Self::Direct(builder) => {
                token.check()?;
                builder.restricted(core, density, token)
            }
        }
    }

    pub(crate) fn unrestricted(
        &self,
        core: &DMatrix<f64>,
        density: &SpinMatrices,
        token: CancellationToken<'_>,
    ) -> Result<SpinMatrices, NumericalError> {
        match self {
            Self::Stored(eri) => match token.kind() {
                CancellationKind::Never(never) => {
                    unrestricted(core, eri, density, &never).map_err(|never| match never {})
                }
                CancellationKind::Cancellable(token) => {
                    unrestricted(core, eri, density, token).map_err(Into::into)
                }
            },
            Self::Direct(builder) => {
                token.check()?;
                builder.unrestricted(core, density, token)
            }
        }
    }
}

#[allow(
    clippy::manual_midpoint,
    reason = "Preserve the established floating-point evaluation order of the exchange contraction"
)]
pub(crate) fn restricted<T: crate::cancellation::CancellationCheck>(
    h_core: &DMatrix<f64>,
    eri: &CompactEri,
    density: &DMatrix<f64>,
    token: &T,
) -> Result<DMatrix<f64>, T::Error> {
    token.check()?;
    let nbasis = h_core.nrows();
    let n_pairs = nbasis * (nbasis + 1) / 2;
    let values = (0..n_pairs)
        .into_par_iter()
        .map(|index| {
            token.check()?;
            let (mu, nu) = PairIndex(index).indices();
            let mut g_term = 0.0;

            for lambda in 0..nbasis {
                for sigma in 0..=lambda {
                    let density_element = density[(lambda, sigma)];
                    let coulomb_term = eri[(mu, nu, lambda, sigma)];
                    let exchange_term = eri[(mu, sigma, lambda, nu)];

                    if lambda == sigma {
                        g_term += density_element * (coulomb_term - 0.5 * exchange_term);
                    } else {
                        let swapped_exchange_term = eri[(mu, lambda, sigma, nu)];
                        g_term += density_element
                            * (2.0 * coulomb_term - 0.5 * (exchange_term + swapped_exchange_term));
                    }
                }
            }

            Ok((mu, nu, h_core[(mu, nu)] + g_term))
        })
        .collect::<Result<Vec<_>, T::Error>>()?;

    let mut fock_matrix = DMatrix::zeros(nbasis, nbasis);
    for (mu, nu, value) in values {
        fock_matrix[(mu, nu)] = value;
        if mu != nu {
            fock_matrix[(nu, mu)] = value;
        }
    }
    Ok(fock_matrix)
}

pub(crate) fn unrestricted<T: crate::cancellation::CancellationCheck>(
    h_core: &DMatrix<f64>,
    eri: &CompactEri,
    density: &SpinMatrices,
    token: &T,
) -> Result<SpinMatrices, T::Error> {
    token.check()?;
    let total_density = &density.alpha + &density.beta;
    let nbasis = h_core.nrows();
    let n_pairs = nbasis * (nbasis + 1) / 2;
    let values = (0..n_pairs)
        .into_par_iter()
        .map(|index| {
            token.check()?;
            let (mu, nu) = PairIndex(index).indices();
            let mut alpha = 0.0;
            let mut beta = 0.0;

            for lambda in 0..nbasis {
                for sigma in 0..nbasis {
                    let coulomb = total_density[(lambda, sigma)] * eri[(mu, nu, lambda, sigma)];
                    let exchange = eri[(mu, sigma, lambda, nu)];
                    // Share integral loads and Coulomb work, retaining each spin's
                    // exchange density and the established accumulation order.
                    alpha += coulomb - density.alpha[(lambda, sigma)] * exchange;
                    beta += coulomb - density.beta[(lambda, sigma)] * exchange;
                }
            }

            Ok((mu, nu, h_core[(mu, nu)] + alpha, h_core[(mu, nu)] + beta))
        })
        .collect::<Result<Vec<_>, T::Error>>()?;

    let mut fock = SpinMatrices {
        alpha: DMatrix::zeros(nbasis, nbasis),
        beta: DMatrix::zeros(nbasis, nbasis),
    };
    for (mu, nu, alpha, beta) in values {
        fock.alpha[(mu, nu)] = alpha;
        fock.beta[(mu, nu)] = beta;
        if mu != nu {
            fock.alpha[(nu, mu)] = alpha;
            fock.beta[(nu, mu)] = beta;
        }
    }
    Ok(fock)
}

/// Iteration workspace for a Fock builder that does not retain AO integrals.
pub(crate) trait DirectFock: Send + Sync {
    fn restricted(
        &self,
        core: &DMatrix<f64>,
        density: &DMatrix<f64>,
        token: crate::cancellation::CancellationToken<'_>,
    ) -> Result<DMatrix<f64>, super::numerical_error::NumericalError>;
    fn unrestricted(
        &self,
        core: &DMatrix<f64>,
        density: &SpinMatrices,
        token: crate::cancellation::CancellationToken<'_>,
    ) -> Result<SpinMatrices, super::numerical_error::NumericalError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        cancellation::CancellationTokenSource,
        hf::{
            density_guess::core_hamiltonian::CoreHamiltonian, scf::ScfCalculation,
            scf_driver::ScfControls, scf_result::ScfOutcome, scf_setup::prepare_direct_scf_setup,
            uhf::UhfCalculation,
        },
        molecules::{Molecule, Units},
        test_utils,
    };

    // A one-electron Hamiltonian exercises the full iteration lifecycle
    // without allocating any two-electron integral storage.
    struct CoreOnly;

    impl DirectFock for CoreOnly {
        fn restricted(
            &self,
            core: &DMatrix<f64>,
            _: &DMatrix<f64>,
            token: CancellationToken<'_>,
        ) -> Result<DMatrix<f64>, NumericalError> {
            token.check()?;
            Ok(core.clone())
        }

        fn unrestricted(
            &self,
            core: &DMatrix<f64>,
            _: &SpinMatrices,
            token: CancellationToken<'_>,
        ) -> Result<SpinMatrices, NumericalError> {
            token.check()?;
            Ok(SpinMatrices::duplicate(core.clone()))
        }
    }

    #[test]
    fn both_references_converge_without_stored_integrals() {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let molecule =
            Molecule::try_new(geometry, Units::Bohr, 0, std::num::NonZeroU8::MIN).unwrap();
        let prepare =
            || prepare_direct_scf_setup(&molecule, &basis, 1, Box::new(CoreOnly)).unwrap();
        let controls = ScfControls {
            max_iterations: 30,
            convergence_threshold: 1e-8,
        };
        let mut rhf = ScfCalculation::new_with_prepared(
            controls,
            CoreHamiltonian::default(),
            prepare(),
            |_| {},
        )
        .unwrap();
        let mut uhf = UhfCalculation::new_with_prepared(
            controls,
            CoreHamiltonian::default(),
            prepare(),
            |_| {},
        )
        .unwrap();
        let cancelled = crate::cancellation::CancellationTokenSource::new();
        cancelled.cancel();
        assert!(matches!(
            rhf.run_with_iterations_cancellable(|_| {}, cancelled.token()),
            Err(NumericalError::Cancelled(_))
        ));
        assert!(matches!(
            uhf.run_with_iterations_cancellable(|_| {}, cancelled.token()),
            Err(NumericalError::Cancelled(_))
        ));
        assert!(matches!(rhf.run().unwrap(), ScfOutcome::Converged(_)));
        assert!(matches!(uhf.run().unwrap(), ScfOutcome::Converged(_)));
        assert!(rhf.ao_eri().is_none());
        assert!(uhf.ao_eri().is_none());
        assert!((rhf.energy - uhf.energy).abs() < 1e-12);
    }

    #[test]
    fn prepared_rank_is_checked_against_the_consuming_reference() {
        use crate::hf::{scf::ScfSetupError, scf_setup::prepare_scf_setup, uhf::UhfSetupError};

        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let molecule = Molecule::try_new(
            geometry,
            Units::Bohr,
            0,
            std::num::NonZeroU8::new(3).unwrap(),
        )
        .unwrap();
        // Keep only the largest overlap eigenvalue. The caller deliberately
        // requests too few occupied orbitals for the triplet reference.
        let prepared = prepare_scf_setup(&molecule, &basis, 1, 0.9, |_| {}).unwrap();
        let controls = ScfControls {
            max_iterations: 30,
            convergence_threshold: 1e-8,
        };
        let result = UhfCalculation::new_with_prepared(
            controls,
            CoreHamiltonian::default(),
            prepared,
            |_| {},
        );
        assert!(matches!(
            result,
            Err(UhfSetupError::Scf(ScfSetupError::Numerical(
                NumericalError::InsufficientOverlapRank {
                    effective_rank: 1,
                    occupied_orbitals: 2,
                }
            )))
        ));
    }

    struct FailOnSecond<'a> {
        calls: std::sync::atomic::AtomicUsize,
        cancellation: Option<&'a CancellationTokenSource>,
    }

    impl FailOnSecond<'_> {
        fn check(&self, token: CancellationToken<'_>) -> Result<(), NumericalError> {
            use std::sync::atomic::Ordering;
            token.check()?;
            if self.calls.fetch_add(1, Ordering::Relaxed) == 1 {
                if let Some(source) = self.cancellation {
                    source.cancel();
                    token.check()?;
                }
                return Err(NumericalError::NonFiniteScalar {
                    value: "test Fock failure",
                });
            }
            Ok(())
        }
    }

    impl DirectFock for FailOnSecond<'_> {
        fn restricted(
            &self,
            core: &DMatrix<f64>,
            _: &DMatrix<f64>,
            token: CancellationToken<'_>,
        ) -> Result<DMatrix<f64>, NumericalError> {
            self.check(token)?;
            Ok(core.clone())
        }

        fn unrestricted(
            &self,
            core: &DMatrix<f64>,
            _: &SpinMatrices,
            token: CancellationToken<'_>,
        ) -> Result<SpinMatrices, NumericalError> {
            self.check(token)?;
            Ok(SpinMatrices::duplicate(core.clone()))
        }
    }

    #[test]
    fn both_references_propagate_direct_fock_failures_during_iteration() {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let molecule =
            Molecule::try_new(geometry, Units::Bohr, 0, std::num::NonZeroU8::MIN).unwrap();
        let controls = ScfControls {
            max_iterations: 30,
            convergence_threshold: 1e-8,
        };
        for cancel in [false, true] {
            for unrestricted in [false, true] {
                let source = CancellationTokenSource::new();
                let backend = FailOnSecond {
                    calls: std::sync::atomic::AtomicUsize::new(0),
                    cancellation: cancel.then_some(&source),
                };
                let prepared =
                    prepare_direct_scf_setup(&molecule, &basis, 1, Box::new(backend)).unwrap();
                let error = if unrestricted {
                    let mut scf = UhfCalculation::new_with_prepared(
                        controls,
                        CoreHamiltonian::default(),
                        prepared,
                        |_| {},
                    )
                    .unwrap();
                    scf.run_with_iterations_cancellable(|_| {}, source.token())
                        .unwrap_err()
                } else {
                    let mut scf = ScfCalculation::new_with_prepared(
                        controls,
                        CoreHamiltonian::default(),
                        prepared,
                        |_| {},
                    )
                    .unwrap();
                    scf.run_with_iterations_cancellable(|_| {}, source.token())
                        .unwrap_err()
                };
                if cancel {
                    assert!(source.is_cancelled());
                    assert!(matches!(error, NumericalError::Cancelled(_)));
                } else {
                    assert!(matches!(
                        error,
                        NumericalError::NonFiniteScalar {
                            value: "test Fock failure"
                        }
                    ));
                }
            }
        }
    }
}
