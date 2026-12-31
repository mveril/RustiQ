use super::iteration::ScfIteration;
use crate::cancellation::CancellationToken;
use thiserror::Error;

/// The termination of a completed SCF calculation, separate from its metrics.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ScfTermination {
    Converged,
    Unconverged,
}

/// Resolved iteration controls. Guess, orthogonalization and accelerator
/// configuration are consumed by the model during setup.
#[derive(Clone, Copy)]
pub(crate) struct ScfControls {
    pub max_iterations: usize,
    pub convergence_threshold: f64,
}

/// Metrics of the current physical state after a density update.
#[derive(Clone, Copy)]
pub(super) struct ScfStep {
    pub electronic_energy: f64,
    pub residual_norm: f64,
    /// The physical density agrees with the current orbitals and applicable occupations.
    pub density_matches_orbitals: bool,
}

#[derive(Debug)]
pub(super) struct ScfIterationReport {
    pub termination: ScfTermination,
    pub iterations: usize,
    pub delta_energy: f64,
    pub density_matches_orbitals: bool,
}

/// Owns the scientific state and defines its effective operator, energy,
/// residual, and occupation-aware orbital and density consistency.
/// The driver passes the same cancellation token to each fallible operation
/// so a model can stop expensive work before the operation returns.
// ANCHOR: mean_field_model
pub(super) trait MeanFieldModel {
    type Density;
    type Error: std::error::Error;

