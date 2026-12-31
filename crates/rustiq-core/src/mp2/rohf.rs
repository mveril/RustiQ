use nalgebra::{DMatrix, DVector, SymmetricEigen};

use super::{
    uhf_correlation_energy_with_memory_cancellable, validate_denominator, Mp2Error, Mp2MemoryPlan,
    Mp2SpinInput, Source,
};
use crate::{
    cancellation::{CancellationKind, CancellationToken},
    scf::hf::{fock, numerical_error::NumericalError, spin::Spin},
};

struct Semicanonical {
    coefficients: DMatrix<f64>,
    energies: DVector<f64>,
    singles: f64,
}

fn semicanonicalize(
    coefficients: &DMatrix<f64>,
    fock: DMatrix<f64>,
    occupied: usize,
    frozen: usize,
    token: CancellationToken<'_>,
) -> Result<Semicanonical, Mp2Error> {
    token.check()?;
    let n = coefficients.ncols();
    let fock = coefficients.transpose() * fock * coefficients;
    if !fock.iter().all(|value| value.is_finite()) {
        return Err(NumericalError::NonFiniteValues {
            values: "ROHF spin Fock",
        }
        .into());
    }
    let mut rotation = DMatrix::identity(n, n);
    let mut energies = DVector::zeros(n);
    // Keep the selected frozen subspace invariant.
    for (start, end) in [(0, frozen), (frozen, occupied), (occupied, n)] {
        token.check()?;
        let size = end - start;
        if size != 0 {
            let eigen = SymmetricEigen::new(fock.view((start, start), (size, size)).into_owned());
            rotation
                .view_mut((start, start), (size, size))
                .copy_from(&eigen.eigenvectors);
            energies.rows_mut(start, size).copy_from(&eigen.eigenvalues);
        }
    }
    let coupling = rotation.transpose() * fock * &rotation;
    let mut singles = 0.0;
    for i in frozen..occupied {
        token.check()?;
        for a in occupied..n {
            let coupling = coupling[(i, a)];
            if coupling == 0.0 {
                continue;
            }
            let denominator = energies[i] - energies[a];
            validate_denominator(denominator)?;
            singles += coupling.powi(2) / denominator;
        }
    }
    token.check()?;
    Ok(Semicanonical {
        coefficients: coefficients * rotation,
        energies,
        singles,
    })
}

fn input(orbital: &Semicanonical, occupied_orbitals: usize, frozen: usize) -> Mp2SpinInput<'_> {
    Mp2SpinInput {
        mo_coefficients: &orbital.coefficients,
        orbital_energies: &orbital.energies,
        occupied_orbitals,
        frozen_orbitals: frozen,
    }
}

pub(crate) fn energy(
    coefficients: &DMatrix<f64>,
    core: &DMatrix<f64>,
    (occupations, frozen): (Spin<usize>, usize),
    source: Source<'_>,
    budget: u64,
    report: &mut impl FnMut(Mp2MemoryPlan),
    token: CancellationToken<'_>,
) -> Result<f64, Mp2Error> {
    token.check()?;
    if frozen > occupations.beta {
        return Err(Mp2Error::InvalidFrozenOrbitalCount {
            frozen,
            occupied: occupations.beta,
        });
    }
    #[cfg(feature = "direct-scf")]
    let Source::Stored(eri) = source
    else {
        return Err(Mp2Error::RohfRequiresStoredIntegrals);
    };
    #[cfg(not(feature = "direct-scf"))]
    let Source::Stored(eri) = source;
    // Conservative peak of the explicit matrix payloads in the preparation
    // phase, including spin densities/Focks, projected and rotated Focks, the
    // eigensolver blocks and both transformed coefficient matrices. This is
    // not a process-RSS guarantee; the stored AO ERIs are resident input.
    check_preparation_budget(coefficients.nrows(), coefficients.ncols(), budget)?;
    let density = occupations.map(|n| {
        let occupied = coefficients.columns(0, n);
        occupied * occupied.transpose()
    });
    let focks = match token.kind() {
        CancellationKind::Never(never) => {
            fock::spin_resolved(core, eri, &density, &never).unwrap_or_else(|never| match never {})
        }
        CancellationKind::Cancellable(source) => fock::spin_resolved(core, eri, &density, source)?,
    };
    drop(density);
    // ANCHOR: rohf_mbpt2_contraction
    let alpha = semicanonicalize(coefficients, focks.alpha, occupations.alpha, frozen, token)?;
    token.check()?;
    let beta = semicanonicalize(coefficients, focks.beta, occupations.beta, frozen, token)?;
    // Both spin orbital sets remain live through every doubles sector.
    // The checked preparation estimate already bounds these payloads.
    let orbital_bytes =
        ((alpha.coefficients.len() + alpha.energies.len()) * 2 * size_of::<f64>()) as u64;
    let doubles = uhf_correlation_energy_with_memory_cancellable(
        input(&alpha, occupations.alpha, frozen),
        input(&beta, occupations.beta, frozen),
        source,
        budget - orbital_bytes,
        report,
        token,
    )
    .map_err(|error| match error {
        Mp2Error::InsufficientMemory { required, .. } => required
            .checked_add(orbital_bytes)
            .map_or(Mp2Error::SizeOverflow, |required| {
                Mp2Error::InsufficientMemory { required, budget }
            }),
        other => other,
    })?;
    let correlation = doubles + alpha.singles + beta.singles;
    super::ensure_finite_value(correlation, "ROHF-MBPT(2) correlation energy")?;
    Ok(correlation)
    // ANCHOR_END: rohf_mbpt2_contraction
}

