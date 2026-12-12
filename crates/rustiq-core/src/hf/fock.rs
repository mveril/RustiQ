//! Stored AO integral contractions used by the SCF implementations.

use nalgebra::DMatrix;
use rayon::prelude::*;

use super::uhf::SpinMatrices;
use crate::eri::{index::PairIndex, CompactEri};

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
