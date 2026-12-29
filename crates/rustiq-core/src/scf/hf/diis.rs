use nalgebra::DMatrix;
use rayon::prelude::*;
use thiserror::Error;

use crate::{
    config::validated::DiisSize,
    diis::{DiisSpace, Pulay},
};

use super::spin::Spin;

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum DiisError {
    #[error("DIIS history size must be at least 2, got {0}")]
    HistoryTooSmall(usize),
}
#[derive(Debug, Clone)]
struct MatrixSpace;

impl DiisSpace for MatrixSpace {
    type Value = DMatrix<f64>;
    type Residual = DMatrix<f64>;

    fn dot(left: &Self::Residual, right: &Self::Residual) -> f64 {
        left.dot(right)
    }

    fn combine(entries: &[(&Self::Value, f64)]) -> Option<Self::Value> {
        let (nrows, ncols) = entries[0].0.shape();
        let values = (0..nrows * ncols)
            .into_par_iter()
            .map(|index| {
                let mu = index % nrows;
                let nu = index / nrows;
                entries
                    .iter()
                    .map(|(matrix, coefficient)| matrix[(mu, nu)] * coefficient)
                    .sum()
            })
            .collect::<Vec<f64>>();
        values
            .iter()
            .all(|value| value.is_finite())
            .then(|| DMatrix::from_column_slice(nrows, ncols, &values))
    }
}

#[derive(Debug, Clone)]
pub(crate) struct DiisAccelerator {
    engine: Pulay<MatrixSpace>,
}

impl DiisAccelerator {
    pub(crate) fn new(max_history: DiisSize) -> Self {
        Self {
            engine: Pulay::new(max_history.into_inner()),
        }
    }

    pub(crate) fn try_new(max_history: usize) -> Result<Self, DiisError> {
        let max_history =
            DiisSize::try_new(max_history).map_err(|_| DiisError::HistoryTooSmall(max_history))?;
        Ok(Self::new(max_history))
    }

    pub(crate) fn clear(&mut self) {
        self.engine.clear();
    }

    pub(crate) fn extrapolate(
        &mut self,
        fock_matrix: &DMatrix<f64>,
        density_matrix: &DMatrix<f64>,
        overlap_matrix: &DMatrix<f64>,
    ) -> Option<DMatrix<f64>> {
        let error_matrix = Self::error_matrix(fock_matrix, density_matrix, overlap_matrix);
        self.extrapolate_with_error(fock_matrix, error_matrix)
    }

    /// Extrapolates both UHF spin channels with one shared set of DIIS weights.
    pub(crate) fn extrapolate_spin(
        &mut self,
        fock: &Spin<&DMatrix<f64>>,
        density: &Spin<&DMatrix<f64>>,
        overlap: &DMatrix<f64>,
    ) -> Option<Spin<DMatrix<f64>>> {
        let n = fock.alpha().nrows();
        let mut combined_fock = DMatrix::zeros(n, 2 * n);
        combined_fock.columns_mut(0, n).copy_from(fock.alpha());
        combined_fock.columns_mut(n, n).copy_from(fock.beta());

        let mut combined_error = DMatrix::zeros(n, 2 * n);
        combined_error
            .columns_mut(0, n)
            .copy_from(&Self::error_matrix(fock.alpha(), density.alpha(), overlap));
        combined_error
            .columns_mut(n, n)
            .copy_from(&Self::error_matrix(fock.beta(), density.beta(), overlap));

        self.extrapolate_with_error(&combined_fock, combined_error)
            .map(|extrapolated| {
                Spin::new(
                    extrapolated.columns(0, n).into_owned(),
                    extrapolated.columns(n, n).into_owned(),
                )
            })
    }

    pub(crate) fn extrapolate_with_error(
        &mut self,
        fock_matrix: &DMatrix<f64>,
        error_matrix: DMatrix<f64>,
    ) -> Option<DMatrix<f64>> {
        self.push_history(fock_matrix.clone(), error_matrix);
        self.extrapolated_fock_matrix()
    }

    pub(crate) fn error_matrix(
        fock_matrix: &DMatrix<f64>,
        density_matrix: &DMatrix<f64>,
        overlap_matrix: &DMatrix<f64>,
    ) -> DMatrix<f64> {
        let density_overlap = density_matrix * overlap_matrix;
        let overlap_density = overlap_matrix * density_matrix;
        fock_matrix * density_overlap - overlap_density * fock_matrix
    }

