//! Coulomb metric density fitting for the Coulomb and exchange operators.

use nalgebra::{linalg::SymmetricEigen, DMatrix};
use thiserror::Error;

use super::{numerical_error::NumericalError, spin::SpinMatrices};
use crate::{
    basis::gaussian::basis::Basis,
    cancellation::{CancellationToken, Cancelled},
    integral_adapter::{adapt_basis, AdaptedBasis, Ao, DirectSetupError},
};

pub(crate) const METRIC_RELATIVE_CUTOFF: f64 = 1e-10;

/// Failures while constructing the Coulomb metric and fitting factors.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum DensityFittingError {
    #[error(transparent)]
    Cancelled(#[from] Cancelled),
    #[error("could not adapt density fitting basis: {0}")]
    Basis(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error(
        "density fitting needs an estimated {required} bytes, exceeding the {budget}-byte budget"
    )]
    MemoryBudget { required: u128, budget: u64 },
    #[error("auxiliary Coulomb metric is nonfinite, indefinite, or has no retained eigenvectors")]
    InvalidMetric,
    #[error("density fitting integrals contain nonfinite values")]
    NonFiniteIntegrals,
}

/// Each column contains one symmetric AO matrix in RustiQ AO order.
pub(crate) struct DensityFittedFockBuilder {
    factors: DMatrix<f64>,
}

impl DensityFittedFockBuilder {
    pub(crate) fn new(
        basis: &Basis,
        auxiliary: &Basis,
        budget: u64,
        token: CancellationToken<'_>,
    ) -> Result<Self, DensityFittingError> {
        token.check()?;
        let n = basis.nbasis() as u128;
        let m = auxiliary.nbasis() as u128;
        // Allow for the factor tensor, metric and eigensolver temporaries,
        // per-shell staging, SCF matrix scratch, and upstream engine workspaces.
        let required = n
            .saturating_pow(2)
            .saturating_mul(m.saturating_add(32))
            .saturating_add(m.saturating_pow(2).saturating_mul(8))
            .saturating_add(n.saturating_pow(2).saturating_mul(m).saturating_mul(2))
            .saturating_mul(8)
            .saturating_add(192 << 20);
        if required > u128::from(budget).min(isize::MAX as u128) {
            return Err(DensityFittingError::MemoryBudget { required, budget });
        }
        let adapt = |basis| {
            adapt_basis(basis, None, token).map_err(|error| match error {
                DirectSetupError::Cancelled(cancelled) => DensityFittingError::Cancelled(cancelled),
                other => DensityFittingError::Basis(Box::new(other)),
            })
        };
        let main = adapt(basis)?;
        let aux = adapt(auxiliary)?;
        let whitening = metric_whitening(&aux, token)?;
        let factors = build_factors(&main, &aux, &whitening, token)?;
        Ok(Self { factors })
    }

    pub(crate) fn restricted(
        &mut self,
        core: &DMatrix<f64>,
        density: &DMatrix<f64>,
        token: CancellationToken<'_>,
    ) -> Result<DMatrix<f64>, NumericalError> {
        self.contract(core, [density], 0.5, token)
            .map(|[fock]| fock)
    }

    pub(crate) fn spin_resolved(
        &mut self,
        core: &DMatrix<f64>,
        density: &SpinMatrices,
        token: CancellationToken<'_>,
    ) -> Result<SpinMatrices, NumericalError> {
        self.contract(core, [&density.alpha, &density.beta], 1.0, token)
            .map(|[alpha, beta]| SpinMatrices::new(alpha, beta))
    }

