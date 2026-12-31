//! High-spin restricted open-shell Hartree–Fock.
use nalgebra::{DMatrix, DVector, SymmetricEigen};

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use std::time::Instant;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
use web_time::Instant;

use crate::{cancellation::CancellationToken, config::hf::HfConfig, molecules::Molecule};

use crate::scf::driver::{run_iterations_cancellable, MeanFieldModel, ScfControls, ScfStep};

use crate::scf::iteration::ScfIteration;

use super::{
    density_guess::{DensityGuess, DensityGuessError, OrbitalGuess},
    diis::DiisAccelerator,
    energy_details::ScfEnergyDetails,
    fock::FockBackend,
    numerical_error::NumericalError,
    orthogonalization::OrthogonalizationInfo,
    reference::RestrictedOpenShell,
    result::{ScfOutcome, ScfResult, ScfTimings, SpinDiagnostics},
    setup::PreparedScfSetup,
    spin::{Spin, SpinMatrices},
    uhf::alpha_beta_occupied_orbitals,
};

pub(crate) struct Model<'a> {
    controls: ScfControls,
    initial: Option<DMatrix<f64>>,
    molecule: &'a Molecule,
    orthogonalization: OrthogonalizationInfo,
    timings: ScfTimings,
    kinetic: DMatrix<f64>,
    attraction: DMatrix<f64>,
    pub(crate) occupations: Spin<usize>,
    x: DMatrix<f64>,
    h: DMatrix<f64>,
    backend: FockBackend,
    effective: DMatrix<f64>,
    alpha_fock: Option<DMatrix<f64>>,
    direct_beta_fock: Option<DMatrix<f64>>,
    gradient: DMatrix<f64>,
    orbitals: DMatrix<f64>,
    energies: DVector<f64>,
    density: SpinMatrices,
    energy: f64,
    diis: Option<DiisAccelerator>,
}

pub(crate) struct SolutionParts {
    pub(crate) coefficients: DMatrix<f64>,
    pub(crate) energies: DVector<f64>,
    pub(crate) occupations: Spin<usize>,
    pub(crate) backend: FockBackend,
    pub(crate) core: DMatrix<f64>,
    pub(crate) direct_spin_focks: Option<SpinMatrices>,
}

impl<'a> Model<'a> {
    pub(crate) fn new(
        prepared: PreparedScfSetup<'a>,
        config: &HfConfig,
    ) -> Result<Self, DensityGuessError> {
        let parts = prepared.into_parts();
        let x = parts.orthogonalizer;
        let kinetic = parts.integrals.kinetic;
        let attraction = parts.integrals.nuclear_attraction;
        let h = &kinetic + &attraction;
        let effective = x.transpose() * &h * &x;
        let rank = x.ncols();
        let n = x.nrows();
        let guess = <_ as DensityGuess<RestrictedOpenShell>>::build_orbital_guess(
            &config.guess.value,
            &h,
            parts.basis,
        )?;
        let initial = match guess {
            OrbitalGuess::FockLike(operator) => Some(x.transpose() * operator * &x),
            OrbitalGuess::Zero => None,
        };
        Ok(Self {
            initial,
            controls: ScfControls {
                max_iterations: config.max_iterations.get(),
                convergence_threshold: config.convergence_threshold.into_inner(),
            },
            molecule: parts.molecule,
            orthogonalization: parts.orthogonalization,
            timings: ScfTimings {
                setup: parts.timings,
                ..ScfTimings::default()
            },
            kinetic,
            attraction,
            occupations: alpha_beta_occupied_orbitals(parts.molecule),
            x,
            h,
            backend: parts.fock_backend,
            effective,
            alpha_fock: None,
            direct_beta_fock: None,
            gradient: DMatrix::zeros(rank, rank),
            orbitals: DMatrix::identity(rank, rank),
            energies: DVector::zeros(rank),
            density: Spin::duplicate(DMatrix::zeros(n, n)),
            energy: 0.0,
            diis: config
                .diis
                .enabled
                .then(|| DiisAccelerator::new(config.diis.max_history.value)),
        })
    }

    pub(crate) fn mp2(
        &self,
        frozen: usize,
        budget: u64,
    ) -> Result<crate::mp2::Mp2Result, crate::mp2::Mp2Error> {
        use crate::mp2::{self, Mp2Error};
        let eri = self.backend.stored_eri().ok_or(Mp2Error::MissingAoEri)?;
        let correlation_energy = mp2::rohf::stored_energy(
            &(&self.x * &self.orbitals),
            &self.h,
            (self.occupations, frozen),
            eri,
            budget,
            &mut |_| {},
            CancellationToken::default(),
        )?;
        Ok(mp2::Mp2Result {
            correlation_energy,
            electronic_energy: self.energy + correlation_energy,
        })
    }

