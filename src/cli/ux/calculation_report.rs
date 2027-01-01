use bytesize::ByteSize;
use indicatif::{ProgressBar, ProgressDrawTarget, ProgressStyle};
use std::{
    io::{self, Write},
    time::Duration,
};

use super::{mp2_report::Mp2Reporter, scf_report::ScfReporter};
use rustiq_core::{
    basis::Basis,
    calculation::{
        CalculationEvent, EriCacheAction, EriCacheEvent, EriProgress, HfCalculationResult,
        HfOutcome, Mp2Result, ScfSetupStep,
    },
    config::{HfConfig, ResolvedHfMethod},
};

/// Render scientific notifications; calculation ordering belongs to the core.
#[allow(
    clippy::struct_excessive_bools,
    reason = "Independent presentation options control separate output features"
)]
pub(crate) struct CalculationReporter<W> {
    scf: ScfReporter<W>,
    enabled: bool,
    show_scf: bool,
    error: Option<io::Error>,
    eri_progress: Option<ProgressBar>,
}

impl<W: Write> CalculationReporter<W> {
    pub(crate) fn new(writer: W, enabled: bool, show_scf: bool) -> Self {
        Self {
            scf: ScfReporter::new(writer),
            enabled,
            show_scf,
            error: None,
            eri_progress: None,
        }
    }

    pub(crate) fn take_error(&mut self) -> Option<io::Error> {
        self.error.take()
    }

    fn report(&mut self, write: impl FnOnce(&mut ScfReporter<W>) -> io::Result<()>) {
        if self.enabled && self.error.is_none() {
            self.error = write(&mut self.scf).err();
        }
    }
}

impl<W: Write> CalculationReporter<W> {
    pub(crate) fn on_event(&mut self, event: CalculationEvent<'_>) {
        match event {
            CalculationEvent::BasisStarted => self.on_basis_start(),
            CalculationEvent::BasisReady { basis, elapsed } => self.on_basis_ready(basis, elapsed),
            CalculationEvent::HfStarted { method, config } => self.on_hf_start(method, config),
            CalculationEvent::ScfSetup(step) => self.on_scf_setup_step(step),
            CalculationEvent::ScfIteration(iteration) => {
                if self.show_scf {
                    self.report(|scf| scf.write_iteration(iteration));
                }
            }
            CalculationEvent::HfCompleted(result) => self.on_hf_complete(result),
            CalculationEvent::EriCache(event) => self.on_eri_cache(event),
            CalculationEvent::EriProgress(progress) => self.on_eri_progress(progress),
            CalculationEvent::Mp2Planned(plan) => self.report(|scf| {
                let size = |bytes| ByteSize::b(bytes).display().iec().to_string();
                writeln!(scf.writer_mut(),
                    "{} AO→MO: {} AO, occupied {}/{}, virtual {}/{}, block {}; workspace {} (budget {}), previous dense upper bound {}, resident inputs {}",
                    plan.sector, plan.basis_functions, plan.left_occupied, plan.right_occupied,
                    plan.left_virtual, plan.right_virtual, plan.block_size,
                    size(plan.workspace_bytes), size(plan.budget_bytes),
                    size(plan.dense_workspace_bytes), size(plan.resident_input_bytes))
            }),
            CalculationEvent::Mp2Completed { hf, result } => self.on_mp2_complete(hf, result),
            _ => {}
        }
    }

    fn on_basis_start(&mut self) {
        self.report(|scf| {
            writeln!(
                scf.writer_mut(),
                "{}",
                crate::cli::color::title("Constructing basis functions...")
            )
        });
    }

    fn on_basis_ready(&mut self, basis: &Basis, elapsed: Duration) {
        self.report(|scf| {
            writeln!(
                scf.writer_mut(),
                "{} {} basis functions in {}",
                crate::cli::color::title("Constructed"),
                basis.nbasis(),
                crate::cli::ux::format_duration(elapsed)
            )
        });
    }

