use nalgebra::DMatrix;
use rayon::prelude::*;
use std::f64::consts::PI;

use crate::{
    basis::gaussian::basis::{
        coulomb_auxiliary, gaussian_product_center, hermite_coeff, hermite_terms, Basis,
    },
    molecules::Geometry,
};

pub fn nucl_attraction_ints(mol: &Geometry, basis: &Basis) -> DMatrix<f64> {
    match nucl_attraction_ints_checked(mol, basis, &crate::cancellation::NeverCancellationToken) {
        Ok(value) => value,
        Err(never) => match never {},
    }
}

pub(crate) fn nucl_attraction_ints_cancellable(
    mol: &Geometry,
    basis: &Basis,
    token: crate::cancellation::CancellationToken<'_>,
) -> Result<DMatrix<f64>, crate::cancellation::Cancelled> {
    match token.kind() {
        crate::cancellation::CancellationKind::Never(never) => {
            nucl_attraction_ints_checked(mol, basis, &never).map_err(Into::into)
        }
        crate::cancellation::CancellationKind::Cancellable(token) => {
            nucl_attraction_ints_checked(mol, basis, token)
        }
    }
}

pub(crate) fn nucl_attraction_ints_checked<T: crate::cancellation::CancellationCheck>(
    mol: &Geometry,
    basis: &Basis,
    token: &T,
) -> Result<DMatrix<f64>, T::Error> {
    token.check()?;
    let n = basis.nbasis();
    let mut result = DMatrix::<f64>::zeros(n, n);

    let values = (0..n * n)
        .into_par_iter()
        .filter_map(|index| {
            let i = index / n;
            let j = index % n;
            (j <= i).then_some((i, j))
        })
        .map(|(i, j)| {
            token.check()?;
            let shell_i = &basis.shells[basis.shell_ids[i]];
            let shell_j = &basis.shells[basis.shell_ids[j]];
            let mut integral = 0.0;

            for component_i in &basis.normalized_components[i] {
                let l_i = &component_i.angular_momentum;
                for component_j in &basis.normalized_components[j] {
                    let l_j = &component_j.angular_momentum;
                    for primitive_i in &component_i.primitives {
                        let exp_i = primitive_i.exponent;
                        for primitive_j in &component_j.primitives {
                            let exp_j = primitive_j.exponent;
                            let alpha = exp_i + exp_j;
                            let p_center = gaussian_product_center(
                                exp_i,
                                &shell_i.origin,
                                exp_j,
                                &shell_j.origin,
                            );
                            let prefactor = primitive_i.coefficient * primitive_j.coefficient;

                            let e_x = (0..=l_i.x + l_j.x)
                                .map(|t| {
                                    hermite_coeff(
                                        l_i.x,
                                        l_j.x,
                                        t,
                                        shell_i.origin.x - shell_j.origin.x,
                                        exp_i,
                                        exp_j,
                                    )
                                })
                                .collect::<Vec<_>>();
                            let e_y = (0..=l_i.y + l_j.y)
                                .map(|u| {
                                    hermite_coeff(
                                        l_i.y,
                                        l_j.y,
                                        u,
                                        shell_i.origin.y - shell_j.origin.y,
                                        exp_i,
                                        exp_j,
                                    )
                                })
                                .collect::<Vec<_>>();
                            let e_z = (0..=l_i.z + l_j.z)
                                .map(|v| {
                                    hermite_coeff(
                                        l_i.z,
                                        l_j.z,
                                        v,
                                        shell_i.origin.z - shell_j.origin.z,
                                        exp_i,
                                        exp_j,
                                    )
                                })
                                .collect::<Vec<_>>();
                            let e = [e_x, e_y, e_z];
                            let hermite_terms = hermite_terms(&e);

                            for atom in &mol.atoms {
                                let z = f64::from(atom.element.atomic_number());
                                let pc = p_center - atom.position;
                                let primitive = hermite_terms
                                    .iter()
                                    .map(|term| {
                                        term.coefficient
                                            * coulomb_auxiliary(term.orders, 0, alpha, &pc)
                                    })
                                    .sum::<f64>();
                                integral -= z * prefactor * (2.0 * PI / alpha) * primitive;
                            }
                        }
                    }
                }
            }
            Ok((i, j, integral))
        })
        .collect::<Result<Vec<_>, T::Error>>()?;

    for (i, j, integral) in values {
        result[(i, j)] = integral;
        result[(j, i)] = integral; // Symmetry
    }

    Ok(result)
}

pub fn kinetic_ints(_mol: &Geometry, basis: &Basis) -> DMatrix<f64> {
    basis.kinetic_ints()
}

pub fn core_hamiltonian_ints(mol: &Geometry, basis: &Basis) -> (DMatrix<f64>, DMatrix<f64>) {
    (kinetic_ints(mol, basis), nucl_attraction_ints(mol, basis))
}