    pub(crate) fn into_solution_parts(self) -> SolutionParts {
        let coefficients = &self.x * &self.orbitals;
        // Final canonicalization may rotate the orbitals without replacing
        // the accepted Fock. Project into the actual output orbital order.
        let direct_spin_focks = self.direct_beta_fock.map(|beta| {
            let alpha = self
                .alpha_fock
                .as_ref()
                .expect("a beta Fock has a matching alpha Fock");
            Spin::new(
                self.orbitals.transpose() * alpha * &self.orbitals,
                coefficients.transpose() * beta * &coefficients,
            )
        });
        SolutionParts {
            coefficients,
            energies: self.energies,
            occupations: self.occupations,
            backend: self.backend,
            core: self.h,
            direct_spin_focks,
        }
    }

    #[allow(
        clippy::cast_precision_loss,
        reason = "The basis size bounds both spin populations"
    )]
    pub(crate) fn run(
        &mut self,
        mut observer: impl FnMut(&ScfIteration),
        token: CancellationToken<'_>,
    ) -> Result<ScfOutcome, NumericalError> {
        let start = Instant::now();
        let controls = self.controls;
        let report = run_iterations_cancellable(self, controls, &mut observer, token)
            .map_err(|error| error.into_hf_error(crate::config::ResolvedHfMethod::Rohf))?;
        self.timings.iterations = start.elapsed();
        let details_start = Instant::now();
        let nuclear = self.molecule.geometry().nucl_repulsion()?;
        let spin = (self.occupations.alpha - self.occupations.beta) as f64 * 0.5;
        let s_squared = spin * (spin + 1.0);
        let kinetic_energy =
            self.density.alpha.dot(&self.kinetic) + self.density.beta.dot(&self.kinetic);
        let nuclear_attraction_energy =
            self.density.alpha.dot(&self.attraction) + self.density.beta.dot(&self.attraction);
        self.timings.final_energy_details = details_start.elapsed();
        self.timings.total = self.timings.setup.total + start.elapsed();
        Ok(ScfOutcome::from_termination(
            report.termination,
            ScfResult {
                iterations: report.iterations,
                electronic_energy: self.energy,
                nuclear_repulsion_energy: nuclear,
                total_energy: self.energy + nuclear,
                delta_energy: report.delta_energy,
                residual_norm: self.gradient.norm(),
                spin: Some(SpinDiagnostics {
                    s_squared,
                    ideal_s_squared: s_squared,
                    spin_contamination: 0.0,
                }),
                energy_details: ScfEnergyDetails {
                    kinetic_energy,
                    nuclear_attraction_energy,
                    electron_repulsion_energy: self.energy
                        - kinetic_energy
                        - nuclear_attraction_energy,
                },
                orthogonalization: self.orthogonalization,
                timings: self.timings.clone(),
            },
        ))
    }

    fn diagonalize(&mut self, operator: DMatrix<f64>) -> Result<SpinMatrices, NumericalError> {
        if !operator.iter().all(|value| value.is_finite()) {
            return Err(NumericalError::NonFiniteValues {
                values: "ROHF effective Fock",
            });
        }
        let eigen = SymmetricEigen::new(operator);
        super::numerical_error::ensure_finite_values(&eigen.eigenvalues, "ROHF orbital energies")?;
        let alpha_energies = self.alpha_fock.as_ref().map(|fock| {
            let product = fock * &eigen.eigenvectors;
            DVector::from_iterator(
                eigen.eigenvalues.len(),
                eigen
                    .eigenvectors
                    .column_iter()
                    .zip(product.column_iter())
                    .map(|(orbital, applied)| orbital.dot(&applied)),
            )
        });
        if let Some(energies) = &alpha_energies {
            super::numerical_error::ensure_finite_values(energies, "ROHF alpha orbital energies")?;
        }
        let order = occupation_order(
            &eigen.eigenvalues,
            alpha_energies.as_ref(),
            self.occupations,
        );
        self.orbitals = eigen.eigenvectors.select_columns(&order);
        self.energies =
            DVector::from_iterator(order.len(), order.iter().map(|&i| eigen.eigenvalues[i]));
        let coefficients = &self.x * &self.orbitals;
        Ok(self.occupations.map(|n| {
            let occupied = coefficients.columns(0, n);
            occupied * occupied.transpose()
        }))
    }
}

