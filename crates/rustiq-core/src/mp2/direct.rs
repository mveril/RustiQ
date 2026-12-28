use integral::math::{am::cart_index, norm::cart_norm};
use nalgebra::DMatrix;

use super::Mp2Error;
use crate::{
    basis::Basis,
    cancellation::{CancellationCheck, CancellationToken},
    integral_adapter::{adapt_basis, primitive_screening_error, Ao, IntegralAdapterError, MAX_L},
};

pub(crate) struct ShellIntegrals {
    basis: integral::Basis,
    shells: Vec<Vec<(usize, f64)>>,
    pub(super) workspace: u64,
}

impl ShellIntegrals {
    pub(crate) fn new(
        basis: &Basis,
        budget: u64,
        token: CancellationToken<'_>,
    ) -> Result<Self, Mp2Error> {
        token.check()?;
        // Estimate conversion and screening storage, plus an allowance for
        // upstream shell-quartet buffers and scratch allocations.
        let component_bytes = basis
            .normalized_components
            .iter()
            .flatten()
            .try_fold(0_u64, |bytes, component| {
                let primitives = u64::try_from(component.primitives.len()).ok()?;
                bytes.checked_add(primitives.checked_add(64)?.checked_mul(128)?)
            })
            .ok_or(Mp2Error::SizeOverflow)?;
        let ao_bytes = u64::try_from(basis.nbasis())
            .ok()
            .and_then(|count| count.checked_mul(64))
            .ok_or(Mp2Error::SizeOverflow)?;
        let workspace = (128_u64 << 20)
            .checked_add(ao_bytes)
            .and_then(|bytes| bytes.checked_add(component_bytes))
            .ok_or(Mp2Error::SizeOverflow)?;
        if workspace >= budget {
            return Err(Mp2Error::InsufficientMemory {
                required: workspace.saturating_add(1),
                budget,
            });
        }
        if basis.shells.iter().all(|shell| shell.contr.is_empty()) {
            return Self::from_portable_basis(basis, workspace, token).map_err(setup_error);
        }
        let adapted = adapt_basis(basis, None, token).map_err(setup_error)?;
        let basis = adapted.basis;
        let aos = adapted.aos;

        let mut offset = 0;
        let shells = basis
            .shells()
            .iter()
            .map(|shell| {
                let count = shell.n_func();
                let mut locations = vec![(0, 0.0); count];
                for (local, ao) in aos[offset..offset + count].iter().enumerate() {
                    locations[ao.index - offset] = (offset + local, ao.scale);
                }
                offset += count;
                locations
            })
            .collect();
        Ok(Self {
            basis,
            shells,
            workspace,
        })
    }

    // Portable snapshots carry normalized Cartesian components rather than
    // the original shell grouping. Evaluate each component as one selected
    // Cartesian function and sum it into the original AO.
    fn from_portable_basis(
        basis: &Basis,
        workspace: u64,
        token: CancellationToken<'_>,
    ) -> Result<Self, IntegralAdapterError> {
        let mut shells = Vec::new();
        let mut locations = Vec::new();
        let mut effective = Vec::new();
        let mut scales = Vec::new();
        for (ao, components) in basis.normalized_components.iter().enumerate() {
            for component in components {
                token.check()?;
                let shell = shells.len();
                let [x, y, z] = component.angular_momentum.map(usize::from).into();
                let l = x + y + z;
                if l > usize::from(MAX_L) {
                    return Err(IntegralAdapterError::UnsupportedAngularMomentum {
                        shell,
                        l: u8::try_from(l).unwrap_or(u8::MAX),
                    });
                }
                let exponents = component.primitives.iter().map(|p| p.exponent).collect();
                let coefficients = component
                    .primitives
                    .iter()
                    .map(|p| p.coefficient / cart_norm(p.exponent, l, 0, 0))
                    .collect();
                let converted = integral::Shell::new(
                    l,
                    basis.shells[basis.shell_ids[ao]].origin.into(),
                    exponents,
                    coefficients,
                )
                .map_err(|_| IntegralAdapterError::InvalidPrimitives { shell })?;
                let reconstructed: Vec<_> = (0..converted.n_prim())
                    .map(|p| converted.primitive_coeff(p))
                    .collect();
                if reconstructed
                    .iter()
                    .zip(&component.primitives)
                    .any(|(actual, p)| {
                        !actual.is_finite()
                            || (actual - p.coefficient).abs() > 1e-14 * p.coefficient.abs()
                    })
                {
                    return Err(IntegralAdapterError::InvalidPrimitives { shell });
                }
                let mut mapping = vec![(ao, 0.0); converted.n_func()];
                mapping[cart_index([x, y, z])] = (ao, 1.0);
                scales.extend(mapping.iter().map(|&(_, scale)| Ao { index: 0, scale }));
                locations.push(mapping);
                effective.push(reconstructed);
                shells.push(converted);
            }
        }
        primitive_screening_error(&shells, &effective, &scales, None, token)?;
        Ok(Self {
            basis: integral::Basis::new(shells),
            shells: locations,
            workspace,
        })
    }

    pub(super) fn first_transform<T: CancellationCheck>(
        &self,
        coefficients: &DMatrix<f64>,
        output: &mut DMatrix<f64>,
        token: &T,
    ) -> Result<(), T::Error> {
        let n = coefficients.ncols();
        for (i, first) in self.shells.iter().enumerate() {
            for (j, second) in self.shells.iter().enumerate().take(i + 1) {
                for (k, third) in self.shells.iter().enumerate() {
                    for (l, fourth) in self.shells.iter().enumerate().take(k + 1) {
                        token.check()?;
                        let block = self.basis.eri_block(i, j, k, l);
                        let mut values = block.into_iter();
                        for &(mu, a) in first {
                            for &(nu, b) in second {
                                for &(lambda, c) in third {
                                    for &(sigma, d) in fourth {
                                        let value = values.next().expect("shell block dimensions")
                                            * a
                                            * b
                                            * c
                                            * d;
                                        if a == 0.0 || b == 0.0 || c == 0.0 || d == 0.0 {
                                            continue;
                                        }
                                        let base = n * (lambda + n * sigma);
                                        let swapped = n * (sigma + n * lambda);
                                        for occupied in 0..coefficients.nrows() {
                                            let term = coefficients[(occupied, mu)] * value;
                                            output[(occupied, nu + base)] += term;
                                            if k != l {
                                                output[(occupied, nu + swapped)] += term;
                                            }
                                            if i != j {
                                                let term = coefficients[(occupied, nu)] * value;
                                                output[(occupied, mu + base)] += term;
                                                if k != l {
                                                    output[(occupied, mu + swapped)] += term;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

fn setup_error(error: IntegralAdapterError) -> Mp2Error {
    match error {
        IntegralAdapterError::Cancelled(error) => error.into(),
        error => Mp2Error::DirectSetup(error.to_string()),
    }
}
