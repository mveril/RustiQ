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
) -> Result<Semicanonical, Mp2Error> {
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
        for a in occupied..n {
            let numerator = coupling[(i, a)].powi(2);
            let denominator = energies[i] - energies[a];
            validate_denominator(denominator)?;
            singles += numerator / denominator;
        }
    }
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
    let eri = match source {
        Source::Stored(eri) => eri,
        #[cfg(feature = "direct-scf")]
        Source::Direct(_) => return Err(Mp2Error::RohfRequiresStoredIntegrals),
    };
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
    let alpha = semicanonicalize(coefficients, focks.alpha, occupations.alpha, frozen)?;
    token.check()?;
    let beta = semicanonicalize(coefficients, focks.beta, occupations.beta, frozen)?;
    let doubles = uhf_correlation_energy_with_memory_cancellable(
        input(&alpha, occupations.alpha, frozen),
        input(&beta, occupations.beta, frozen),
        source,
        budget,
        report,
        token,
    )?;
    let correlation = doubles + alpha.singles + beta.singles;
    super::ensure_finite_value(correlation, "ROHF-MBPT(2) correlation energy")?;
    Ok(correlation)
}
