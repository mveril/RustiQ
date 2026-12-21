#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PairIndex(pub usize);

impl PairIndex {
    pub fn new(i: usize, j: usize) -> Self {
        Self::checked_new(i, j).expect("AO pair index overflows")
    }

    pub fn checked_new(i: usize, j: usize) -> Option<Self> {
        let (hi, lo) = (i.max(j), i.min(j));
        triangular_number(hi)?.checked_add(lo).map(Self)
    }

    pub fn indices(self) -> (usize, usize) {
        let mut low = 0;
        let mut high = self.0.saturating_add(1);

        while low + 1 < high {
            let middle = low + (high - low) / 2;
            if triangular_number(middle).is_some_and(|value| value <= self.0) {
                low = middle;
            } else {
                high = middle;
            }
        }

        let second = self.0 - triangular_number(low).expect("decoded triangular number fits");
        (low, second)
    }
}

pub(super) fn triangular_number(value: usize) -> Option<usize> {
    let next = value.checked_add(1)?;
    if value.is_multiple_of(2) {
        (value / 2).checked_mul(next)
    } else {
        value.checked_mul(next / 2)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EriIndex(pub usize);
impl EriIndex {
    pub fn from_pairs(p: PairIndex, q: PairIndex) -> EriIndex {
        EriIndex(
            PairIndex::checked_new(p.0, q.0)
                .expect("ERI index overflows")
                .0,
        )
    }

    pub fn checked_new(mu: usize, nu: usize, lambda: usize, sigma: usize) -> Option<Self> {
        let p = PairIndex::checked_new(mu, nu)?.0;
        let q = PairIndex::checked_new(lambda, sigma)?.0;
        PairIndex::checked_new(p, q).map(|index| Self(index.0))
    }

    pub fn new(mu: usize, nu: usize, lambda: usize, sigma: usize) -> EriIndex {
        EriIndex::from_pairs(PairIndex::new(mu, nu), PairIndex::new(lambda, sigma))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn checked_indices_reject_overflow_and_preserve_layout() {
        assert_eq!(PairIndex::checked_new(usize::MAX, 0), None);
        assert_eq!(EriIndex::checked_new(usize::MAX, 0, 0, 0), None);
        for i in 0..5 {
            for j in 0..5 {
                assert_eq!(PairIndex::checked_new(i, j), Some(PairIndex::new(i, j)));
                assert_eq!(
                    EriIndex::checked_new(i, j, j, i),
                    Some(EriIndex::new(i, j, j, i))
                );
            }
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn pair_index_avoids_intermediate_multiplication_overflow() {
        if usize::BITS >= 64 {
            let index = usize::try_from(1_u64 << 32).unwrap();
            assert_eq!(
                PairIndex::new(index, 0),
                PairIndex::checked_new(index, 0).unwrap()
            );
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_pair_index_matches_triangular_layout() {
        let mut expected = 0;
        for i in 0..5 {
            for j in 0..=i {
                assert_eq!(PairIndex::new(i, j), PairIndex(expected));
                assert_eq!(PairIndex::new(j, i), PairIndex(expected));
                assert_eq!(PairIndex(expected).indices(), (i, j));
                expected += 1;
            }
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_eri_index_matches_pair_of_pairs_triangular_layout() {
        let pair_count = 10;
        let mut expected = 0;
        for p in 0..pair_count {
            for q in 0..=p {
                let (mu, nu) = PairIndex(p).indices();
                let (lambda, sigma) = PairIndex(q).indices();

                assert_eq!(
                    EriIndex::from_pairs(PairIndex(p), PairIndex(q)),
                    EriIndex(expected)
                );
                assert_eq!(
                    EriIndex::from_pairs(PairIndex(q), PairIndex(p)),
                    EriIndex(expected)
                );
                assert_eq!(EriIndex::new(mu, nu, lambda, sigma), EriIndex(expected));
                assert_eq!(EriIndex::new(lambda, sigma, mu, nu), EriIndex(expected));
                expected += 1;
            }
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_eri_index_covers_unique_quartets_without_gaps() {
        let basis_functions = 5;
        let pair_count = basis_functions * (basis_functions + 1) / 2;
        let unique_quartets = pair_count * (pair_count + 1) / 2;
        let mut seen = HashSet::new();

        for mu in 0..basis_functions {
            for nu in 0..basis_functions {
                for lambda in 0..basis_functions {
                    for sigma in 0..basis_functions {
                        seen.insert(EriIndex::new(mu, nu, lambda, sigma).0);
                    }
                }
            }
        }

        assert_eq!(seen.len(), unique_quartets);
        for index in 0..unique_quartets {
            assert!(seen.contains(&index), "missing compact ERI index {index}");
        }
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Index fixture exceeds 32-bit addressability"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_pair_index_decodes_large_indices_exactly() {
        let first = 100_000_000;
        let second = 42_424_242;
        let pair = PairIndex::new(first, second);

        assert_eq!(pair.indices(), (first, second));
    }
}
