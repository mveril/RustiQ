//! Process status policy belongs to the CLI, independently of scientific outcomes.
use std::process::ExitCode;

use miette::{Diagnostic, Report};
use rustiq_core::calculation::{CalculationError, CalculationExecutionError};
use thiserror::Error;

#[derive(Debug, Error, Diagnostic)]
#[error("HF did not converge")]
#[diagnostic(code(rustiq::scf::non_convergence))]
pub(crate) struct NonConvergence;

#[derive(Debug, Error, Diagnostic)]
#[error("batch contains {failed} failed and {non_converged} non-converged calculations")]
#[diagnostic(code(rustiq::run::incomplete_batch))]
pub(crate) struct IncompleteBatch {
    pub succeeded: usize,
    pub non_converged: usize,
    pub failed: usize,
    pub general_errors: usize,
}

#[derive(Debug, Error, Diagnostic)]
#[error("artifact verification incomplete: {skipped} artifacts skipped")]
#[diagnostic(
    code(rustiq::artifact::verification_incomplete),
    severity(Warning),
    help("Strict verification requires every declared artifact to be checked. Skipped payloads were not checked; this does not imply corruption.")
)]
pub(crate) struct IncompleteVerification {
    pub skipped: usize,
}

pub(crate) fn is_non_convergence(error: &Report) -> bool {
    error.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<CalculationError>(),
            Some(CalculationError::HfNotConverged { .. })
        )
    })
}

pub(crate) fn is_cancelled(error: &Report) -> bool {
    // Source-code wrappers can hide a transparent root error from downcasts
    // and its source chain, but still forward its diagnostic code.
    error
        .code()
        .is_some_and(|code| code.to_string() == "rustiq::calculation::cancelled")
        || error
            .downcast_ref::<CalculationExecutionError>()
            .is_some_and(CalculationExecutionError::is_cancelled)
        || error
            .downcast_ref::<CalculationError>()
            .is_some_and(CalculationError::is_cancelled)
        || error.chain().any(|cause| {
            cause
                .downcast_ref::<CalculationError>()
                .is_some_and(CalculationError::is_cancelled)
        })
}

pub(crate) fn for_error(error: &Report) -> ExitCode {
    if is_cancelled(error) {
        return ExitCode::from(130);
    }
    if error.is::<IncompleteVerification>() {
        return ExitCode::from(5);
    }
    if let Some(batch) = error.downcast_ref::<IncompleteBatch>() {
        if batch.succeeded > 0 {
            return ExitCode::from(4);
        }
        return if batch.general_errors == 0 {
            ExitCode::from(3)
        } else {
            ExitCode::FAILURE
        };
    }
    if error.is::<NonConvergence>() || is_non_convergence(error) {
        ExitCode::from(3)
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustiq_core::calculation::CalculationExecutionError;

    #[test]
    fn incomplete_verification_returns_five() {
        let error =
            Report::new(IncompleteVerification { skipped: 1 }).wrap_err("strict verification");
        assert_eq!(for_error(&error), ExitCode::from(5));
    }

    #[test]
    fn incomplete_batch_codes_cover_all_outcome_combinations() {
        // (successful, non-converged results, execution errors, general errors, code)
        for (succeeded, non_converged, failed, general_errors, expected) in [
            (0, 1, 0, 0, 3),
            (0, 0, 1, 0, 3),
            (0, 1, 1, 0, 3),
            (0, 0, 1, 1, 1),
            (0, 1, 1, 1, 1),
            (0, 0, 2, 1, 1),
            (1, 1, 0, 0, 4),
            (1, 0, 1, 0, 4),
            (1, 0, 1, 1, 4),
            (1, 1, 2, 1, 4),
        ] {
            let error = IncompleteBatch {
                succeeded,
                non_converged,
                failed,
                general_errors,
            }
            .into();
            assert_eq!(for_error(&error), ExitCode::from(expected));
        }
    }

    #[test]
    fn non_convergence_survives_source_and_context_wrappers() {
        let error =
            CalculationExecutionError::from(CalculationError::HfNotConverged { iterations: 1 });
        let report = Report::new(error)
            .with_source_code(miette::NamedSource::new("calculation.toml", "[method.mp2]"))
            .wrap_err("calculation failed");
        assert!(is_non_convergence(&report));
        assert_eq!(for_error(&report), ExitCode::from(3));
    }

    #[test]
    fn cancellation_survives_source_and_context_wrappers() {
        let report = Report::new(CalculationError::from(rustiq_core::cancellation::Cancelled))
            .with_source_code(miette::NamedSource::new("batch.ncl", "[]"));
        assert!(is_cancelled(&report));
        assert_eq!(for_error(&report), ExitCode::from(130));
        let report = Report::new(CalculationExecutionError::from(CalculationError::from(
            rustiq_core::cancellation::Cancelled,
        )))
        .with_source_code(miette::NamedSource::new("batch.ncl", "[]"))
        .wrap_err("calculation failed");
        assert!(is_cancelled(&report));
        assert_eq!(for_error(&report), ExitCode::from(130));
    }

    #[test]
    fn standalone_non_convergence_and_general_errors_have_distinct_codes() {
        assert_eq!(for_error(&NonConvergence.into()), ExitCode::from(3));
        let error = miette::miette!("failed to write calculation report");
        assert!(!is_non_convergence(&error));
        assert_eq!(for_error(&error), ExitCode::FAILURE);
    }
}