    fn on_hf_start(&mut self, method: ResolvedHfMethod, config: &HfConfig) {
        self.report(|scf| {
            let writer = scf.writer_mut();
            writeln!(
                writer,
                "{} {}",
                crate::cli::color::title("Conv"),
                config.convergence_threshold.into_inner()
            )?;
            writeln!(writer, "Max iter: {}", config.max_iterations.get())?;
            writeln!(
                writer,
                "{}",
                crate::cli::color::title("Preparing SCF calculation...")
            )?;
            writeln!(
                writer,
                "{} {method}",
                crate::cli::color::title("Resolved HF method:")
            )
        });
    }

    fn on_scf_setup_step(&mut self, step: ScfSetupStep) {
        self.report(|scf| {
            let writer = scf.writer_mut();
            match step {
                ScfSetupStep::CoreHamiltonian => {
                    writeln!(writer, "  Building one-electron core Hamiltonian...")
                }
                ScfSetupStep::OverlapMatrix => writeln!(writer, "  Building overlap matrix..."),
                ScfSetupStep::OverlapOrthogonalizer => {
                    writeln!(writer, "  Building overlap orthogonalizer...")
                }
                ScfSetupStep::OverlapOrthogonalized(info) => writeln!(
                    writer,
                    "  Overlap effective rank: {}/{} ({} discarded, relative threshold {:.3e})...",
                    info.effective_rank,
                    info.basis_dimension,
                    info.discarded_directions,
                    info.relative_threshold,
                ),
                ScfSetupStep::ElectronRepulsionIntegrals => {
                    writeln!(writer, "  Preparing electron repulsion integrals...")
                }
                ScfSetupStep::InitialDensityGuess => {
                    writeln!(writer, "  Building initial density guess...")
                }
                _ => Ok(()),
            }
        });
    }

    fn on_hf_complete(&mut self, result: &HfOutcome) {
        if self.show_scf {
            self.report(|scf| {
                scf.write_summary(
                    &result.summary().scf,
                    matches!(result, HfOutcome::Converged(_)),
                )
            });
        }
    }

    fn on_eri_progress(&mut self, progress: EriProgress) {
        match progress {
            EriProgress::Started { total } if self.enabled && self.error.is_none() => {
                let bar = ProgressBar::with_draw_target(
                    Some(u64::try_from(total).unwrap_or(u64::MAX)),
                    ProgressDrawTarget::stderr_with_hz(8),
                );
                let style =
                    ProgressStyle::with_template("  AO ERIs [{bar:30}] {percent}% ({pos}/{len})")
                        .expect("static ERI progress template is valid");
                bar.set_style(style);
                bar.tick();
                self.eri_progress = Some(bar);
            }
            EriProgress::Advanced { completed, .. } => {
                if let Some(bar) = &self.eri_progress {
                    bar.set_position(u64::try_from(completed).unwrap_or(u64::MAX));
                }
            }
            EriProgress::Finished { .. } => {
                if let Some(bar) = self.eri_progress.take() {
                    bar.finish();
                }
            }
            EriProgress::Interrupted => {
                if let Some(bar) = self.eri_progress.take() {
                    bar.finish_and_clear();
                }
            }
            _ => {}
        }
    }

    fn on_eri_cache(&mut self, event: EriCacheEvent) {
        self.report(|scf| {
            let target = event.name.unwrap_or(event.fingerprint);
            match event.action {
                EriCacheAction::Hit => {
                    writeln!(scf.writer_mut(), "AO ERI cache: hit {target}")
                }
                EriCacheAction::Stored => {
                    writeln!(scf.writer_mut(), "AO ERI cache: stored as {target}")
                }
                _ => writeln!(
                    scf.writer_mut(),
                    "AO ERI cache: unknown action for {target}"
                ),
            }
        });
    }