    fn contract<const N: usize>(
        &self,
        core: &DMatrix<f64>,
        densities: [&DMatrix<f64>; N],
        exchange_scale: f64,
        token: CancellationToken<'_>,
    ) -> Result<[DMatrix<f64>; N], NumericalError> {
        token.check()?;
        let n = core.nrows();
        let mut focks = std::array::from_fn(|_| core.clone());
        let mut intermediate = DMatrix::zeros(n, n);
        for column in self.factors.column_iter() {
            token.check()?;
            let factor = nalgebra::DMatrixView::from_slice(column.as_slice(), n, n);
            let charge = densities
                .iter()
                .map(|density| factor.dot(*density))
                .sum::<f64>();
            for (fock, density) in focks.iter_mut().zip(densities) {
                for (value, coefficient) in fock.iter_mut().zip(factor.iter()) {
                    *value += charge * coefficient;
                }
                intermediate.gemm(1.0, &factor, density, 0.0);
                fock.gemm(-exchange_scale, &intermediate, &factor, 1.0);
            }
        }
        for fock in &mut focks {
            if !fock.iter().all(|value| value.is_finite()) {
                return Err(NumericalError::NonFiniteValues {
                    values: "density fitted Fock matrix",
                });
            }
            // Matrix multiplication can round the two triangles differently.
            for j in 0..n {
                for i in j + 1..n {
                    let symmetric = fock[(i, j)].midpoint(fock[(j, i)]);
                    fock[(i, j)] = symmetric;
                    fock[(j, i)] = symmetric;
                }
            }
        }
        Ok(focks)
    }
}

fn metric_whitening(
    aux: &AdaptedBasis,
    token: CancellationToken<'_>,
) -> Result<DMatrix<f64>, DensityFittingError> {
    let n = aux.aos.len();
    let raw = aux.basis.eri_2c();
    token.check()?;
    let metric = DMatrix::from_fn(n, n, |i, j| {
        let (p, q) = (aux.aos[i], aux.aos[j]);
        raw[p.index * n + q.index] * p.scale * q.scale
    });
    drop(raw);
    if n == 0 || !metric.iter().all(|value| value.is_finite()) {
        return Err(DensityFittingError::InvalidMetric);
    }
    let eig = SymmetricEigen::try_new(metric, f64::EPSILON, 100 * n)
        .ok_or(DensityFittingError::InvalidMetric)?;
    token.check()?;
    let max = eig.eigenvalues.max();
    let cutoff = max * METRIC_RELATIVE_CUTOFF;
    if max <= 0.0
        || eig
            .eigenvalues
            .iter()
            .any(|&value| !value.is_finite() || value < -cutoff)
    {
        return Err(DensityFittingError::InvalidMetric);
    }
    let columns = eig
        .eigenvalues
        .iter()
        .enumerate()
        .filter(|&(_, &value)| value > cutoff)
        .map(|(index, value)| (index, value.sqrt().recip()))
        .collect::<Vec<_>>();
    Ok(DMatrix::from_fn(n, columns.len(), |row, col| {
        let (index, scale) = columns[col];
        eig.eigenvectors[(row, index)] * scale
    }))
}

fn inverse_map(basis: &AdaptedBasis) -> Vec<Ao> {
    let mut inverse = vec![
        Ao {
            index: 0,
            scale: 0.0
        };
        basis.aos.len()
    ];
    for (index, ao) in basis.aos.iter().enumerate() {
        inverse[ao.index] = Ao {
            index,
            scale: ao.scale,
        };
    }
    inverse
}

fn shell_offsets(basis: &integral::Basis) -> Vec<usize> {
    basis
        .shells()
        .iter()
        .scan(0, |offset, shell| {
            let current = *offset;
            *offset += shell.n_func();
            Some(current)
        })
        .collect()
}

