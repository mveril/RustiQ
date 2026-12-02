use super::{
    numerical_error::{ensure_finite_value, NumericalError},
    scf_iteration::ScfIteration,
    scf_result::ScfTermination,
};

/// Resolved iteration controls. Guess, orthogonalization and accelerator
/// configuration are consumed by the model during setup.
#[derive(Clone, Copy)]
pub(crate) struct ScfControls {
    pub max_iterations: usize,
    pub convergence_threshold: f64,
}

pub(super) struct ScfStep {
    pub electronic_energy: f64,
    pub residual_norm: f64,
    pub density_matches_orbitals: bool,
}

pub(super) struct ScfIterationReport {
    pub termination: ScfTermination,
    pub iterations: usize,
    pub delta_energy: f64,
    pub density_matches_orbitals: bool,
}

/// The model owns the scientific state and defines the physical operator,
/// energy, residual and any final orbital consistency checks.
pub(super) trait MeanFieldModel {
    const DELTA_ENERGY_CONTEXT: &'static str;
    type Density;

    fn initialize_operator(&mut self);
    fn step(&mut self) -> Result<ScfStep, NumericalError>;
    fn canonical_density(&mut self) -> Result<Self::Density, NumericalError>;
    fn density_change(&self, candidate: &Self::Density) -> f64;
    fn accept_density(&mut self, density: Self::Density) -> Result<ScfStep, NumericalError>;
}

pub(super) fn run_iterations<M: MeanFieldModel>(
    model: &mut M,
    controls: ScfControls,
    observer: &mut impl FnMut(&ScfIteration),
) -> Result<ScfIterationReport, NumericalError> {
    let mut report = ScfIterationReport {
        termination: ScfTermination::Unconverged,
        iterations: 0,
        delta_energy: f64::INFINITY,
        density_matches_orbitals: true,
    };
    let mut previous_energy = 0.0;

    for index in 0..controls.max_iterations {
        report.iterations = index + 1;
        if index == 0 {
            model.initialize_operator();
        }
        let step = model.step()?;
        report.density_matches_orbitals = step.density_matches_orbitals;
        report.delta_energy = (step.electronic_energy - previous_energy).abs();
        ensure_finite_value(report.delta_energy, M::DELTA_ENERGY_CONTEXT)?;
        observer(&ScfIteration {
            iteration: report.iterations,
            electronic_energy: step.electronic_energy,
            delta_energy: report.delta_energy,
            residual_norm: step.residual_norm,
        });

        if step.density_matches_orbitals
            && report.delta_energy < controls.convergence_threshold
            && step.residual_norm < controls.convergence_threshold
        {
            report.delta_energy = canonicalize(
                model,
                controls,
                step,
                report.delta_energy,
                &mut report.iterations,
                observer,
            )?;
            report.termination = ScfTermination::Converged;
            break;
        }
        previous_energy = step.electronic_energy;
    }
    Ok(report)
}

pub(super) fn canonicalize<M: MeanFieldModel>(
    model: &mut M,
    controls: ScfControls,
    mut previous: ScfStep,
    mut delta_energy: f64,
    iterations: &mut usize,
    observer: &mut impl FnMut(&ScfIteration),
) -> Result<f64, NumericalError> {
    loop {
        let candidate = model.canonical_density()?;
        if model.density_change(&candidate) < controls.convergence_threshold
            && delta_energy < controls.convergence_threshold
            && previous.residual_norm < controls.convergence_threshold
        {
            return Ok(delta_energy);
        }

        // Verifying the orbitals is free. Replacing the physical density and
        // rebuilding its operator consumes an update from the shared budget.
        if *iterations >= controls.max_iterations {
            return Err(NumericalError::FinalizationNotConverged {
                max_iterations: controls.max_iterations,
            });
        }
        let step = model.accept_density(candidate)?;
        delta_energy = (step.electronic_energy - previous.electronic_energy).abs();
        ensure_finite_value(delta_energy, M::DELTA_ENERGY_CONTEXT)?;
        *iterations += 1;
        observer(&ScfIteration {
            iteration: *iterations,
            electronic_energy: step.electronic_energy,
            delta_energy,
            residual_norm: step.residual_norm,
        });
        previous = step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A scalar fixed-point model with a nonlinear energy and no HF data.
    struct ScalarModel(f64);

    impl MeanFieldModel for ScalarModel {
        const DELTA_ENERGY_CONTEXT: &'static str = "scalar model energy change";
        type Density = f64;

        fn initialize_operator(&mut self) {}

        fn step(&mut self) -> Result<ScfStep, NumericalError> {
            let density = self.canonical_density()?;
            self.accept_density(density)
        }

        fn canonical_density(&mut self) -> Result<f64, NumericalError> {
            Ok(0.5 * self.0 + 0.25)
        }

        fn density_change(&self, candidate: &f64) -> f64 {
            (candidate - self.0).abs()
        }

        fn accept_density(&mut self, density: f64) -> Result<ScfStep, NumericalError> {
            self.0 = density;
            Ok(ScfStep {
                electronic_energy: density.powi(3),
                residual_norm: (density - 0.5).abs(),
                density_matches_orbitals: true,
            })
        }
    }

    #[test]
    fn driver_converges_scalar_model_with_nonlinear_energy() {
        let mut model = ScalarModel(0.0);
        let mut updates = Vec::new();
        let report = run_iterations(
            &mut model,
            ScfControls {
                max_iterations: 32,
                convergence_threshold: 1e-8,
            },
            &mut |update| updates.push(update.clone()),
        )
        .unwrap();

        assert!(matches!(report.termination, ScfTermination::Converged));
        assert_eq!(report.iterations, updates.len());
        approx::assert_abs_diff_eq!(model.0, 0.5, epsilon = 1e-8);
        approx::assert_abs_diff_eq!(
            updates.last().unwrap().electronic_energy,
            0.125,
            epsilon = 1e-8
        );
    }
}