/// Rank closed orbitals by effective energy and select the open orbitals
/// from the remainder by physical alpha energy (Roothaan/PySCF convention).
/// Keep the returned closed/open/virtual blocks contiguous, each in effective
/// energy order. At startup the effective spectrum is the only one available.
fn occupation_order(
    effective: &DVector<f64>,
    alpha: Option<&DVector<f64>>,
    occupations: Spin<usize>,
) -> Vec<usize> {
    let mut order: Vec<_> = (0..effective.len()).collect();
    order.sort_by(|&i, &j| effective[i].total_cmp(&effective[j]));
    if let Some(alpha) = alpha {
        let remaining = &mut order[occupations.beta..];
        remaining.sort_by(|&i, &j| {
            alpha[i]
                .total_cmp(&alpha[j])
                .then_with(|| effective[i].total_cmp(&effective[j]))
        });
        order[occupations.beta..occupations.alpha]
            .sort_by(|&i, &j| effective[i].total_cmp(&effective[j]));
        order[occupations.alpha..].sort_by(|&i, &j| effective[i].total_cmp(&effective[j]));
    }
    order
}

impl MeanFieldModel for Model<'_> {
    type Density = SpinMatrices;
    type Error = NumericalError;

    fn initialize_operator(&mut self, token: CancellationToken<'_>) -> Result<(), Self::Error> {
        if let Some(initial) = self.initial.take() {
            let density = self.diagonalize(initial)?;
            self.accept_density(density, token)?;
        }
        Ok(())
    }

    fn step(&mut self, token: CancellationToken<'_>) -> Result<ScfStep, Self::Error> {
        token.check()?;
        let operator = self
            .diis
            .as_mut()
            .and_then(|diis| diis.extrapolate_with_error(&self.effective, self.gradient.clone()))
            .unwrap_or_else(|| self.effective.clone());
        let density = self.diagonalize(operator)?;
        self.accept_density(density, token)
    }

    fn canonical_density(
        &mut self,
        token: CancellationToken<'_>,
    ) -> Result<Self::Density, Self::Error> {
        token.check()?;
        self.diagonalize(self.effective.clone())
    }

    fn density_change(&self, candidate: &Self::Density) -> f64 {
        (&candidate.alpha - &self.density.alpha)
            .norm()
            .hypot((&candidate.beta - &self.density.beta).norm())
    }

    fn accept_density(
        &mut self,
        density: Self::Density,
        token: CancellationToken<'_>,
    ) -> Result<ScfStep, Self::Error> {
        self.direct_beta_fock = None;
        let fock = self.backend.spin_resolved(&self.h, &density, token)?;
        let alpha_energy = density.alpha.dot(&(&self.h + &fock.alpha));
        let beta_energy = density.beta.dot(&(&self.h + &fock.beta));
        self.energy = alpha_energy.midpoint(beta_energy);
        let coefficients = &self.x * &self.orbitals;
        let alpha_fock = self.x.transpose() * fock.alpha * &self.x;
        let alpha = self.orbitals.transpose() * &alpha_fock * &self.orbitals;
        let beta = coefficients.transpose() * &fock.beta * &coefficients;
        self.alpha_fock = Some(alpha_fock);
        let occupation = |i| {
            if i < self.occupations.beta {
                2.0
            } else if i < self.occupations.alpha {
                1.0
            } else {
                0.0
            }
        };
        let rank = alpha.nrows();
        let effective = DMatrix::from_fn(rank, rank, |i, j| match occupation(i) + occupation(j) {
            3.0 => beta[(i, j)],
            1.0 => alpha[(i, j)],
            _ => alpha[(i, j)].midpoint(beta[(i, j)]),
        });
        // The occupation difference supplies the factor of two for closed–virtual
        // rotations, where both spin channels contribute to stationarity.
        let gradient = DMatrix::from_fn(rank, rank, |i, j| {
            (occupation(i) - occupation(j)) * effective[(i, j)]
        });
        self.gradient = &self.orbitals * gradient * self.orbitals.transpose();
        self.effective = &self.orbitals * effective * self.orbitals.transpose();
        self.density = density;
        if self.backend.integral_backend() == crate::config::ResolvedIntegralBackend::Direct {
            // A portable conventional snapshot cannot reproduce the original
            // shell screening. Hold the physical beta Fock beside the alpha
            // Fock until both can be projected into the final MO order.
            self.direct_beta_fock = Some(fock.beta);
        }
        Ok(ScfStep {
            electronic_energy: self.energy,
            residual_norm: self.gradient.norm(),
            density_matches_orbitals: true,
        })
    }
}

#[cfg(test)]
mod tests;