fn build_factors(
    main: &AdaptedBasis,
    aux: &AdaptedBasis,
    whitening: &DMatrix<f64>,
    token: CancellationToken<'_>,
) -> Result<DMatrix<f64>, DensityFittingError> {
    let (main_map, aux_map) = (inverse_map(main), inverse_map(aux));
    let (main_offsets, aux_offsets) = (shell_offsets(&main.basis), shell_offsets(&aux.basis));
    let n = main_map.len();
    let mut factors = DMatrix::zeros(n * n, whitening.ncols());
    let shells = main.basis.shells();
    for (i, si) in shells.iter().enumerate() {
        for (j, sj) in shells[..=i].iter().enumerate() {
            let (ni, nj) = (si.n_func(), sj.n_func());
            let mut integrals = DMatrix::zeros(ni * nj, aux_map.len());
            for (p, sp) in aux.basis.shells().iter().enumerate() {
                token.check()?;
                let block = main.basis.eri_3c_block(&aux.basis, i, j, p);
                for (pair, row) in block.chunks_exact(sp.n_func()).enumerate() {
                    let a = main_map[main_offsets[i] + pair / nj];
                    let b = main_map[main_offsets[j] + pair % nj];
                    for (local, &value) in row.iter().enumerate() {
                        let c = aux_map[aux_offsets[p] + local];
                        integrals[(pair, c.index)] = value * a.scale * b.scale * c.scale;
                    }
                }
            }
            let projected = integrals * whitening;
            for (pair, row) in projected.row_iter().enumerate() {
                let a = main_map[main_offsets[i] + pair / nj].index;
                let b = main_map[main_offsets[j] + pair % nj].index;
                if i == j && a < b {
                    continue;
                }
                factors.row_mut(a + n * b).copy_from(&row);
                factors.row_mut(b + n * a).copy_from(&row);
            }
        }
    }
    token.check()?;
    if factors.iter().any(|value| !value.is_finite()) {
        return Err(DensityFittingError::NonFiniteIntegrals);
    }
    Ok(factors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        eri::{index::PairIndex, CompactEri},
        test_utils,
    };

    #[test]
    fn exact_product_is_recovered_with_redundant_auxiliary_functions() {
        use crate::basis::gaussian::{contraction::Contraction, shell::Shell};
        use nalgebra::Point3;

        let shell = |exponent| {
            Shell::new(
                vec![exponent],
                vec![Contraction::new(0, false, vec![1.0])],
                Point3::origin(),
            )
        };
        let orbital = Basis::new(vec![shell(0.5)]);
        // The product of two exponent-0.5 primitives has exponent 1.0.
        let auxiliary = Basis::new(vec![shell(1.0), shell(1.0)]);
        let builder = DensityFittedFockBuilder::new(
            &orbital,
            &auxiliary,
            u64::MAX,
            CancellationToken::never(),
        )
        .unwrap();
        assert_eq!(builder.factors.ncols(), 1);
        let eri = builder.factors[(0, 0)].powi(2);
        let expected = (2.0 / std::f64::consts::PI).sqrt();
        assert!((eri - expected).abs() < 1e-12);
    }

    #[test]
    fn fitting_checks_budget_and_cancellation_before_building_integrals() {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        assert!(matches!(
            DensityFittedFockBuilder::new(&basis, &basis, 1, CancellationToken::never()),
            Err(DensityFittingError::MemoryBudget { budget: 1, .. })
        ));
        let source = crate::cancellation::CancellationTokenSource::new();
        source.cancel();
        assert!(matches!(
            DensityFittedFockBuilder::new(&basis, &basis, u64::MAX, source.token()),
            Err(DensityFittingError::Cancelled(_))
        ));
    }

    #[test]
    fn contractions_match_explicit_fitted_integrals() {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let token = CancellationToken::never();
        let mut builder = DensityFittedFockBuilder::new(&basis, &basis, u64::MAX, token).unwrap();
        let mut values = Vec::new();
        for p in 0..3 {
            let (i, j) = PairIndex(p).indices();
            for q in 0..=p {
                let (k, l) = PairIndex(q).indices();
                values.push(
                    builder
                        .factors
                        .row(i + 2 * j)
                        .dot(&builder.factors.row(k + 2 * l)),
                );
            }
        }
        let eri = CompactEri::from_ordered_values(2, values).unwrap();
        let core = DMatrix::from_diagonal_element(2, 2, -0.5);
        let alpha = DMatrix::from_row_slice(2, 2, &[0.7, 0.3, 0.3, 0.2]);
        let beta = DMatrix::from_row_slice(2, 2, &[0.1, -0.2, -0.2, 0.6]);
        let total = &alpha + &beta;
        let tolerance = 1e-12;
        let actual = builder.restricted(&core, &total, token).unwrap();
        let never = crate::cancellation::NeverCancellationToken::new();
        let expected = super::super::fock::restricted(&core, &eri, &total, &never).unwrap();
        assert!((actual - expected).amax() < tolerance);
        let densities = SpinMatrices::new(alpha, beta);
        let actual = builder.spin_resolved(&core, &densities, token).unwrap();
        let expected = super::super::fock::spin_resolved(&core, &eri, &densities, &never).unwrap();
        assert!((actual.alpha - expected.alpha).amax() < tolerance);
        assert!((actual.beta - expected.beta).amax() < tolerance);
    }
}
