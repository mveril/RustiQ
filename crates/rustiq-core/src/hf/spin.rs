//! Paired alpha and beta data independent of the orbital layout.

pub(crate) type SpinMatrices = Spin<nalgebra::DMatrix<f64>>;

/// A value for each electron spin component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spin<T> {
    pub(crate) alpha: T,
    pub(crate) beta: T,
}

impl<T> Spin<T> {
    /// Creates a pair of alpha and beta values.
    pub fn new(alpha: T, beta: T) -> Self {
        Self { alpha, beta }
    }

    /// Borrows the alpha component.
    #[must_use]
    pub fn alpha(&self) -> &T {
        &self.alpha
    }

    /// Borrows the beta component.
    #[must_use]
    pub fn beta(&self) -> &T {
        &self.beta
    }

    /// Borrows both components in alpha, beta order.
    #[must_use]
    pub fn as_ref(&self) -> Spin<&T> {
        Spin::new(&self.alpha, &self.beta)
    }

    /// Applies a function to each component, preserving alpha, beta order.
    pub fn map<U>(self, mut f: impl FnMut(T) -> U) -> Spin<U> {
        Spin::new(f(self.alpha), f(self.beta))
    }

    /// Applies a fallible conversion to each component in alpha, beta order.
    ///
    /// # Errors
    /// Returns the first error, without converting subsequent components.
    pub fn try_map<U, E>(self, mut f: impl FnMut(T) -> Result<U, E>) -> Result<Spin<U>, E> {
        Ok(Spin::new(f(self.alpha)?, f(self.beta)?))
    }

    /// Combines corresponding components from two spin pairs.
    pub fn zip_map<U, V>(self, other: Spin<U>, mut f: impl FnMut(T, U) -> V) -> Spin<V> {
        Spin::new(f(self.alpha, other.alpha), f(self.beta, other.beta))
    }

    /// Takes both components in alpha, beta order.
    #[must_use]
    pub fn into_parts(self) -> (T, T) {
        (self.alpha, self.beta)
    }

    /// Generates alpha and beta in order, stopping on the first error.
    pub(crate) fn try_generate<E>(mut generate: impl FnMut() -> Result<T, E>) -> Result<Self, E> {
        Ok(Self::new(generate()?, generate()?))
    }
}

impl<T: Clone> Spin<T> {
    pub(crate) fn duplicate(value: T) -> Self {
        Self {
            alpha: value.clone(),
            beta: value,
        }
    }
}

impl<T> IntoIterator for Spin<T> {
    type Item = T;
    type IntoIter = std::array::IntoIter<T, 2>;

    fn into_iter(self) -> Self::IntoIter {
        [self.alpha, self.beta].into_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::Spin;

    #[derive(Debug, PartialEq, Eq)]
    struct NotClone(&'static str);

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn try_generate_preserves_spin_order_and_stops_on_error() {
        let mut calls = 0;
        let generated = Spin::<usize>::try_generate(|| {
            calls += 1;
            Ok::<_, &'static str>(calls)
        })
        .unwrap();
        assert_eq!(generated.into_parts(), (1, 2));
        assert_eq!(calls, 2);

        let mut failed_calls = 0;
        let failure = Spin::<usize>::try_generate(|| {
            failed_calls += 1;
            Err::<usize, _>("first component failed")
        });
        assert_eq!(failure.unwrap_err(), "first component failed");
        assert_eq!(failed_calls, 1);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn as_ref_borrows_non_copy_non_clone_components_in_order() {
        let values = Spin::new(NotClone("alpha"), NotClone("beta"));
        let borrowed = values.as_ref();

        assert!(std::ptr::eq(*borrowed.alpha(), &raw const values.alpha));
        assert!(std::ptr::eq(*borrowed.beta(), &raw const values.beta));
        assert_eq!(borrowed.alpha().0, "alpha");
        assert_eq!(borrowed.beta().0, "beta");
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn into_parts_moves_non_clone_components_in_order() {
        let (alpha, beta) = Spin::new(NotClone("alpha"), NotClone("beta")).into_parts();

        assert_eq!(alpha.0, "alpha");
        assert_eq!(beta.0, "beta");
    }
}
