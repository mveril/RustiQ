use bounded_vec_deque::BoundedVecDeque;
use nalgebra::{DMatrix, DVector};
use rayon::prelude::*;

#[derive(Debug, Clone)]
pub(crate) struct DiisEntry<V, R> {
    pub(crate) value: V,
    residual: R,
}

/// Operations needed by Pulay extrapolation. Values and residuals need not
/// belong to the same vector space.
pub(crate) trait DiisSpace {
    type Value: Sync;
    type Residual: Sync;

    fn dot(left: &Self::Residual, right: &Self::Residual) -> f64;
    fn combine(entries: &[(&Self::Value, f64)]) -> Option<Self::Value>;
}

#[derive(Debug, Clone)]
pub(crate) struct Pulay<S: DiisSpace> {
    pub(crate) history: BoundedVecDeque<DiisEntry<S::Value, S::Residual>>,
}

impl<S: DiisSpace> Pulay<S> {
    pub(crate) fn new(max_history: usize) -> Self {
        Self {
            history: BoundedVecDeque::new(max_history),
        }
    }

    pub(crate) fn clear(&mut self) {
        self.history.clear();
    }

    pub(crate) fn push(&mut self, value: S::Value, residual: S::Residual) {
        self.history.push_back(DiisEntry { value, residual });
    }

    pub(crate) fn extrapolate(&self) -> Option<S::Value> {
        // Nearly dependent residuals can give enormous DIIS weights. Discard
        // older entries until the solve gives bounded, finite coefficients.
        for history_size in (2..=self.history.len()).rev() {
            let start = self.history.len() - history_size;
            let b_size = history_size + 1;
            let b_values = (0..b_size.pow(2))
                .into_par_iter()
                .map(|index| {
                    let i = index % b_size;
                    let j = index / b_size;
                    match (i == history_size, j == history_size) {
                        (false, false) => S::dot(
                            &self.history[start + i].residual,
                            &self.history[start + j].residual,
                        ),
                        (true, true) => 0.0,
                        _ => -1.0,
                    }
                })
                .collect::<Vec<_>>();
            let b_matrix = DMatrix::from_column_slice(b_size, b_size, &b_values);

            let mut rhs = DVector::zeros(b_size);
            rhs[history_size] = -1.0;
            let Some(coefficients) = b_matrix.lu().solve(&rhs) else {
                continue;
            };
            if !coefficients
                .iter()
                .all(|coefficient| coefficient.is_finite())
                || coefficients
                    .rows(0, history_size)
                    .iter()
                    .map(|c| c.abs())
                    .sum::<f64>()
                    > 10.0
            {
                continue;
            }

            let entries = (0..history_size)
                .map(|i| (&self.history[start + i].value, coefficients[i]))
                .collect::<Vec<_>>();
            if let Some(value) = S::combine(&entries) {
                return Some(value);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ScalarValues;

    impl DiisSpace for ScalarValues {
        type Value = f64;
        type Residual = [f64; 2];

        fn dot(left: &Self::Residual, right: &Self::Residual) -> f64 {
            left.iter().zip(right).map(|(a, b)| a * b).sum()
        }

        fn combine(entries: &[(&f64, f64)]) -> Option<f64> {
            let value: f64 = entries.iter().map(|(v, c)| *v * c).sum();
            value.is_finite().then_some(value)
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn extrapolates_values_in_a_different_space_from_residuals() {
        let mut diis = Pulay::<ScalarValues>::new(2);
        diis.push(10.0, [1.0, 0.0]);
        assert!(diis.extrapolate().is_none());
        diis.push(20.0, [0.0, 2.0]);
        approx::assert_abs_diff_eq!(diis.extrapolate().unwrap(), 12.0, epsilon = 1e-12);
        diis.clear();
        assert!(diis.extrapolate().is_none());
    }
}