    fn push_history(&mut self, fock_matrix: DMatrix<f64>, error_matrix: DMatrix<f64>) {
        self.engine.push(fock_matrix, error_matrix);
    }

    fn extrapolated_fock_matrix(&self) -> Option<DMatrix<f64>> {
        self.engine.extrapolate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nalgebra::DVector;

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_joint_spin_residuals_use_common_weights() {
        let mut diis = DiisAccelerator::try_new(6).unwrap();
        // The spin residuals occupy separate columns: minimizing their squared
        // norm gives weights 4/5 and 1/5, even though each spin alone can cancel.
        let first = DMatrix::from_row_slice(1, 2, &[10.0, 100.0]);
        let second = DMatrix::from_row_slice(1, 2, &[20.0, 200.0]);
        assert!(diis
            .extrapolate_with_error(&first, DMatrix::from_row_slice(1, 2, &[1.0, 0.0]))
            .is_none());
        let result = diis
            .extrapolate_with_error(&second, DMatrix::from_row_slice(1, 2, &[0.0, 2.0]))
            .unwrap();
        approx::assert_abs_diff_eq!(
            result,
            DMatrix::from_row_slice(1, 2, &[12.0, 120.0]),
            epsilon = 1e-12
        );
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_error_matrix_is_zero_for_commuting_matrices() {
        let fock = DMatrix::from_diagonal(&DVector::from_vec(vec![1.0, 2.0]));
        let density = DMatrix::from_diagonal(&DVector::from_vec(vec![2.0, 0.0]));
        let overlap = DMatrix::identity(2, 2);

        let error = DiisAccelerator::error_matrix(&fock, &density, &overlap);

        assert!(error.norm() < 1e-12);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_extrapolate_waits_for_two_history_entries() {
        let mut diis = DiisAccelerator::new(DiisSize::try_new(6).unwrap());
        let fock = DMatrix::identity(2, 2);
        let density = DMatrix::identity(2, 2);
        let overlap = DMatrix::identity(2, 2);

        assert!(diis.extrapolate(&fock, &density, &overlap).is_none());
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    #[allow(
        clippy::float_cmp,
        reason = "DIIS history selection must return the exact stored fixture values"
    )]
    fn test_history_discards_oldest_entry() {
        let mut diis = DiisAccelerator::new(DiisSize::try_new(2).unwrap());
        let error = DMatrix::zeros(1, 1);

        diis.push_history(DMatrix::from_element(1, 1, 1.0), error.clone());
        diis.push_history(DMatrix::from_element(1, 1, 2.0), error.clone());
        diis.push_history(DMatrix::from_element(1, 1, 3.0), error);

        assert_eq!(diis.engine.history.len(), 2);
        assert_eq!(diis.engine.history[0].value[(0, 0)], 2.0);
        assert_eq!(diis.engine.history[1].value[(0, 0)], 3.0);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_try_new_rejects_small_history() {
        let result = DiisAccelerator::try_new(1);

        assert!(matches!(result, Err(DiisError::HistoryTooSmall(1))));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_dependent_old_residual_is_dropped() {
        let mut diis = DiisAccelerator::try_new(3).unwrap();
        diis.push_history(
            DMatrix::from_element(1, 1, 100.0),
            DMatrix::from_row_slice(1, 2, &[1.0, 0.0]),
        );
        diis.push_history(
            DMatrix::from_element(1, 1, 2.0),
            DMatrix::from_row_slice(1, 2, &[1.0, 0.0]),
        );
        diis.push_history(
            DMatrix::from_element(1, 1, 3.0),
            DMatrix::from_row_slice(1, 2, &[0.0, 1.0]),
        );

        let result = diis.extrapolated_fock_matrix().unwrap();
        approx::assert_abs_diff_eq!(result[(0, 0)], 2.5, epsilon = 1e-12);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_large_cancelling_weights_are_rejected() {
        let mut diis = DiisAccelerator::try_new(2).unwrap();
        diis.push_history(
            DMatrix::from_element(1, 1, 1.0),
            DMatrix::from_element(1, 1, 1.0),
        );
        diis.push_history(
            DMatrix::from_element(1, 1, 2.0),
            DMatrix::from_element(1, 1, 1.0001),
        );
        assert!(diis.extrapolated_fock_matrix().is_none());
    }
}