/// Budget check for the separate semicanonical preparation phase. Use checked
/// arithmetic before allocation, including on 32-bit WebAssembly.
fn check_preparation_budget(ao: usize, rank: usize, budget: u64) -> Result<(), Mp2Error> {
    if budget == 0 {
        return Err(Mp2Error::InvalidMemoryLimit);
    }
    let elements = |a: usize, b: usize, count: usize| {
        a.checked_mul(b)
            .and_then(|n| n.checked_mul(count))
            .ok_or(Mp2Error::SizeOverflow)
    };
    let required = elements(ao, ao, 8)?
        .checked_add(elements(rank, rank, 12)?)
        .and_then(|n| n.checked_add(elements(ao, rank, 4).ok()?))
        .and_then(|n| n.checked_add(rank.checked_mul(4)?))
        .and_then(|n| n.checked_mul(size_of::<f64>()))
        .filter(|&n| isize::try_from(n).is_ok())
        .ok_or(Mp2Error::SizeOverflow)? as u64;
    if required > budget {
        return Err(Mp2Error::InsufficientMemory { required, budget });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cancellation::CancellationTokenSource;

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn preparation_budget_is_checked_before_allocating() {
        assert!(matches!(
            check_preparation_budget(10, 10, 1),
            Err(Mp2Error::InsufficientMemory { .. })
        ));
        assert!(matches!(
            check_preparation_budget(usize::MAX, usize::MAX, u64::MAX),
            Err(Mp2Error::SizeOverflow)
        ));
        assert!(check_preparation_budget(10, 10, 100_000).is_ok());
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn singles_validate_denominators_and_cancellation() {
        let c = DMatrix::identity(2, 2);
        let uncoupled =
            semicanonicalize(&c, DMatrix::zeros(2, 2), 1, 0, CancellationToken::default()).unwrap();
        assert_eq!(uncoupled.singles, 0.0);
        let fock = DMatrix::from_row_slice(2, 2, &[0.0, 0.1, 0.1, 0.0]);
        assert!(matches!(
            semicanonicalize(&c, fock.clone(), 1, 0, CancellationToken::default()),
            Err(Mp2Error::NearZeroDenominator { .. })
        ));
        let token = CancellationTokenSource::new();
        token.cancel();
        assert!(matches!(
            semicanonicalize(&c, fock, 1, 0, token.token()),
            Err(Mp2Error::Cancelled(_))
        ));
        let fock = DMatrix::from_row_slice(2, 2, &[-1.0, 0.1, 0.1, 1.0]);
        let result = semicanonicalize(&c, fock, 1, 0, CancellationToken::default()).unwrap();
        assert!((result.singles + 0.005).abs() < 1e-14);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn doubles_budget_includes_both_semicanonical_orbital_sets() {
        use crate::eri::CompactEri;

        let n = 32;
        let coefficients = DMatrix::identity(n, n);
        let core = DMatrix::from_diagonal(&DVector::from_fn(n, |i, _| match i {
            0..=6 => -2.0,
            7 => -1.0,
            _ => 1.0,
        }));
        let eri = CompactEri::from_ordered_values_iter(
            n,
            std::iter::repeat_n(0.0, CompactEri::storage_len(n)),
        )
        .unwrap();
        // The largest one-orbital block is alpha-alpha: two live tensors
        // (N³ and 8N²) and staged coefficients N(1 + 8 + 24 + 24).
        let contraction =
            ((n.pow(3) + 8 * n.pow(2) + n * (1 + 8 + 24 + 24)) * size_of::<f64>()) as u64;
        let minimum = contraction + (2 * (n * n + n) * size_of::<f64>()) as u64;
        let run = |budget| {
            energy(
                &coefficients,
                &core,
                (Spin::new(8, 7), 0),
                Source::Stored(&eri),
                budget,
                &mut |_| {},
                CancellationToken::default(),
            )
        };
        assert!(matches!(
            run(minimum - 1),
            Err(Mp2Error::InsufficientMemory { required, budget })
                if required == minimum && budget == minimum - 1
        ));
        assert_eq!(run(minimum).unwrap(), 0.0);
    }
}