    fn on_mp2_complete(&mut self, hf: &HfCalculationResult, result: &Mp2Result) {
        self.report(|scf| {
            let label = match hf.method {
                ResolvedHfMethod::Rhf => "RHF MP2",
                ResolvedHfMethod::Uhf => "UHF MP2",
                _ => "HF MP2",
            };
            Mp2Reporter::new(scf.writer_mut(), label).write_summary(result, &hf.scf)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FailingWriter;
    impl Write for FailingWriter {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed output"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn reporter_retains_output_errors_for_the_cli() {
        let mut reporter = CalculationReporter::new(FailingWriter, true, true);
        reporter.on_event(CalculationEvent::BasisStarted);
        assert_eq!(
            reporter.take_error().unwrap().kind(),
            io::ErrorKind::BrokenPipe
        );
    }

    #[test]
    fn iteration_write_error_stops_output_but_not_calculation() {
        use rustiq_core::{
            basis::BasisFile,
            calculation::{CalculationBuilder, CalculationExecution, ExecutionContext},
            molecules::Geometry,
        };
        struct FailingWriter(usize);
        impl Write for FailingWriter {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                self.0 += 1;
                Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "first write failed",
                ))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let geometry =
            Geometry::from_reader(&include_bytes!("../../../samples/h2/molecule.xyz")[..]).unwrap();
        let basis = BasisFile::from_reader(
            &include_bytes!("../../../crates/rustiq-core/tests/data/sto-3g.json")[..],
        )
        .unwrap();
        let mut reporter = CalculationReporter::new(FailingWriter(0), true, true);
        let mut completed = false;
        let result = CalculationBuilder::new(&geometry, &basis)
            .execute_with_context(
                ExecutionContext::builder()
                    .with_event(|event| {
                        // Exercise the error path formerly owned by ScfReporter first.
                        if matches!(
                            event,
                            CalculationEvent::ScfIteration(_) | CalculationEvent::HfCompleted(_)
                        ) {
                            completed |= matches!(event, CalculationEvent::HfCompleted(_));
                            reporter.on_event(event);
                        }
                    })
                    .build(),
            )
            .unwrap();
        assert!(matches!(
            result.hf,
            rustiq_core::calculation::HfOutcome::Converged(_)
        ));
        assert!(completed);
        assert_eq!(reporter.scf.writer_mut().0, 1);
        assert_eq!(
            reporter.take_error().unwrap().to_string(),
            "first write failed"
        );
    }

    #[test]
    fn eri_progress_finishes_or_clears() {
        for finish in [
            EriProgress::Finished { total: 40 },
            EriProgress::Interrupted,
        ] {
            let mut reporter = CalculationReporter::new(Vec::new(), true, true);
            reporter.on_event(CalculationEvent::EriProgress(EriProgress::Started {
                total: 40,
            }));
            let bar = reporter.eri_progress.as_ref().unwrap().clone();
            reporter.on_event(CalculationEvent::EriProgress(EriProgress::Advanced {
                completed: 20,
                total: 40,
            }));
            assert_eq!(bar.position(), 20);
            reporter.on_event(CalculationEvent::EriProgress(finish));
            assert!(bar.is_finished());
            assert!(reporter.eri_progress.is_none());
        }
    }

    #[test]
    fn json_mode_disables_all_progress_writes() {
        let mut reporter = CalculationReporter::new(FailingWriter, false, true);
        reporter.on_event(CalculationEvent::BasisStarted);
        reporter.on_event(CalculationEvent::HfStarted {
            method: ResolvedHfMethod::Rhf,
            config: &HfConfig::default(),
        });
        reporter.on_event(CalculationEvent::ScfSetup(ScfSetupStep::OverlapMatrix));
        reporter.on_event(CalculationEvent::EriProgress(EriProgress::Started {
            total: 6,
        }));
        reporter.on_event(CalculationEvent::EriProgress(EriProgress::Finished {
            total: 6,
        }));
        assert!(reporter.take_error().is_none());
    }
}
