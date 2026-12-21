#[cfg(test)]
use mendeleev::Element;
use rayon::prelude::*;
// src/scf_calculation.rs

use std::time::Instant;

use crate::{
    cancellation::CancellationToken,
    config::{validated::DiisSize, DiisConfig},
    eri::{CompactEri, EriError},
    hf::numerical_error::{ensure_finite_values, NumericalError},
};
use nalgebra::{DMatrix, DVector};

use crate::basis::gaussian::basis::Basis;
use crate::molecules::Molecule;

use super::orthogonalization::{ensure_sufficient_rank, OrthogonalizationInfo};
use super::{
    density_guess::{mo_coefficients_from_fock_like_matrix, DensityGuess, OrbitalGuess},
    diis::DiisAccelerator,
    scf_driver::{run_iterations_cancellable, MeanFieldModel, ScfControls, ScfStep},
    scf_energy_details::ScfEnergyDetails,
    scf_iteration::ScfIteration,
    scf_result::{ScfOutcome, ScfResult, ScfTimings},
    scf_setup::{
        prepare_scf_setup, PreparedScfParts, PreparedScfSetup, ScfPreparationError, ScfSetupStep,
    },
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ScfSetupError<E>
where
    E: std::error::Error + 'static,
{
    #[error(transparent)]
    DensityGuess(E),
    #[error(transparent)]
    Numerical(#[from] NumericalError),
    #[error(transparent)]
    ElectronRepulsion(#[from] EriError),
}

/// Structure for an SCF calculation.
pub struct ScfCalculation<'a> {
    molecule: &'a Molecule,
    basis: &'a Basis,
    controls: ScfControls,
    /// Current SCF energy.
    pub(crate) energy: f64,
    /// Molecular Orbital coefficients (matrix).
    pub(crate) mo_coefficients: DMatrix<f64>,
    /// Canonical orbital energies corresponding to the current MO coefficients.
    pub(crate) orbital_energies: DVector<f64>,
    /// Current electron density matrix.
    pub(crate) density_matrix: DMatrix<f64>,
    /// False only for the Zero startup sentinel; orbital updates establish N.
    density_has_required_population: bool,
    /// Fock matrix.
    pub(crate) fock_matrix: DMatrix<f64>,
    /// Current SCF residual norm from F(P) P S - S P F(P).
    pub(crate) residual_norm: f64,
    diis: Option<DiisAccelerator>,
    fock_backend: super::fock::FockBackend,
    /// One-electron integrals - Hcore (kinetic + nuclear potential integrals combined).
    pub(crate) h_core: DMatrix<f64>,
    /// Kinetic energy matrix (T).
    pub(crate) t_matrix: DMatrix<f64>,
    /// Nuclear attraction energy matrix (V).
    pub(crate) v_matrix: DMatrix<f64>,
    /// Overlap matrix (S).
    overlap_matrix: DMatrix<f64>,
    /// AO-to-orthonormal-space transformation.
    orthogonalizer: DMatrix<f64>,
    orthogonalization: OrthogonalizationInfo,
    /// Number of occupied orbitals (related to the number of electrons / 2 for closed-shell systems).
    pub(crate) occupied_orbitals: usize,
    timings: ScfTimings,
}

impl<'a> ScfCalculation<'a> {
    /// Creates a new `ScfCalculation` instance.
    #[allow(
        dead_code,
        reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
    )]
    pub fn new<G>(
        molecule: &'a Molecule,
        basis: &'a Basis,
        max_iterations: usize,
        convergence_threshold: f64,
        linear_dependency_threshold: f64,
        density_guess_builder: G,
    ) -> Result<Self, ScfSetupError<G::Error>>
    where
        G: DensityGuess,
        G::Error: 'static,
    {
        Self::new_with_progress(
            molecule,
            basis,
            max_iterations,
            convergence_threshold,
            linear_dependency_threshold,
            density_guess_builder,
            |_| {},
        )
    }

    pub fn new_with_progress<G, F>(
        molecule: &'a Molecule,
        basis: &'a Basis,
        max_iterations: usize,
        convergence_threshold: f64,
        linear_dependency_threshold: f64,
        density_guess_builder: G,
        mut progress: F,
    ) -> Result<Self, ScfSetupError<G::Error>>
    where
        G: DensityGuess,
        G::Error: 'static,
        F: FnMut(ScfSetupStep),
    {
        let prepared = prepare_scf_setup(
            molecule,
            basis,
            molecule.occupied_orbitals(),
            linear_dependency_threshold,
            &mut progress,
        )
        .map_err(|error| match error {
            ScfPreparationError::ElectronRepulsion(error) => {
                ScfSetupError::ElectronRepulsion(error)
            }
            ScfPreparationError::Numerical(error) => ScfSetupError::Numerical(error),
        })?;
        Self::new_with_prepared(
            ScfControls {
                max_iterations,
                convergence_threshold,
            },
            density_guess_builder,
            prepared,
            progress,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "Scientific setup requires these distinct inputs; keeping the existing interface avoids a broader refactor"
    )]
    #[allow(
        clippy::needless_pass_by_value,
        reason = "All density-guess strategies share an owned setup interface"
    )]
    pub(crate) fn new_with_prepared<G, F>(
        controls: ScfControls,
        density_guess_builder: G,
        prepared: PreparedScfSetup<'a>,
        mut progress: F,
    ) -> Result<Self, ScfSetupError<G::Error>>
    where
        G: DensityGuess,
        G::Error: 'static,
        F: FnMut(ScfSetupStep),
    {
        let setup_start = Instant::now();
        let PreparedScfParts {
            molecule,
            basis,
            integrals,
            fock_backend,
            orthogonalizer,
            orthogonalization,
            mut timings,
        } = prepared.into_parts();
        let super::integrals::ScfIntegrals {
            overlap: overlap_matrix,
            kinetic: t_matrix,
            nuclear_attraction: v_matrix,
        } = integrals;
        let h_core = &t_matrix + &v_matrix;
        let occupied_orbitals = molecule.occupied_orbitals();
        ensure_sufficient_rank(orthogonalization, occupied_orbitals)?;

        // Initialize density matrix using a density guess builder
        progress(ScfSetupStep::InitialDensityGuess);
        let step_start = Instant::now();
        let orbital_guess = density_guess_builder
            .build_orbital_guess(&h_core, basis)
            .map_err(ScfSetupError::DensityGuess)?;
        let density_has_required_population = !matches!(&orbital_guess, OrbitalGuess::Zero);
        let (density_matrix, mo_coefficients, orbital_energies) = match orbital_guess {
            OrbitalGuess::FockLike(fock_like) => {
                let mo_coefficients =
                    mo_coefficients_from_fock_like_matrix(&fock_like, &orthogonalizer)?;
                let density_matrix =
                    Self::density_from_mo_coefficients(&mo_coefficients, occupied_orbitals);
                let orbital_energies = DVector::zeros(mo_coefficients.ncols());
                (density_matrix, mo_coefficients, orbital_energies)
            }
            OrbitalGuess::Zero => (
                DMatrix::zeros(basis.nbasis(), basis.nbasis()),
                DMatrix::zeros(basis.nbasis(), orthogonalizer.ncols()),
                DVector::zeros(orthogonalizer.ncols()),
            ),
        };
        timings.density_guess = step_start.elapsed();

        // Initial Fock matrix
        let fock_matrix = h_core.clone(); // F = H_core initially
        timings.total += setup_start.elapsed();

        Ok(Self {
            molecule,
            basis,
            controls,
            energy: 0.0,
            mo_coefficients,
            orbital_energies,
            density_matrix,
            density_has_required_population,
            fock_matrix,
            residual_norm: f64::INFINITY,
            diis: None,
            fock_backend,
            h_core,
            t_matrix,
            v_matrix,
            overlap_matrix,
            orthogonalizer,
            orthogonalization,
            occupied_orbitals,
            timings: ScfTimings {
                setup: timings,
                ..ScfTimings::default()
            },
        })
    }

    pub fn enable_diis(&mut self, diis_size: DiisSize) {
        self.diis = Some(DiisAccelerator::new(diis_size));
    }

    pub(crate) fn configure_diis(&mut self, config: &DiisConfig) {
        self.diis = config
            .enabled
            .then(|| DiisAccelerator::new(config.max_history.value));
    }

    fn sort_orbitals(
        mo_coefficients: &DMatrix<f64>,
        orbital_energies: &DVector<f64>,
    ) -> Result<(DMatrix<f64>, DVector<f64>), NumericalError> {
        ensure_finite_values(orbital_energies, "orbital energies")?;
        let mut order: Vec<usize> = (0..orbital_energies.len()).collect();
        order.sort_by(|&a, &b| orbital_energies[a].total_cmp(&orbital_energies[b]));

        let sorted_vectors = mo_coefficients.select_columns(&order);
        let sorted_energies =
            DVector::from_iterator(order.len(), order.iter().map(|&i| orbital_energies[i]));

        Ok((sorted_vectors, sorted_energies))
    }

    /// Execute the SCF calculation loop
    #[allow(
        dead_code,
        reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
    )]
    pub fn run(&mut self) -> Result<ScfOutcome, NumericalError> {
        self.run_with_iterations(|_| {})
    }

    pub fn run_with_iterations<O>(&mut self, mut observer: O) -> Result<ScfOutcome, NumericalError>
    where
        O: FnMut(&ScfIteration),
    {
        self.run_with_iterations_cancellable(&mut observer, CancellationToken::default())
    }

    pub(crate) fn run_with_iterations_cancellable<O>(
        &mut self,
        mut observer: O,
        token: CancellationToken<'_>,
    ) -> Result<ScfOutcome, NumericalError>
    where
        O: FnMut(&ScfIteration),
    {
        let run_start = Instant::now();
        let iterations_start = Instant::now();
        let report = run_iterations_cancellable(self, self.controls, &mut observer, token)
            .map_err(|error| error.into_hf_error(crate::config::ResolvedHfMethod::Rhf))?;
        self.timings.iterations = iterations_start.elapsed();

        // Calculate final energy including nuclear repulsion
        let nuclear_repulsion = self.molecule.geometry().nucl_repulsion()?;
        let total_energy = self.energy + nuclear_repulsion;
        let final_energy_details_start = Instant::now();
        let energy_details = self.calculate_energy_details();
        self.timings.final_energy_details = final_energy_details_start.elapsed();
        self.timings.total = run_start.elapsed() + self.timings.setup.total;

        Ok(report.termination.with_result(ScfResult {
            iterations: report.iterations,
            electronic_energy: self.energy,
            nuclear_repulsion_energy: nuclear_repulsion,
            total_energy,
            delta_energy: report.delta_energy,
            residual_norm: self.residual_norm,
            spin: None,
            energy_details,
            orthogonalization: self.orthogonalization,
            timings: self.timings.clone(),
        }))
    }

    fn update_fock_matrix(&mut self) {
        self.fock_matrix = self
            .fock_backend
            .restricted(
                &self.h_core,
                &self.density_matrix,
                CancellationToken::default(),
            )
            .expect("test Fock construction succeeds");
    }

    fn apply_optimal_damping(
        &mut self,
        previous_density: &DMatrix<f64>,
        previous_fock: &DMatrix<f64>,
    ) -> Result<f64, NumericalError> {
        let fraction = super::damping::damping_fraction([super::damping::DensitySegment {
            previous_density,
            density: &self.density_matrix,
            previous_fock,
            fock: &self.fock_matrix,
        }])?;
        if fraction == 0.0 {
            self.density_matrix = previous_density.clone();
            self.fock_matrix = previous_fock.clone();
        } else if fraction < 1.0 {
            self.density_matrix =
                previous_density + (&self.density_matrix - previous_density) * fraction;
            self.fock_matrix = previous_fock + (&self.fock_matrix - previous_fock) * fraction;
        }
        self.residual_norm = Self::scf_residual_norm(
            &self.fock_matrix,
            &self.density_matrix,
            &self.overlap_matrix,
        );
        self.update_total_energy_from_current_fock();
        Ok(fraction)
    }

    /// Returns whether a genuine extrapolation replaced the physical Fock.
    fn apply_diis_if_enabled(&mut self) -> bool {
        if let Some(diis) = &mut self.diis {
            if let Some(fock_matrix) = diis.extrapolate(
                &self.fock_matrix,
                &self.density_matrix,
                &self.overlap_matrix,
            ) {
                self.fock_matrix = fock_matrix;
                return true;
            }
        }
        false
    }

    fn solve_roothaan_hall_equation(&mut self) -> Result<(), NumericalError> {
        let (mo_coefficients, orbital_energies) = self.solve_roothaan_hall()?;
        self.mo_coefficients = mo_coefficients;
        self.orbital_energies = orbital_energies;
        Ok(())
    }

    #[cfg(test)]
    fn canonicalize_final_fock<O: FnMut(&ScfIteration)>(
        &mut self,
        delta_energy: f64,
        iterations: &mut usize,
        observer: &mut O,
    ) -> Result<f64, NumericalError> {
        let step = self.metrics(true);
        super::scf_driver::canonicalize(
            self,
            self.controls,
            step,
            delta_energy,
            iterations,
            observer,
            CancellationToken::default(),
        )
        .map_err(|error| error.into_hf_error(crate::config::ResolvedHfMethod::Rhf))
    }

    fn update_density_matrix(&mut self) {
        self.density_matrix = self.calculate_density_matrix();
        self.density_has_required_population = true;
    }

    fn update_total_energy_from_current_fock(&mut self) {
        self.energy = self.calculate_total_energy_from_current_fock();
    }

    fn update_residual_norm_and_next_fock(&mut self) {
        self.update_residual_norm_and_next_fock_cancellable(CancellationToken::default())
            .expect("test Fock construction succeeds");
    }

    fn update_residual_norm_and_next_fock_cancellable(
        &mut self,
        token: CancellationToken<'_>,
    ) -> Result<(), NumericalError> {
        let next = self
            .fock_backend
            .restricted(&self.h_core, &self.density_matrix, token)?;
        self.residual_norm =
            Self::scf_residual_norm(&next, &self.density_matrix, &self.overlap_matrix);
        self.fock_matrix = next;
        Ok(())
    }

    #[cfg(test)]
    fn build_fock_matrix(
        backend: &mut super::fock::FockBackend,
        core: &DMatrix<f64>,
        density: &DMatrix<f64>,
    ) -> DMatrix<f64> {
        backend
            .restricted(core, density, CancellationToken::default())
            .expect("test Fock construction succeeds")
    }

    /// Reports the actual integral backend independently of retained data.
    pub(crate) fn integral_backend(&self) -> crate::config::ResolvedIntegralBackend {
        self.fock_backend.integral_backend()
    }

    /// Transfers the orbital data and any retained integrals without cloning.
    pub(crate) fn into_solution_parts(
        self,
    ) -> (DMatrix<f64>, DVector<f64>, usize, Option<CompactEri>) {
        (
            self.mo_coefficients,
            self.orbital_energies,
            self.occupied_orbitals,
            self.fock_backend.into_stored_eri(),
        )
    }

    /// Borrows the stored AO integrals without generating a tensor.
    #[must_use]
    pub(crate) fn ao_eri(&self) -> Option<&CompactEri> {
        self.fock_backend.stored_eri()
    }

    fn solve_roothaan_hall(&self) -> Result<(DMatrix<f64>, DVector<f64>), NumericalError> {
        let fock_preconditioned =
            &self.orthogonalizer.transpose() * &self.fock_matrix * &self.orthogonalizer;
        let eig = fock_preconditioned.symmetric_eigen();
        let mo_coefficients = &self.orthogonalizer * eig.eigenvectors;
        Self::sort_orbitals(&mo_coefficients, &eig.eigenvalues)
    }

    fn calculate_density_matrix(&self) -> DMatrix<f64> {
        Self::density_from_mo_coefficients(&self.mo_coefficients, self.occupied_orbitals)
    }

    fn density_from_mo_coefficients(
        mo_coefficients: &DMatrix<f64>,
        occupied_orbitals: usize,
    ) -> DMatrix<f64> {
        let c_occ = mo_coefficients.columns(0, occupied_orbitals);
        2.0 * c_occ * c_occ.transpose()
    }

    fn calculate_total_energy_from_current_fock(&self) -> f64 {
        0.5 * self.density_matrix.dot(&(&self.h_core + &self.fock_matrix))
    }

    fn calculate_energy_details(&self) -> ScfEnergyDetails {
        let (kinetic_energy, nuclear_attraction_energy) = rayon::join(
            || self.calculate_kinetic_energy(),
            || self.calculate_nuclear_attraction_energy(),
        );
        let electron_repulsion_energy = self.energy - kinetic_energy - nuclear_attraction_energy;

        ScfEnergyDetails {
            kinetic_energy,
            nuclear_attraction_energy,
            electron_repulsion_energy,
        }
    }

    fn scf_residual_norm(
        fock_matrix: &DMatrix<f64>,
        density_matrix: &DMatrix<f64>,
        overlap_matrix: &DMatrix<f64>,
    ) -> f64 {
        DiisAccelerator::error_matrix(fock_matrix, density_matrix, overlap_matrix)
            .as_slice()
            .par_iter()
            .map(|value| value.powi(2))
            .sum::<f64>()
            .sqrt()
    }

    fn calculate_kinetic_energy(&self) -> f64 {
        self.density_matrix.dot(&self.t_matrix)
    }

    fn calculate_nuclear_attraction_energy(&self) -> f64 {
        self.density_matrix.dot(&self.v_matrix)
    }
}

