//! High-spin restricted open-shell Hartree–Fock.
use nalgebra::{DMatrix, DVector, SymmetricEigen};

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
    gradient: DMatrix<f64>,
    orbitals: DMatrix<f64>,
    energies: DVector<f64>,
    density: SpinMatrices,
    energy: f64,
    diis: Option<DiisAccelerator>,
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
        let eri = self
            .backend
            .stored_eri()
            .ok_or(Mp2Error::RohfRequiresStoredIntegrals)?;
        let correlation_energy = mp2::rohf::energy(
            &(&self.x * &self.orbitals),
            &self.h,
            (self.occupations, frozen),
            mp2::Source::Stored(eri),
            budget,
            &mut |_| {},
            CancellationToken::default(),
        )?;
        Ok(mp2::Mp2Result {
            correlation_energy,
            electronic_energy: self.energy + correlation_energy,
        })
    }

    pub(crate) fn into_solution_parts(
        self,
    ) -> (
        DMatrix<f64>,
        DVector<f64>,
        Spin<usize>,
        super::fock::FockBackend,
        DMatrix<f64>,
    ) {
        (
            self.x * self.orbitals,
            self.energies,
            self.occupations,
            self.backend,
            self.h,
        )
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
        let start = std::time::Instant::now();
        let controls = self.controls;
        let report = run_iterations_cancellable(self, controls, &mut observer, token)
            .map_err(|error| error.into_hf_error(crate::config::ResolvedHfMethod::Rohf))?;
        self.timings.iterations = start.elapsed();
        self.timings.total = self.timings.setup.total + self.timings.iterations;
        let nuclear = self.molecule.geometry().nucl_repulsion()?;
        let spin = (self.occupations.alpha - self.occupations.beta) as f64 * 0.5;
        let s_squared = spin * (spin + 1.0);
        let kinetic_energy =
            self.density.alpha.dot(&self.kinetic) + self.density.beta.dot(&self.kinetic);
        let nuclear_attraction_energy =
            self.density.alpha.dot(&self.attraction) + self.density.beta.dot(&self.attraction);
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
        let mut order: Vec<_> = (0..eigen.eigenvalues.len()).collect();
        order.sort_by(|&i, &j| eigen.eigenvalues[i].total_cmp(&eigen.eigenvalues[j]));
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
        let fock = self.backend.spin_resolved(&self.h, &density, token)?;
        let alpha_energy = density.alpha.dot(&(&self.h + &fock.alpha));
        let beta_energy = density.beta.dot(&(&self.h + &fock.beta));
        self.energy = alpha_energy.midpoint(beta_energy);
        let coefficients = &self.x * &self.orbitals;
        let alpha = coefficients.transpose() * fock.alpha * &coefficients;
        let beta = coefficients.transpose() * fock.beta * &coefficients;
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
        Ok(ScfStep {
            electronic_energy: self.energy,
            residual_norm: self.gradient.norm(),
            density_matches_orbitals: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{molecules::Units, test_utils};
    use std::num::NonZeroU8;

    fn reference_case(path: &str, charge: i32, diis: bool) -> (Spin<usize>, f64) {
        use crate::{
            calculation::CalculationBuilder,
            config::{HfMethod, MoleculeConfig},
        };
        let geometry = test_utils::load_sample_geometry_in_bohr(path);
        let basis = test_utils::load_minimal_basis_file();
        let molecule = MoleculeConfig {
            units: Units::Bohr,
            charge: charge.into(),
            multiplicity: NonZeroU8::new(2).unwrap().into(),
            ..MoleculeConfig::default()
        };
        let mut config = HfConfig {
            method: HfMethod::Rohf.into(),
            ..HfConfig::default()
        };
        config.diis.enabled = diis;
        let result = CalculationBuilder::new(&geometry, &basis)
            .with_molecule_config(molecule)
            .with_hf(config)
            .prepare()
            .unwrap()
            .run_hf()
            .unwrap()
            .into_converged()
            .unwrap()
            .into_restricted_open_shell()
            .unwrap();
        (
            *result.occupied_orbitals(),
            result.summary().scf.total_energy,
        )
    }

    #[test]
    fn one_electron_matches_pyscf() {
        let (occupations, energy) = reference_case("samples/h2/molecule.xyz", 1, false);
        assert_eq!(occupations, Spin::new(1, 0));
        assert!((energy - (-0.538_205_448_344_553_5)).abs() < 1e-8);
    }

    #[test]
    fn hydroxyl_matches_pyscf_rohf() {
        let (occupations, energy) = reference_case("samples/oh/oh.xyz", 0, true);
        assert_eq!(occupations, Spin::new(5, 4));
        assert!((energy - (-74.361_561_957_932_8)).abs() < 5e-8, "{energy}");
    }
}