    /// Initializes the effective operator for the starting state.
    fn initialize_operator(&mut self, token: CancellationToken<'_>) -> Result<(), Self::Error>;

    /// Updates the physical state, including any model-specific acceleration.
    fn step(&mut self, token: CancellationToken<'_>) -> Result<ScfStep, Self::Error>;

    /// Prepares canonical orbitals and occupations for the current physical
    /// operator and returns the density they imply. The physical density,
    /// operator, energy, and residual are unchanged by this verification.
    fn canonical_density(
        &mut self,
        token: CancellationToken<'_>,
    ) -> Result<Self::Density, Self::Error>;

    /// Measures the difference from the current physical density using the
    /// model's metric. The candidate must correspond to the prepared orbitals
    /// and occupations, which may be fractional or organized into subspaces.
    fn density_change(&self, candidate: &Self::Density) -> f64;

    /// Installs the candidate, rebuilds its physical operator, and evaluates
    /// that state. Reports whether its density still matches the orbitals
    /// and occupations after the update.
    fn accept_density(
        &mut self,
        density: Self::Density,
        token: CancellationToken<'_>,
    ) -> Result<ScfStep, Self::Error>;
}
// ANCHOR_END: mean_field_model

/// Operation failures retain the model error. The remaining variants report
/// invalid metrics or exhaustion of the shared finalization budget.
#[derive(Debug, Error)]
pub(super) enum ScfDriverError<E> {
    #[error(transparent)]
    Cancelled(#[from] crate::cancellation::Cancelled),
    #[error("SCF initialization failed: {0}")]
    Initialization(#[source] E),
    #[error("SCF iteration failed: {0}")]
    Step(#[source] E),
    #[error("SCF canonicalization failed: {0}")]
    Canonicalization(#[source] E),
    #[error("SCF density acceptance failed: {0}")]
    DensityAcceptance(#[source] E),
    #[error("SCF electronic energy is not finite")]
    NonFiniteEnergy,
    #[error("SCF energy variation is not finite")]
    NonFiniteEnergyChange,
    #[error("invalid SCF residual norm: {value}")]
    InvalidResidualNorm { value: f64 },
    #[error("invalid SCF density change: {value}")]
    InvalidDensityChange { value: f64 },
    #[error("final SCF canonicalization did not reproduce the converged density after {max_iterations} iterations")]
    FinalizationNotConverged { max_iterations: usize },
}

impl ScfStep {
    fn validate<E>(self, delta_energy: f64) -> Result<(), ScfDriverError<E>> {
        if !self.electronic_energy.is_finite() {
            return Err(ScfDriverError::NonFiniteEnergy);
        }
        if !self.residual_norm.is_finite() || self.residual_norm < 0.0 {
            return Err(ScfDriverError::InvalidResidualNorm {
                value: self.residual_norm,
            });
        }
        if !delta_energy.is_finite() {
            return Err(ScfDriverError::NonFiniteEnergyChange);
        }
        Ok(())
    }

    fn progress<E>(
        self,
        iteration: usize,
        previous_energy: f64,
    ) -> Result<ScfIteration, ScfDriverError<E>> {
        let delta_energy = (self.electronic_energy - previous_energy).abs();
        self.validate(delta_energy)?;
        Ok(ScfIteration {
            iteration,
            electronic_energy: self.electronic_energy,
            delta_energy,
            residual_norm: self.residual_norm,
        })
    }

    fn meets_tolerance(self, delta_energy: f64, threshold: f64) -> bool {
        self.density_matches_orbitals && delta_energy < threshold && self.residual_norm < threshold
    }
}

pub(super) fn run_iterations<M: MeanFieldModel>(
    model: &mut M,
    controls: ScfControls,
    observer: &mut impl FnMut(&ScfIteration),
) -> Result<ScfIterationReport, ScfDriverError<M::Error>> {
    run_iterations_cancellable(model, controls, observer, CancellationToken::default())
}

pub(super) fn run_iterations_cancellable<M: MeanFieldModel>(
    model: &mut M,
    controls: ScfControls,
    observer: &mut impl FnMut(&ScfIteration),
    token: CancellationToken<'_>,
) -> Result<ScfIterationReport, ScfDriverError<M::Error>> {
    let mut report = ScfIterationReport {
        termination: ScfTermination::Unconverged,
        iterations: 0,
        delta_energy: f64::INFINITY,
        density_matches_orbitals: true,
    };
    let mut previous_energy = 0.0;

    token.check()?;
    for index in 0..controls.max_iterations {
        token.check()?;
        report.iterations = index + 1;
        if index == 0 {
            model
                .initialize_operator(token)
                .map_err(ScfDriverError::Initialization)?;
            token.check()?;
        }
        let step = model.step(token).map_err(ScfDriverError::Step)?;
        let progress = step.progress(report.iterations, previous_energy)?;
        report.density_matches_orbitals = step.density_matches_orbitals;
        report.delta_energy = progress.delta_energy;
        observer(&progress);
        token.check()?;

        if step.meets_tolerance(report.delta_energy, controls.convergence_threshold) {
            report.delta_energy = canonicalize(
                model,
                controls,
                step,
                report.delta_energy,
                &mut report.iterations,
                observer,
                token,
            )?;
            // Canonicalization only succeeds with consistent final orbitals
            // and metrics from the current physical state.
            report.density_matches_orbitals = true;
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
    token: CancellationToken<'_>,
) -> Result<f64, ScfDriverError<M::Error>> {
    previous.validate(delta_energy)?;
    loop {
        token.check()?;
        let candidate = model
            .canonical_density(token)
            .map_err(ScfDriverError::Canonicalization)?;
        token.check()?;
        let density_change = model.density_change(&candidate);
        if !density_change.is_finite() || density_change < 0.0 {
            return Err(ScfDriverError::InvalidDensityChange {
                value: density_change,
            });
        }
        if density_change < controls.convergence_threshold
            && previous.meets_tolerance(delta_energy, controls.convergence_threshold)
        {
            return Ok(delta_energy);
        }

        // Verifying the orbitals is free. Replacing the physical density and
        // rebuilding its operator consumes an update from the shared budget.
        if *iterations >= controls.max_iterations {
            return Err(ScfDriverError::FinalizationNotConverged {
                max_iterations: controls.max_iterations,
            });
        }
        let step = model
            .accept_density(candidate, token)
            .map_err(ScfDriverError::DensityAcceptance)?;
        let progress = step.progress(*iterations + 1, previous.electronic_energy)?;
        *iterations = progress.iteration;
        delta_energy = progress.delta_energy;
        observer(&progress);
        previous = step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::convert::Infallible;

    // A scalar fixed-point model with nonlinear energy. The single orbital
    // has unit coefficient and fractional occupation equal to the density.
    struct ScalarModel(f64);

    impl MeanFieldModel for ScalarModel {
        type Density = f64;
        type Error = Infallible;

        fn initialize_operator(
            &mut self,
            _token: CancellationToken<'_>,
        ) -> Result<(), Self::Error> {
            Ok(())
        }

        fn step(&mut self, token: CancellationToken<'_>) -> Result<ScfStep, Self::Error> {
            let density = self.canonical_density(token)?;
            self.accept_density(density, token)
        }

        fn canonical_density(&mut self, _token: CancellationToken<'_>) -> Result<f64, Self::Error> {
            Ok(0.5 * self.0 + 0.25)
        }

        fn density_change(&self, candidate: &f64) -> f64 {
            (candidate - self.0).abs()
        }

        fn accept_density(
            &mut self,
            density: f64,
            _token: CancellationToken<'_>,
        ) -> Result<ScfStep, Self::Error> {
            self.0 = density;
            Ok(ScfStep {
                electronic_energy: density.powi(3),
                residual_norm: (density - 0.5).abs(),
                density_matches_orbitals: true,
            })
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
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
        assert!((model.0 * model.0 - model.0).abs() > 0.2);
        approx::assert_abs_diff_eq!(
            updates.last().unwrap().electronic_energy,
            0.125,
            epsilon = 1e-8
        );
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
    enum Failure {
        #[error("initialization")]
        Initialization,
        #[error("iteration")]
        Step,
        #[error("canonicalization")]
        Canonicalization,
        #[error("density acceptance")]
        DensityAcceptance,
    }

    struct ScriptedModel {
        failure: Option<Failure>,
        updates: std::collections::VecDeque<ScfStep>,
        density_changes: std::collections::VecDeque<f64>,
    }

    impl ScriptedModel {
        fn new(
            updates: impl IntoIterator<Item = ScfStep>,
            changes: impl IntoIterator<Item = f64>,
        ) -> Self {
            Self {
                failure: None,
                updates: updates.into_iter().collect(),
                density_changes: changes.into_iter().collect(),
            }
        }

        fn check(&self, operation: Failure) -> Result<(), Failure> {
            if self.failure == Some(operation) {
                return Err(operation);
            }
            Ok(())
        }
    }

    impl MeanFieldModel for ScriptedModel {
        type Density = f64;
        type Error = Failure;

        fn initialize_operator(&mut self, _token: CancellationToken<'_>) -> Result<(), Failure> {
            self.check(Failure::Initialization)
        }

        fn step(&mut self, _token: CancellationToken<'_>) -> Result<ScfStep, Failure> {
            self.check(Failure::Step)?;
            Ok(self.updates.pop_front().unwrap())
        }

        fn canonical_density(
            &mut self,
            _token: CancellationToken<'_>,
        ) -> Result<Self::Density, Failure> {
            self.check(Failure::Canonicalization)?;
            Ok(self.density_changes.pop_front().unwrap())
        }

        fn density_change(&self, candidate: &Self::Density) -> f64 {
            *candidate
        }

        fn accept_density(
            &mut self,
            _: Self::Density,
            _token: CancellationToken<'_>,
        ) -> Result<ScfStep, Failure> {
            self.check(Failure::DensityAcceptance)?;
            Ok(self.updates.pop_front().unwrap())
        }
    }

    const STABLE: ScfStep = ScfStep {
        electronic_energy: 0.0,
        residual_norm: 0.0,
        density_matches_orbitals: true,
    };

    fn controls(max_iterations: usize) -> ScfControls {
        ScfControls {
            max_iterations,
            convergence_threshold: 0.1,
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn model_failures_keep_their_operation_and_source() {
        for failure in [
            Failure::Initialization,
            Failure::Step,
            Failure::Canonicalization,
            Failure::DensityAcceptance,
        ] {
            let mut model = ScriptedModel::new([STABLE], [1.0]);
            model.failure = Some(failure);
            let mut events = 0;
            let error = run_iterations(&mut model, controls(2), &mut |_| events += 1).unwrap_err();
            let operation = match error {
                ScfDriverError::Initialization(_) => Failure::Initialization,
                ScfDriverError::Step(_) => Failure::Step,
                ScfDriverError::Canonicalization(_) => Failure::Canonicalization,
                ScfDriverError::DensityAcceptance(_) => Failure::DensityAcceptance,
                other => panic!("unexpected driver error: {other}"),
            };
            assert_eq!(operation, failure);
            assert_eq!(
                std::error::Error::source(&error).and_then(|source| source.downcast_ref()),
                Some(&failure)
            );
            assert_eq!(
                events,
                usize::from(matches!(
                    failure,
                    Failure::Canonicalization | Failure::DensityAcceptance
                ))
            );
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn invalid_metrics_never_reach_observers_in_either_phase() {
        for accepted in [false, true] {
            for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                let mut events = 0;
                let invalid = ScfStep {
                    electronic_energy: value,
                    ..STABLE
                };
                let steps = if accepted {
                    vec![STABLE, invalid]
                } else {
                    vec![invalid]
                };
                let mut model = ScriptedModel::new(steps, [1.0]);
                assert!(matches!(
                    run_iterations(&mut model, controls(2), &mut |_| events += 1),
                    Err(ScfDriverError::NonFiniteEnergy)
                ));
                assert_eq!(events, usize::from(accepted));
            }

            for value in [-1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                let mut events = 0;
                let invalid = ScfStep {
                    residual_norm: value,
                    ..STABLE
                };
                let steps = if accepted {
                    vec![STABLE, invalid]
                } else {
                    vec![invalid]
                };
                let mut model = ScriptedModel::new(steps, [1.0]);
                assert!(matches!(
                    run_iterations(&mut model, controls(2), &mut |_| events += 1),
                    Err(ScfDriverError::InvalidResidualNorm { .. })
                ));
                assert_eq!(events, usize::from(accepted));
            }
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn finite_energies_can_overflow_the_energy_change_in_either_phase() {
        let high = ScfStep {
            electronic_energy: f64::MAX,
            ..STABLE
        };
        let low = ScfStep {
            electronic_energy: -f64::MAX,
            ..STABLE
        };
        for steps in [vec![high, low], vec![high, high, low]] {
            let expected_events = steps.len() - 1;
            let mut model = ScriptedModel::new(steps, [1.0]);
            let mut events = 0;
            assert!(matches!(
                run_iterations(&mut model, controls(3), &mut |_| events += 1),
                Err(ScfDriverError::NonFiniteEnergyChange)
            ));
            assert_eq!(events, expected_events);
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn invalid_density_changes_are_errors_even_at_the_budget_limit() {
        for value in [-1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut model = ScriptedModel::new([STABLE], [value]);
            assert!(matches!(
                run_iterations(&mut model, controls(1), &mut |_| {}),
                Err(ScfDriverError::InvalidDensityChange { .. })
            ));
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn inconsistent_updates_cannot_report_convergence() {
        let inconsistent = ScfStep {
            density_matches_orbitals: false,
            ..STABLE
        };
        let mut model = ScriptedModel::new([inconsistent], []);
        let report = run_iterations(&mut model, controls(1), &mut |_| {}).unwrap();
        assert!(matches!(report.termination, ScfTermination::Unconverged));
        assert!(!report.density_matches_orbitals);

        let mut model = ScriptedModel::new([STABLE, inconsistent], [1.0, 0.0]);
        assert!(matches!(
            run_iterations(&mut model, controls(2), &mut |_| {}),
            Err(ScfDriverError::FinalizationNotConverged { max_iterations: 2 })
        ));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn canonical_verification_at_limit_preserves_final_metrics_and_event_order() {
        let final_state = ScfStep {
            electronic_energy: -0.05,
            residual_norm: 0.02,
            ..STABLE
        };
        let mut model = ScriptedModel::new([STABLE, final_state], [1.0, 0.0]);
        let mut events = Vec::new();
        let report = run_iterations(&mut model, controls(2), &mut |event| {
            events.push(event.clone());
        })
        .unwrap();

        assert!(matches!(report.termination, ScfTermination::Converged));
        assert!(report.density_matches_orbitals);
        assert_eq!(report.iterations, 2);
        assert_eq!(events.len(), 2);
        assert_eq!((events[0].iteration, events[1].iteration), (1, 2));
        approx::assert_abs_diff_eq!(events[0].electronic_energy, 0.0);
        approx::assert_abs_diff_eq!(events[0].delta_energy, 0.0);
        approx::assert_abs_diff_eq!(events[0].residual_norm, 0.0);
        approx::assert_abs_diff_eq!(events[1].electronic_energy, -0.05);
        approx::assert_abs_diff_eq!(events[1].delta_energy, 0.05);
        approx::assert_abs_diff_eq!(events[1].residual_norm, 0.02);
        approx::assert_abs_diff_eq!(report.delta_energy, 0.05);
    }
}
