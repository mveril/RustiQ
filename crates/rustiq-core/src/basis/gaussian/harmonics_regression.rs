use super::*;

// Frozen from d324ea4 to detect changes in component order or floating-point bits.
fn original_angular_components(l: u8, pure: bool) -> Vec<Vec<(Vector3<u8>, f64)>> {
    fn factorial(n: u8) -> f64 {
        (1..=n).map(f64::from).product()
    }
    fn moment(n: u8) -> f64 {
        if n % 2 == 1 {
            return 0.0;
        }
        let mut value = (PI / 2.0).sqrt();
        for k in 1..=n / 2 {
            value *= f64::from(2 * k - 1) / 4.0;
        }
        value
    }
    if !pure || l <= 1 {
        return generate_angular_momentum_combinations_vector(l)
            .into_iter()
            .map(|angular_momentum| vec![(angular_momentum, 1.0)])
            .collect();
    }
    // Preserve the exact component order and coefficients of persisted d AOs.
    if l == 2 {
        return vec![
            vec![(Vector3::new(1, 1, 0), 1.0)],
            vec![(Vector3::new(0, 1, 1), 1.0)],
            vec![
                (Vector3::new(2, 0, 0), -0.5),
                (Vector3::new(0, 2, 0), -0.5),
                (Vector3::new(0, 0, 2), 1.0),
            ],
            vec![(Vector3::new(1, 0, 1), 1.0)],
            vec![
                (Vector3::new(2, 0, 0), 3.0_f64.sqrt() / 2.0),
                (Vector3::new(0, 2, 0), -3.0_f64.sqrt() / 2.0),
            ],
        ];
    }
    let mut result = Vec::new();
    for signed_m in -i16::from(l)..=i16::from(l) {
        let m = u8::try_from(signed_m.unsigned_abs()).expect("magnetic quantum number fits in u8");
        let mut polynomial = std::collections::BTreeMap::<(u8, u8, u8), f64>::new();
        // Associated Legendre expansion times (x + i y)^m. Overall
        // phase and scale cancel during normalization; omit Condon–Shortley.
        for k in 0..=(l - m) / 2 {
            let prefactor = (-1.0_f64).powi(i32::from(k)) * factorial(2 * l - 2 * k)
                / (factorial(k) * factorial(l - k) * factorial(l - m - 2 * k));
            for y in 0..=m {
                if (signed_m < 0 && y % 2 == 0) || (signed_m >= 0 && y % 2 == 1) {
                    continue;
                }
                let phase = (-1.0_f64).powi(i32::from(y / 2));
                let binomial = factorial(m) / (factorial(y) * factorial(m - y));
                for a in 0..=k {
                    for b in 0..=k - a {
                        let c = k - a - b;
                        let coefficient = prefactor * phase * binomial * factorial(k)
                            / (factorial(a) * factorial(b) * factorial(c));
                        *polynomial
                            .entry((m - y + 2 * a, y + 2 * b, l - m - 2 * k + 2 * c))
                            .or_default() += coefficient;
                    }
                }
            }
        }
        let mut norm = 0.0;
        for (&(x, y, z), &a) in &polynomial {
            for (&(xx, yy, zz), &b) in &polynomial {
                norm += a * b * moment(x + xx) * moment(y + yy) * moment(z + zz);
            }
        }
        let norm = norm.sqrt();
        result.push(
            polynomial
                .into_iter()
                .filter(|(_, c)| *c != 0.0)
                .map(|((x, y, z), c)| {
                    (
                        Vector3::new(x, y, z),
                        c / norm
                            / gaussian_norm_const(1.0, u32::from(x), u32::from(y), u32::from(z)),
                    )
                })
                .collect(),
        );
    }
    result
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn higher_spherical_components_match_d324ea4_bit_for_bit() {
    for l in 3..=super::super::MAX_SPHERICAL_ANGULAR_MOMENTUM {
        let expected = original_angular_components(l, true);
        let actual = generate_angular_components(l, true);
        assert_eq!(actual.len(), expected.len());
        for (actual, expected) in actual.iter().zip(&expected) {
            assert_eq!(actual.len(), expected.len());
            for ((actual_powers, actual_weight), (expected_powers, expected_weight)) in
                actual.iter().zip(expected)
            {
                assert_eq!(actual_powers, expected_powers);
                assert_eq!(actual_weight.to_bits(), expected_weight.to_bits(), "l={l}");
            }
        }
    }
}