impl ScfCalculation<'_> {
    fn metrics(&self, density_matches_orbitals: bool) -> ScfStep {
        ScfStep {
            electronic_energy: self.energy,
            residual_norm: self.residual_norm,
            density_matches_orbitals,
        }
    }
}

impl MeanFieldModel for ScfCalculation<'_> {
    type Error = NumericalError;

    fn initialize_operator(&mut self, token: CancellationToken<'_>) -> Result<(), Self::Error> {
        self.fock_matrix =
            self.fock_backend
                .restricted(&self.h_core, &self.density_matrix, token)?;
        Ok(())
    }

    fn step(&mut self, token: CancellationToken<'_>) -> Result<ScfStep, NumericalError> {
        // ODA also stabilizes uphill ordinary SCF steps when DIIS has no
        // usable extrapolation. Never mix the Zero sentinel with N electrons.
        let previous_state = self
            .diis
            .as_ref()
            .filter(|_| self.density_has_required_population)
            .map(|_| {
                (
                    self.density_matrix.clone(),
                    self.fock_matrix.clone(),
                    self.calculate_total_energy_from_current_fock(),
                )
            });
        let diis_extrapolated = self.apply_diis_if_enabled();

        // b. Solve Roothaan-Hall equation and update MO coefficients
        token.check()?;
        self.solve_roothaan_hall_equation()?;

        // c. Update density matrix
        self.update_density_matrix();

        // d. Build F(P) for the new density and calculate total energy
        self.update_residual_norm_and_next_fock_cancellable(token)?;

        self.update_total_energy_from_current_fock();
        let mut density_matches_orbitals = true;
        if let Some((previous_density, previous_fock, previous_energy)) = previous_state {
            let roundoff = 64.0 * f64::EPSILON * previous_energy.abs().max(1.0);
            if self.energy > previous_energy + roundoff {
                // Charge sloshing can raise even an ordinary step's energy.
                // For DIIS, first recover the physical-Fock candidate;
                // otherwise that candidate is already available.
                self.diis
                    .as_mut()
                    .expect("DIIS is enabled during energy safeguarding")
                    .clear();
                if diis_extrapolated {
                    self.fock_matrix = previous_fock.clone();
                    token.check()?;
                    self.solve_roothaan_hall_equation()?;
                    self.update_density_matrix();
                    self.update_residual_norm_and_next_fock_cancellable(token)?;
                }
                let fraction = self.apply_optimal_damping(&previous_density, &previous_fock)?;
                #[allow(
                    clippy::float_cmp,
                    reason = "Exactly one marks the undamped endpoint, not approximate numerical convergence"
                )]
                {
                    density_matches_orbitals = fraction == 1.0;
                }
            }
        }
        Ok(self.metrics(density_matches_orbitals))
    }

    type Density = DMatrix<f64>;

    fn canonical_density(
        &mut self,
        token: CancellationToken<'_>,
    ) -> Result<Self::Density, NumericalError> {
        token.check()?;
        self.solve_roothaan_hall_equation()?;
        Ok(self.calculate_density_matrix())
    }

    fn density_change(&self, candidate: &Self::Density) -> f64 {
        (candidate - &self.density_matrix).norm()
    }

    fn accept_density(
        &mut self,
        density: Self::Density,
        token: CancellationToken<'_>,
    ) -> Result<ScfStep, NumericalError> {
        self.density_matrix = density;
        self.update_residual_norm_and_next_fock_cancellable(token)?;
        self.update_total_energy_from_current_fock();
        Ok(self.metrics(true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::basis::gaussian;
    use crate::eri::electron_repulsion_ints;
    use crate::hf::density_guess::core_hamiltonian::CoreHamiltonian;
    use crate::hf::orthogonalization::orthogonalizer;
    use crate::molecules::Atom;
    use crate::molecules::Geometry;
    use crate::test_utils;
    use approx::assert_abs_diff_eq;
    use nalgebra::point;
    use std::convert::Infallible;

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn sort_orbitals_reorders_columns_and_energies_together() {
        let coefficients = DMatrix::from_row_slice(2, 3, &[10.0, 20.0, 30.0, 40.0, 50.0, 60.0]);
        let energies = DVector::from_vec(vec![2.0, -1.0, 1.0]);

        let (sorted_coefficients, sorted_energies) =
            ScfCalculation::sort_orbitals(&coefficients, &energies).unwrap();

        assert_eq!(
            sorted_coefficients,
            DMatrix::from_row_slice(2, 3, &[20.0, 30.0, 10.0, 50.0, 60.0, 40.0])
        );
        assert_eq!(sorted_energies, DVector::from_vec(vec![-1.0, 1.0, 2.0]));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_optimal_damping_minimizes_quadratic_on_segment() {
        for (slope, curvature, expected) in [
            (-2.0, 4.0, 0.25),
            (-4.0, 1.0, 1.0),
            (2.0, 1.0, 0.0),
            (0.0, 1.0, 0.0),
            (-2.0, 1.0, 1.0),
            (-1.0, 0.0, 1.0),
            (1.0, 0.0, 0.0),
            (1.0, -2.0, 1.0),
            (3.0, -2.0, 0.0),
        ] {
            let fraction = super::super::damping::optimal_damping_fraction(slope, curvature);
            assert_abs_diff_eq!(fraction, expected, epsilon = 1e-15);
            let energy = slope * fraction + curvature * fraction * fraction;
            for index in 0..=100 {
                let trial = f64::from(index) / 100.0;
                assert!(energy <= slope * trial + curvature * trial * trial + 1e-14);
            }
        }
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures and SCF runtime (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn damping_reference_rhf_ordinary_uphill_step_is_damped_without_diis_extrapolation() {
        let (molecule, basis, coefficients) = test_utils::stretched_h2_rotated_orbitals();
        let mut scf = test_utils::new_one_electron_scf(&molecule, &basis, 1, 1e-10);
        scf.mo_coefficients = coefficients;
        scf.update_density_matrix();
        scf.update_fock_matrix();
        let old_density = scf.density_matrix.clone();
        let old_energy = scf.calculate_total_energy_from_current_fock();
        scf.solve_roothaan_hall_equation().unwrap();
        scf.update_density_matrix();
        scf.update_residual_norm_and_next_fock();
        let candidate = scf.density_matrix.clone();
        let candidate_energy = scf.calculate_total_energy_from_current_fock();
        assert!(candidate_energy > old_energy + 0.05);
        scf.density_matrix = old_density.clone();
        scf.enable_diis(DiisSize::try_new(6).unwrap());
        let result = scf.run().unwrap();
        assert!(matches!(result, ScfOutcome::Unconverged(_)));
        assert_abs_diff_eq!(scf.energy, -0.735_533_659_273_390, epsilon = 1e-10);
        assert_abs_diff_eq!(
            (&scf.density_matrix * &scf.overlap_matrix).trace(),
            2.0,
            epsilon = 1e-12
        );
        assert_abs_diff_eq!(
            scf.fock_matrix,
            ScfCalculation::build_fock_matrix(
                &mut scf.fock_backend,
                &scf.h_core,
                &scf.density_matrix
            ),
            epsilon = 1e-12
        );
        assert_abs_diff_eq!(
            scf.residual_norm,
            ScfCalculation::scf_residual_norm(
                &scf.fock_matrix,
                &scf.density_matrix,
                &scf.overlap_matrix
            ),
            epsilon = 1e-12
        );
        let step = &candidate - &old_density;
        let fraction = (&scf.density_matrix - &old_density).dot(&step) / step.norm_squared();
        assert_abs_diff_eq!(fraction, 0.445_402_193_469_286, epsilon = 1e-10);
        test_utils::write_damping_reference(
            "h2-rhf-ordinary",
            &serde_json::json!({
            "system": "h2", "method": "rhf", "nao": 2,
            "previous": [old_density.as_slice()], "candidate": [candidate.as_slice()],
            "density": [scf.density_matrix.as_slice()], "fock": [scf.fock_matrix.as_slice()],
            "energy": scf.energy, "previous_energy": old_energy, "candidate_energy": candidate_energy,
            "fraction": fraction, "residual": scf.residual_norm}),
        );
        assert!(!scf.apply_diis_if_enabled());
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures and SCF runtime (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn damping_reference_rhf_zero_startup_preserves_population_even_if_energy_is_positive() {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let molecule = Molecule::try_new(
            geometry,
            crate::molecules::Units::Bohr,
            -2,
            std::num::NonZeroU8::MIN,
        )
        .unwrap();
        let mut scf = ScfCalculation::new(
            &molecule,
            &basis,
            1,
            1e-10,
            1e-8,
            crate::hf::density_guess::zero::Zero,
        )
        .unwrap();
        assert!(!scf.density_has_required_population);
        scf.enable_diis(DiisSize::try_new(6).unwrap());
        let result = scf.run().unwrap();
        assert!(matches!(result, ScfOutcome::Unconverged(_)));
        assert!(scf.energy > 0.2);
        assert!(scf.density_has_required_population);
        assert_abs_diff_eq!(
            (&scf.density_matrix * &scf.overlap_matrix).trace(),
            4.0,
            epsilon = 1e-12
        );
        test_utils::write_damping_reference(
            "h2-dianion-rhf",
            &serde_json::json!({
            "system": "h2-dianion", "method": "rhf", "nao": 2,
            "density": [scf.density_matrix.as_slice()], "fock": [scf.fock_matrix.as_slice()], "energy": scf.energy}),
        );
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures and SCF runtime (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_optimal_damping_preserves_physical_fock_and_electron_count() {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2o/h2o.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let molecule = Molecule::try_new(
            geometry,
            crate::molecules::Units::Bohr,
            0,
            std::num::NonZeroU8::MIN,
        )
        .unwrap();
        let mut scf = test_utils::new_one_electron_scf(&molecule, &basis, 100, 1e-8);
        scf.update_fock_matrix();
        let previous_density = scf.density_matrix.clone();
        let previous_fock = scf.fock_matrix.clone();
        let previous_energy = scf.calculate_total_energy_from_current_fock();
        scf.solve_roothaan_hall_equation().unwrap();
        scf.update_density_matrix();
        scf.update_residual_norm_and_next_fock();
        let candidate_energy = scf.calculate_total_energy_from_current_fock();

        scf.apply_optimal_damping(&previous_density, &previous_fock)
            .unwrap();

        assert!(scf.energy <= previous_energy.min(candidate_energy) + 1e-12);
        let rebuilt_fock = ScfCalculation::build_fock_matrix(
            &mut scf.fock_backend,
            &scf.h_core,
            &scf.density_matrix,
        );
        assert_abs_diff_eq!(scf.fock_matrix, rebuilt_fock, epsilon = 1e-12);
        assert_abs_diff_eq!(
            scf.density_matrix.dot(&scf.overlap_matrix),
            10.0,
            epsilon = 1e-10
        );
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures and SCF runtime (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn optimal_damping_retains_exact_endpoint_matrices() {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let molecule = Molecule::try_new(
            geometry,
            crate::molecules::Units::Bohr,
            0,
            std::num::NonZeroU8::MIN,
        )
        .unwrap();
        let mut scf =
            ScfCalculation::new(&molecule, &basis, 1, 1e-8, 1e-8, CoreHamiltonian::default())
                .unwrap();
        scf.update_fock_matrix();
        let ground_density = scf.density_matrix.clone();
        let ground_fock = scf.fock_matrix.clone();
        let rotation = DMatrix::from_row_slice(2, 2, &[1.0, -1.0, 1.0, 1.0]) / 2.0_f64.sqrt();
        scf.mo_coefficients = &scf.mo_coefficients * rotation;
        scf.update_density_matrix();
        scf.update_fock_matrix();
        let trial_density = scf.density_matrix.clone();
        let trial_fock = scf.fock_matrix.clone();
        let zero = scf
            .apply_optimal_damping(&ground_density, &ground_fock)
            .unwrap();
        assert_abs_diff_eq!(zero, 0.0, epsilon = 0.0);
        let one = scf
            .apply_optimal_damping(&trial_density, &trial_fock)
            .unwrap();
        assert_abs_diff_eq!(one, 1.0, epsilon = 0.0);
        assert_eq!(scf.density_matrix, ground_density);
        assert_eq!(scf.fock_matrix, ground_fock);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures and SCF runtime (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_uphill_diis_proposal_is_rejected_and_rhf_recovers() {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2o/h2o.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let molecule = Molecule::try_new(
            geometry,
            crate::molecules::Units::Bohr,
            0,
            std::num::NonZeroU8::MIN,
        )
        .unwrap();
        let mut scf = test_utils::new_one_electron_scf(&molecule, &basis, 1, 1e-8);
        scf.update_fock_matrix();
        let initial_density = scf.density_matrix.clone();
        let initial_energy = scf.calculate_total_energy_from_current_fock();
        // A zero-residual history entry receives all the DIIS weight. Reversing
        // the physical Fock spectrum deliberately selects high-energy orbitals.
        let bad_fock = -&scf.fock_matrix;
        scf.fock_matrix = bad_fock.clone();
        scf.solve_roothaan_hall_equation().unwrap();
        scf.update_density_matrix();
        scf.update_fock_matrix();
        assert!(scf.calculate_total_energy_from_current_fock() > initial_energy + 1.0);
        scf.density_matrix = initial_density;
        scf.enable_diis(DiisSize::try_new(6).unwrap());
        scf.diis
            .as_mut()
            .unwrap()
            .extrapolate_with_error(&bad_fock, DMatrix::zeros(basis.nbasis(), basis.nbasis()));

        let first = scf.run().unwrap();
        assert!(matches!(first, ScfOutcome::Unconverged(_)));
        assert!(first.summary().electronic_energy <= initial_energy + 1e-12);
        assert_abs_diff_eq!(
            scf.fock_matrix,
            ScfCalculation::build_fock_matrix(
                &mut scf.fock_backend,
                &scf.h_core,
                &scf.density_matrix
            ),
            epsilon = 1e-12
        );
        assert!(!scf.apply_diis_if_enabled());

        scf.controls.max_iterations = 100;
        let recovered = scf.run().unwrap();
        assert!(matches!(recovered, ScfOutcome::Converged(_)));
        assert_abs_diff_eq!(
            recovered.summary().electronic_energy,
            -84.151_321_547_473_78,
            epsilon = 5e-8
        );
        assert_final_density_matches_canonical_orbitals(&scf, 1e-8);
    }

    /// Simple implementation of `DensityGuess` for testing purposes.
    struct TestDensityGuess;

    impl DensityGuess for TestDensityGuess {
        type Error = Infallible;
        fn build_orbital_guess(
            &self,
            _h_core: &DMatrix<f64>,
            basis: &gaussian::basis::Basis,
        ) -> Result<OrbitalGuess, Self::Error> {
            Ok(OrbitalGuess::FockLike(DMatrix::identity(
                basis.nbasis(),
                basis.nbasis(),
            )))
        }
    }

    /// Helper function to create a Geometry for H2 molecule.
    fn create_h2_geometry() -> Geometry {
        let h = Element::H; // Hydrogen
        let atom1 = Atom::new(h, point![0.0, 0.0, -1.40]); // 0.74 Å ≈ 1.40 Bohr
        let atom2 = Atom::new(h, point![0.0, 0.0, 1.40]);
        Geometry::new("Hydrogen molecule (H2)".to_string(), vec![atom1, atom2])
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures and SCF runtime (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_metric_orthogonalized_guess_orbitals() {
        let basis_file = test_utils::load_minimal_basis_file();
        let geometry = create_h2_geometry();
        let basis = Basis::try_load(&basis_file, &geometry).unwrap();

        let h_core = &basis.kinetic_ints() + &basis.overlap_ints(); // Simplified H_core for testing

        let overlap = basis.overlap_ints();
        let s_inv_sqrt = orthogonalizer(&overlap, "overlap", 0.0).unwrap().matrix;
        let mo_coeff = mo_coefficients_from_fock_like_matrix(&h_core, &s_inv_sqrt).unwrap();

        // Check dimensions
        assert_eq!(mo_coeff.nrows(), basis.nbasis());
        assert_eq!(mo_coeff.ncols(), basis.nbasis());

        // Molecular orbitals are orthonormal in the AO metric: C^T S C = I.
        let overlap = basis.overlap_ints();
        let identity = &mo_coeff.transpose() * overlap * &mo_coeff;
        for i in 0..basis.nbasis() {
            for j in 0..basis.nbasis() {
                if i == j {
                    assert!(
                        (identity[(i, j)] - 1.0).abs() < 1e-6,
                        "Orthogonality check failed at i={i}, j={j}"
                    );
                } else {
                    assert!(
                        identity[(i, j)].abs() < 1e-6,
                        "Orthogonality check failed at i={i}, j={j}"
                    );
                }
            }
        }
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures and SCF runtime (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    #[allow(
        clippy::cast_precision_loss,
        reason = "Fixture dimensions and quadrature orders are small enough to be represented exactly in f64"
    )]
    fn test_scf_runs_after_discarding_linearly_dependent_basis_function() {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let source_basis = test_utils::load_sto3g_basis(&geometry);
        let duplicated_shell = source_basis.shells[0].clone();
        let basis = Basis::new(vec![duplicated_shell.clone(), duplicated_shell]);
        let molecule = Molecule::try_new(
            geometry,
            crate::molecules::Units::Bohr,
            0,
            std::num::NonZeroU8::MIN,
        )
        .unwrap();

        let mut scf = ScfCalculation::new(
            &molecule,
            &basis,
            50,
            1e-8,
            1e-8,
            CoreHamiltonian::default(),
        )
        .unwrap();

        assert_eq!(scf.orthogonalization.basis_dimension, 2);
        assert_eq!(scf.orthogonalization.effective_rank, 1);
        assert_eq!(scf.orthogonalization.discarded_directions, 1);
        assert_eq!(scf.mo_coefficients.shape(), (2, 1));
        let initial_electrons = (&scf.density_matrix * basis.overlap_ints()).trace();
        assert_abs_diff_eq!(
            initial_electrons,
            molecule.total_electrons() as f64,
            epsilon = 1e-8
        );

        let result = scf.run().unwrap();

        assert!(matches!(
            result,
            crate::hf::scf_result::ScfOutcome::Converged(_)
        ));
        assert!(result.summary().total_energy.is_finite());
        assert_eq!(result.summary().orthogonalization.effective_rank, 1);
        assert_eq!(scf.mo_coefficients.shape(), (2, 1));
        assert_final_density_matches_canonical_orbitals(&scf, 1e-8);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures and SCF runtime (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_build_fock_matrix() {
        let basis_file = test_utils::load_minimal_basis_file();
        let geometry = create_h2_geometry();
        let basis = Basis::try_load(&basis_file, &geometry).unwrap();
        let molecule = Molecule::try_new(
            geometry,
            crate::molecules::Units::Bohr,
            0,
            std::num::NonZeroU8::MIN,
        )
        .unwrap();

        let _two_electron_integrals = electron_repulsion_ints(&basis);

        let mut scf =
            ScfCalculation::new(&molecule, &basis, 10, 1e-6, 1e-8, TestDensityGuess).unwrap();

        let fock = ScfCalculation::build_fock_matrix(
            &mut scf.fock_backend,
            &scf.h_core,
            &scf.density_matrix,
        );

        // With identity density and zero two-electron integrals, Fock should be H_core
        // However, this uses real integrals, so this test is more complex
        // To simplify, we can check the symmetry of the Fock matrix
        for mu in 0..basis.nbasis() {
            for nu in 0..basis.nbasis() {
                assert!(
                    (fock[(mu, nu)] - fock[(nu, mu)]).abs() < 1e-6,
                    "Fock matrix is not symmetric at ({mu}, {nu})"
                );
            }
        }
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures and SCF runtime (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    #[allow(
        clippy::cast_precision_loss,
        reason = "Fixture dimensions and quadrature orders are small enough to be represented exactly in f64"
    )]
    fn test_calculate_density_matrix() {
        let basis_file = test_utils::load_minimal_basis_file();
        let geometry = create_h2_geometry();
        let basis = Basis::try_load(&basis_file, &geometry).unwrap();
        let molecule = Molecule::try_new(
            geometry,
            crate::molecules::Units::Bohr,
            0,
            std::num::NonZeroU8::MIN,
        )
        .unwrap();

        let scf = ScfCalculation::new(&molecule, &basis, 10, 1e-6, 1e-8, TestDensityGuess).unwrap();

        let density = scf.calculate_density_matrix();

        for mu in 0..basis.nbasis() {
            for nu in 0..basis.nbasis() {
                assert!(
                    (density[(mu, nu)] - density[(nu, mu)]).abs() < 1e-10,
                    "Density matrix is not symmetric at ({mu}, {nu})"
                );
            }
        }

        let electron_count = (density * basis.overlap_ints()).trace();
        assert!(
            (electron_count - molecule.total_electrons() as f64).abs() < 1e-8,
            "Density matrix electron count is {}, expected {}",
            electron_count,
            molecule.total_electrons()
        );
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures and SCF runtime (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_scf_convergence_h2() {
        let basis_file = test_utils::load_minimal_basis_file();
        let geometry = create_h2_geometry();
        let basis = Basis::try_load(&basis_file, &geometry).unwrap();
        let molecule = Molecule::try_new(
            geometry,
            crate::molecules::Units::Bohr,
            0,
            std::num::NonZeroU8::MIN,
        )
        .unwrap();

        let mut scf = ScfCalculation::new(
            &molecule,
            &basis,
            50, // Increase the maximum number of iterations if needed
            1e-6,
            1e-8,
            TestDensityGuess,
        )
        .unwrap();

        // Run SCF
        let result = scf.run().unwrap();

        // Check that the energy has been updated
        // For this minimal test, we expect the energy to be non-zero
        // In practice, comparison with a theoretical or reference value is preferable
        assert!(matches!(
            result,
            crate::hf::scf_result::ScfOutcome::Converged(_)
        ));
        assert!(result.summary().iterations <= 50);
        assert!(
            result.summary().electronic_energy.abs() > 0.0,
            "L'énergie SCF devrait être non nulle après convergence."
        );
        assert_final_density_matches_canonical_orbitals(&scf, 1e-6);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures and SCF runtime (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_scf_h2_sto3g_matches_pyscf_reference_energy() {
        const PYSCF_ELECTRONIC_ENERGY: f64 = -1.831_863_646_477_507;
        const PYSCF_NUCLEAR_REPULSION_ENERGY: f64 = 0.715_104_339_081_081;
        const PYSCF_TOTAL_ENERGY: f64 = -1.116_759_307_396_425;

        let result = test_utils::run_sto3g_scf_for_sample("samples/h2/molecule.xyz");

        assert_abs_diff_eq!(
            result.electronic_energy,
            PYSCF_ELECTRONIC_ENERGY,
            epsilon = 1e-8
        );
        assert_abs_diff_eq!(
            result.nuclear_repulsion_energy,
            PYSCF_NUCLEAR_REPULSION_ENERGY,
            epsilon = 1e-8
        );
        assert_abs_diff_eq!(result.total_energy, PYSCF_TOTAL_ENERGY, epsilon = 1e-8);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures and SCF runtime (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_scf_h2o_sto3g_matches_pyscf_reference_energy() {
        const PYSCF_ELECTRONIC_ENERGY: f64 = -84.151_321_547_473_78;
        const PYSCF_NUCLEAR_REPULSION_ENERGY: f64 = 9.188_258_417_746_113;
        const PYSCF_TOTAL_ENERGY: f64 = -74.963_063_129_727_67;
        // Covers the residual integral-engine difference after using the
        // converged small-x Boys series instead of its zero-order limit.
        const ENERGY_TOLERANCE: f64 = 5e-8;

        let result = test_utils::run_sto3g_scf_for_sample("samples/h2o/h2o.xyz");

        assert_abs_diff_eq!(
            result.electronic_energy,
            PYSCF_ELECTRONIC_ENERGY,
            epsilon = ENERGY_TOLERANCE
        );
        assert_abs_diff_eq!(
            result.nuclear_repulsion_energy,
            PYSCF_NUCLEAR_REPULSION_ENERGY,
            epsilon = 1e-8
        );
        assert_abs_diff_eq!(
            result.total_energy,
            PYSCF_TOTAL_ENERGY,
            epsilon = ENERGY_TOLERANCE
        );
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures and SCF runtime (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_scf_residual_norm_is_small_after_convergence() {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2o/h2o.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let molecule = Molecule::try_new(
            geometry,
            crate::molecules::Units::Bohr,
            0,
            std::num::NonZeroU8::MIN,
        )
        .unwrap();
        let mut scf = test_utils::new_one_electron_scf(&molecule, &basis, 100, 1e-8);

        let result = scf.run().unwrap();

        assert!(
            result.summary().residual_norm < 1e-8,
            "SCF residual norm is {}, expected < 1e-8",
            result.summary().residual_norm
        );
        assert!(matches!(
            result,
            crate::hf::scf_result::ScfOutcome::Converged(_)
        ));
        assert!(result.summary().delta_energy < 1e-8);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures and SCF runtime (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_diis_scf_h2o_sto3g_matches_pyscf_reference_energy() {
        const PYSCF_ELECTRONIC_ENERGY: f64 = -84.151_321_547_473_78;
        const ENERGY_TOLERANCE: f64 = 5e-8;

        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2o/h2o.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let molecule = Molecule::try_new(
            geometry,
            crate::molecules::Units::Bohr,
            0,
            std::num::NonZeroU8::MIN,
        )
        .unwrap();
        let mut scf = test_utils::new_one_electron_scf(&molecule, &basis, 100, 1e-8);
        scf.enable_diis(DiisSize::try_new(6).unwrap());

        let mut energies = Vec::new();
        let result = scf
            .run_with_iterations(|iteration| energies.push(iteration.electronic_energy))
            .unwrap();

        assert!(matches!(
            result,
            crate::hf::scf_result::ScfOutcome::Converged(_)
        ));
        assert!(energies.windows(2).all(|pair| pair[1] <= pair[0] + 1e-10));
        assert_abs_diff_eq!(
            result.summary().electronic_energy,
            PYSCF_ELECTRONIC_ENERGY,
            epsilon = ENERGY_TOLERANCE
        );
        assert!(
            result.summary().residual_norm < 1e-8,
            "SCF residual norm is {}, expected < 1e-8",
            result.summary().residual_norm
        );
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures and SCF runtime (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    #[allow(
        clippy::float_cmp,
        reason = "Canonicalization or cloning must preserve the previously computed state exactly"
    )]
    fn test_converged_rhf_orbitals_are_canonical_for_final_fock() {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2o/h2o.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let molecule = Molecule::try_new(
            geometry,
            crate::molecules::Units::Bohr,
            0,
            std::num::NonZeroU8::MIN,
        )
        .unwrap();
        let mut scf = test_utils::new_one_electron_scf(&molecule, &basis, 100, 1e-8);
        scf.enable_diis(DiisSize::try_new(6).unwrap());

        let mut run_observer = Vec::new();
        let result = scf
            .run_with_iterations(|iteration| run_observer.push(iteration.clone()))
            .unwrap();

        assert!(matches!(
            result,
            crate::hf::scf_result::ScfOutcome::Converged(_)
        ));
        assert_eq!(result.summary().iterations, run_observer.len());
        let last = run_observer.last().unwrap();
        assert_eq!(last.iteration, result.summary().iterations);
        assert_eq!(last.electronic_energy, result.summary().electronic_energy);
        assert_eq!(last.delta_energy, result.summary().delta_energy);
        assert_eq!(last.residual_norm, result.summary().residual_norm);
        assert_final_density_matches_canonical_orbitals(&scf, 1e-8);
        let lhs = &scf.fock_matrix * &scf.mo_coefficients;
        let rhs = &scf.overlap_matrix
            * &scf.mo_coefficients
            * DMatrix::from_diagonal(&scf.orbital_energies);
        assert_abs_diff_eq!((&lhs - &rhs).norm(), 0.0, epsilon = 1e-8);

        let mut observer = Vec::new();
        let mut iterations = result.summary().iterations;
        // Equality with the threshold requires an update even after convergence.
        let refinement_delta = scf.controls.convergence_threshold;
        let delta = scf
            .canonicalize_final_fock(
                refinement_delta,
                &mut iterations,
                &mut |iteration: &ScfIteration| observer.push(iteration.clone()),
            )
            .unwrap();
        assert!(!observer.is_empty());
        assert_eq!(iterations, result.summary().iterations + observer.len());
        assert!(iterations <= scf.controls.max_iterations);
        for (offset, step) in observer.iter().enumerate() {
            assert_eq!(step.iteration, result.summary().iterations + offset + 1);
        }
        let last = observer.last().unwrap();
        assert_eq!(last.electronic_energy, scf.energy);
        assert_eq!(last.delta_energy, delta);
        assert_eq!(last.residual_norm, scf.residual_norm);

        // An exhausted budget may verify orbitals, but cannot update density.
        scf.controls.max_iterations = iterations;
        let count = observer.len();
        assert!(matches!(
            scf.canonicalize_final_fock(
                refinement_delta,
                &mut iterations,
                &mut |iteration: &ScfIteration| observer.push(iteration.clone())
            ),
            Err(NumericalError::FinalizationNotConverged { .. })
        ));
        assert_eq!(iterations, scf.controls.max_iterations);
        assert_eq!(observer.len(), count);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures and SCF runtime (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_scf_result_reports_non_convergence() {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2o/h2o.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let molecule = Molecule::try_new(
            geometry,
            crate::molecules::Units::Bohr,
            0,
            std::num::NonZeroU8::MIN,
        )
        .unwrap();
        let mut scf = test_utils::new_one_electron_scf(&molecule, &basis, 1, 1e-12);

        let result = scf.run().unwrap();

        assert!(matches!(
            result,
            crate::hf::scf_result::ScfOutcome::Unconverged(_)
        ));
        assert_eq!(result.summary().iterations, 1);
        assert!(result.summary().delta_energy.is_finite());
        assert!(result.summary().residual_norm.is_finite());
    }

    fn assert_symmetric_matrix(matrix: &DMatrix<f64>, epsilon: f64, label: &str) {
        for i in 0..matrix.nrows() {
            for j in 0..matrix.ncols() {
                assert!(
                    (matrix[(i, j)] - matrix[(j, i)]).abs() <= epsilon,
                    "{label} is not symmetric at ({i}, {j})"
                );
            }
        }
    }

    fn assert_final_density_matches_canonical_orbitals(scf: &ScfCalculation<'_>, epsilon: f64) {
        let reconstructed = ScfCalculation::density_from_mo_coefficients(
            &scf.mo_coefficients,
            scf.occupied_orbitals,
        );
        assert!(
            (&reconstructed - &scf.density_matrix).norm() < epsilon,
            "final canonical orbitals do not reproduce the stored RHF density"
        );
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native basis fixtures and SCF runtime (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_scf_matrix_symmetry_invariants() {
        for path in ["samples/h2/molecule.xyz", "samples/h2o/h2o.xyz"] {
            let geometry = test_utils::load_sample_geometry_in_bohr(path);
            let basis = test_utils::load_sto3g_basis(&geometry);
            let molecule = Molecule::try_new(
                geometry,
                crate::molecules::Units::Bohr,
                0,
                std::num::NonZeroU8::MIN,
            )
            .unwrap();
            let mut scf = test_utils::new_one_electron_scf(&molecule, &basis, 100, 1e-8);

            assert_symmetric_matrix(&basis.overlap_ints(), 1e-10, "S");
            assert_symmetric_matrix(&scf.t_matrix, 1e-10, "T");
            assert_symmetric_matrix(&scf.v_matrix, 1e-10, "V");
            assert_symmetric_matrix(&scf.h_core, 1e-10, "Hcore");

            let result = scf.run().unwrap();

            assert!(matches!(
                result,
                crate::hf::scf_result::ScfOutcome::Converged(_)
            ));
            assert_symmetric_matrix(&scf.fock_matrix, 1e-8, "F");
            assert_symmetric_matrix(&scf.density_matrix, 1e-8, "density");
        }
    }
}
