use crate::cli::ux::diagnostics::with_code;
use rustiq_input::{config::GeometryInput, Input};
use std::{
    fs,
    io::{self, IsTerminal, Read, Write},
    path::PathBuf,
    time::Instant,
};

use clap::{ArgAction, ValueEnum};
use miette::{miette, Diagnostic, IntoDiagnostic, NamedSource, Report, WrapErr};

use super::artifact_session::ArtifactSession;
use super::batch_orchestration::{self, Executable, ExecutionError, ExecutionResult};
use super::calculation_result::{CalculationSummary, CalculationSummaryCollector};
use crate::cli::{
    self, directories,
    exit_status::{self, IncompleteBatch, NonConvergence},
    ux::{
        bat,
        calculation_presentation::{calculation_summary, requested_calculation},
        calculation_report::CalculationReporter,
        json_output,
    },
};
use crate::runfile::parser::parse_runfile;
use rustiq_core::{
    basis::{BasisFile, BasisStore, DensityFittingBasis},
    calculation::{CalculationBuilder, CalculationExecution, ExecutionContext},
    molecules::{Atom, Geometry},
    persistence::{EriCache, RustiQBundle, RustiQData},
};

use super::{CommandResult, Runnable};

#[derive(clap::Args, Debug)] // Allows this structure to be used with Clap
pub struct RunCommand {
    #[command(flatten)]
    output_options: super::OutputOptions,
    /// TOML or Nickel input, or a portable .rustiq bundle to rerun. If omitted, read TOML from standard input.
    pub input: Option<PathBuf>,
    /// Execute Post-HF methods on saved references using a method-only TOML file.
    #[arg(long, value_name = "TOML", requires = "input", conflicts_with_all = ["reuse", "cache_dir", "auto_download", "no_auto_download"])]
    post_scf: Option<PathBuf>,

    /// Select a calculation in the Post-HF input bundle.
    #[command(flatten)]
    calculation_selection: super::bundle_selection::BundleCalculationSelection,

    /// Select a configured Post-HF method. May be repeated.
    #[arg(long = "method", requires = "post_scf", value_name = "METHOD")]
    methods: Vec<String>,

    /// Enable automatic download of basis sets for this execution (the default behavoir is determined by the env variable RUSTIQ_AUTO_DOWNLOAD)
    #[arg(
        long = "auto-download",
        action = ArgAction::SetTrue,
        conflicts_with = "no_auto_download"
    )]
    auto_download: bool,

    /// Disable automatic download of basis sets for this execution (the default behavoir is determined by the env variable RUSTIQ_AUTO_DOWNLOAD)
    #[arg(
        long = "no-auto-download",
        action = ArgAction::SetTrue,
        conflicts_with = "auto_download"
    )]
    no_auto_download: bool,

    /// Select the calculation-result output format. JSON writes only the versioned machine-readable result to stdout.
    #[arg(long, value_enum, default_value_t = CalculationOutputFormat::Text)]
    format: CalculationOutputFormat,

    /// Pretty-print JSON output. Non-Post-HF reports can use syntax highlighting.
    #[arg(long)]
    pretty: bool,

    /// Directory used to cache calculation artifacts for this execution.
    #[arg(long, value_name = "DIR")]
    cache_dir: Option<PathBuf>,

    /// Read-only portable source of reusable scientific artifacts.
    #[arg(long, value_name = "PATH")]
    reuse: Option<PathBuf>,

    /// Write a portable snapshot. With --post-scf, saves the HF reference and applied
    /// method settings. MP2 energies are reported separately.
    #[arg(long, value_name = "PATH")]
    artifact: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum, PartialEq, Eq)]
pub(crate) enum CalculationOutputFormat {
    #[default]
    Text,
    Json,
}

pub(crate) fn validate_run_arguments(matches: &clap::ArgMatches) -> Result<(), clap::Error> {
    let Some(matches) = matches.subcommand_matches("run") else {
        return Ok(());
    };
    let pretty = matches.get_one::<bool>("pretty").copied().unwrap_or(false);
    let format = matches
        .get_one::<CalculationOutputFormat>("format")
        .copied()
        .unwrap_or_default();
    if pretty && format != CalculationOutputFormat::Json {
        return Err(clap::Error::raw(
            clap::error::ErrorKind::ArgumentConflict,
            "--pretty requires --format json",
        ));
    }
    Ok(())
}

#[derive(Debug, thiserror::Error, Diagnostic)]
#[error("failed to write calculation report: {0}")]
#[diagnostic(code(rustiq::run::report_write_failed))]
struct ReportWriteError(#[source] io::Error);

const MISSING_OFFLINE_BASIS_HELP: &str = if cfg!(feature = "online") {
    "Download the basis with `rustiq basis download <basis-name>` or rerun with `--auto-download` in place of `--no-auto-download` if supplied. You can also import a Basis Set Exchange JSON file with `rustiq basis import <file.json>`."
} else {
    "This build has no online download support. Import a Basis Set Exchange JSON file with `rustiq basis import <file.json>`."
};

#[derive(Debug, thiserror::Error, Diagnostic)]
#[error("Basis {name} not found in {store}")]
#[diagnostic(
    code(rustiq::basis::missing_offline),
    help("{MISSING_OFFLINE_BASIS_HELP}")
)]
struct MissingOfflineBasis {
    name: String,
    store: std::path::PathBuf,
    #[label("This basis is missing from the local store")]
    span: Option<miette::SourceSpan>,
}

#[derive(Debug)]
enum CalculationExecutionError {
    Recoverable {
        report: Report,
        metadata: Option<rustiq_input::config::Metadata>,
    },
    FatalInfrastructure(Report),
}

impl ExecutionError for CalculationExecutionError {
    fn is_fatal(&self) -> bool {
        matches!(self, Self::FatalInfrastructure(_))
    }

    fn metadata(&self) -> Option<serde_json::Value> {
        match self {
            Self::Recoverable { metadata, .. } => metadata
                .as_ref()
                .filter(|metadata| !metadata.is_empty())
                .and_then(|metadata| serde_json::to_value(metadata).ok()),
            Self::FatalInfrastructure(_) => None,
        }
    }
}

struct CalculationTask<'a> {
    command: &'a RunCommand,
    artifacts: &'a ArtifactSession,
    parsed: miette::Result<crate::runfile::parser::ParsedRunFile>,
    source_name: &'a str,
    source_content: &'a str,
    batch_position: Option<(usize, usize)>,
}

impl Executable for CalculationTask<'_> {
    type Output = CalculationSummary;
    type Error = CalculationExecutionError;

    fn execute(self) -> Result<Self::Output, Self::Error> {
        let parsed = self
            .parsed
            .map_err(CalculationExecutionError::recoverable)?;
        let metadata = parsed.resolved[0].metadata.clone();
        if let Some((position, total)) = self.batch_position {
            if self.command.format == CalculationOutputFormat::Text {
                let label = display_label(&metadata);
                let label = label.map_or_else(String::new, |label| format!(" — {label}"));
                writeln!(
                    cli::color::stdout(),
                    "\nCalculation {position}/{total}{label}"
                )
                .map_err(ReportWriteError)
                .map_err(CalculationExecutionError::fatal)?;
            }
        }
        let result = self.command.execute_calculation(
            parsed,
            self.source_name,
            self.source_content,
            self.artifacts,
        );
        let result = match result {
            Ok(result) => result,
            Err(mut error) => {
                error.set_metadata(Some(metadata));
                return Err(error);
            }
        };
        if self.batch_position.is_some() {
            if let Err(error) = result.ensure_finite() {
                return Err(CalculationExecutionError::recoverable_with_metadata(
                    error,
                    result.metadata,
                ));
            }
        }
        Ok(result)
    }
}

fn display_label(metadata: &rustiq_input::config::Metadata) -> Option<String> {
    let label = metadata.as_map().get("label")?.as_str()?.trim();
    let label = label
        .chars()
        .filter(|character| !character.is_control())
        .take(120)
        .collect::<String>();
    let label = label.trim();
    (!label.is_empty()).then(|| label.to_owned())
}

struct PortableCalculationTask<'a> {
    command: &'a RunCommand,
    data: RustiQData,
    position: usize,
    total: usize,
}

impl Executable for PortableCalculationTask<'_> {
    type Output = CalculationSummary;
    type Error = CalculationExecutionError;

    fn execute(self) -> Result<Self::Output, Self::Error> {
        if self.command.format == CalculationOutputFormat::Text {
            writeln!(
                cli::color::stdout(),
                "\nCalculation {}/{}",
                self.position,
                self.total
            )
            .map_err(ReportWriteError)
            .map_err(CalculationExecutionError::fatal)?;
        }
        let metadata = self.data.metadata().cloned();
        self.command
            .execute_portable_calculation(self.data)
            .map_err(|mut error| {
                if let Some(metadata) = metadata {
                    error.set_metadata(serde_json::from_value(metadata).ok());
                }
                error
            })
    }
}

impl CalculationExecutionError {
    fn recoverable(error: impl Into<Report>) -> Self {
        Self::Recoverable {
            report: with_code(error.into(), "rustiq::run::calculation_failed"),
            metadata: None,
        }
    }
    fn recoverable_with_metadata(
        error: impl Into<Report>,
        metadata: rustiq_input::config::Metadata,
    ) -> Self {
        Self::Recoverable {
            report: with_code(error.into(), "rustiq::run::calculation_failed"),
            metadata: Some(metadata),
        }
    }
    fn fatal(error: impl Into<Report>) -> Self {
        Self::FatalInfrastructure(error.into())
    }
    fn report(&self) -> &Report {
        match self {
            Self::Recoverable { report, .. } | Self::FatalInfrastructure(report) => report,
        }
    }

    fn into_report(self) -> Report {
        match self {
            Self::Recoverable { report, .. } | Self::FatalInfrastructure(report) => report,
        }
    }

    fn set_metadata(&mut self, value: Option<rustiq_input::config::Metadata>) {
        if let Self::Recoverable { metadata, .. } = self {
            *metadata = value;
        }
    }
}

impl RunCommand {
    #[cfg(feature = "online")]
    fn resolve_auto_download(&self) -> bool {
        if self.auto_download {
            true
        } else if self.no_auto_download {
            false
        } else {
            cli::env::auto_download_value()
        }
    }

    #[cfg_attr(
        not(feature = "online"),
        allow(
            clippy::unused_self,
            reason = "Online builds use the command download flags; offline builds share the same resolver"
        )
    )]
    fn resolve_basis(
        &self,
        name: &str,
        span: Option<miette::SourceSpan>,
    ) -> miette::Result<BasisFile> {
        let basis_store = directories::basis_store();

        cfg_if::cfg_if! {
            if #[cfg(feature = "online")] {
                if self.resolve_auto_download() {
                    Self::get_basis_online(&basis_store, name)
                } else {
                    Self::get_basis_offline(&basis_store, name, span)
                }
            } else {
                Self::get_basis_offline(&basis_store, name, span)
            }
        }
    }

    #[cfg(feature = "online")]
    fn get_basis_online(store: &BasisStore, name: &str) -> miette::Result<BasisFile> {
        store
            .get_or_download(name)
            .into_diagnostic()
            .map_err(|report| with_code(report, "rustiq::basis::resolve_failed"))
    }

    fn get_basis_offline(
        store: &BasisStore,
        name: &str,
        span: Option<miette::SourceSpan>,
    ) -> miette::Result<BasisFile> {
        store
            .get(name)
            .into_diagnostic()
            .map_err(|report| with_code(report, "rustiq::basis::resolve_failed"))?
            .ok_or_else(|| {
                MissingOfflineBasis {
                    name: name.to_owned(),
                    store: store.path().to_path_buf(),
                    span,
                }
                .into()
            })
    }
}

impl Runnable for RunCommand {
    fn run(&self) -> CommandResult {
        crate::cancellation::install()?;
        if let Some(config) = &self.post_scf {
            return super::post_scf::run(
                self.input.as_deref(),
                config,
                self.calculation_selection.calculation,
                &self.methods,
                (self.artifact.as_deref(), self.output_options.force),
                (self.format, self.pretty),
            );
        }
        let json_output = self.format == CalculationOutputFormat::Json;
        if let Some(path) = self.input.as_ref().filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("rustiq"))
        }) {
            return self.run_portable_input(path, json_output);
        }
        let artifacts = ArtifactSession::open(
            self.reuse.as_deref(),
            self.artifact.as_deref(),
            self.output_options.force,
        )?;
        if !json_output {
            cli::ux::print_startup_banner().into_diagnostic()?;
        }
        let (source_name, source_content) = if let Some(path_toml) = &self.input {
            let content = fs::read_to_string(path_toml)
                .into_diagnostic()
                .wrap_err_with(|| format!("failed to read input {}", path_toml.display()))
                .map_err(|report| with_code(report, "rustiq::run::input_read_failed"))?;
            (path_toml.display().to_string(), content)
        } else {
            let mut content = String::new();
            io::stdin()
                .read_to_string(&mut content)
                .into_diagnostic()
                .wrap_err("failed to read calculation input from stdin")
                .map_err(|report| with_code(report, "rustiq::run::input_read_failed"))?;
            ("<stdin>".to_string(), content)
        };
        let nickel = self
            .input
            .as_ref()
            .and_then(|path| path.extension())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("ncl"));
        if !nickel {
            let parsed = parse_runfile(source_name.clone(), &source_content)?;
            return self.execute_single(
                parsed,
                &source_name,
                &source_content,
                json_output,
                &artifacts,
            );
        }
        let resolved = crate::runfile::parser::parse_nickel(&source_name, &source_content)?;
        if resolved.len() == 1 {
            let calculation = resolved.into_iter().next().ok_or_else(|| {
                miette!(
                    code = "rustiq::run::empty_study",
                    "validated Nickel input unexpectedly contained no calculations"
                )
            })?;
            let parsed = crate::runfile::parser::parsed_calculation(calculation)?;
            return self.execute_single(
                parsed,
                &source_name,
                &source_content,
                json_output,
                &artifacts,
            );
        }
        self.execute_batch(
            resolved,
            &source_name,
            &source_content,
            json_output,
            &artifacts,
        )
    }
}

impl RunCommand {
    fn run_portable_input(&self, path: &std::path::Path, json_output: bool) -> CommandResult {
        if self.reuse.is_some() {
            return Err(miette!(code = "rustiq::run::portable_input_reuse", "--reuse cannot be combined with a .rustiq input; the input archive already supplies reusable artifacts"));
        }
        if self.artifact.is_some() {
            return Err(miette!(
                code = "rustiq::run::portable_input_artifact",
                "--artifact is not supported when rerunning a .rustiq input"
            ));
        }
        if self.cache_dir.is_some() {
            return Err(miette!(
                code = "rustiq::run::portable_input_cache_dir",
                "--cache-dir is not supported when rerunning a .rustiq input"
            ));
        }
        if self.auto_download || self.no_auto_download {
            return Err(miette!(
                code = "rustiq::run::portable_input_download",
                "basis download options are not supported when rerunning a .rustiq input"
            ));
        }
        if !json_output {
            cli::ux::print_startup_banner().into_diagnostic()?;
        }
        let bundle = RustiQBundle::open(path)
            .into_diagnostic()
            .map_err(|report| with_code(report, "rustiq::artifact::open_failed"))?;
        let calculations = bundle.into_calculations();
        if calculations.len() == 1 {
            let data = calculations.into_iter().next().ok_or_else(|| {
                miette!(
                    code = "rustiq::run::empty_bundle",
                    "portable archive unexpectedly contained no calculations"
                )
            })?;
            return self.execute_portable_single(data, json_output);
        }
        self.execute_portable_batch(calculations, json_output)
    }

    fn execute_portable_single(&self, data: RustiQData, json_output: bool) -> CommandResult {
        let result = self
            .execute_portable_calculation(data)
            .map_err(CalculationExecutionError::into_report)?;
        result.ensure_finite()?;
        if json_output {
            json_output::print_calculation(&result, self.pretty)?;
        }
        crate::cancellation::check()?;
        Self::check_convergence(&result)
    }

    fn check_convergence(result: &CalculationSummary) -> CommandResult {
        if result.is_converged() {
            Ok(())
        } else {
            Err(NonConvergence.into())
        }
    }

    fn execute_portable_batch(
        &self,
        calculations: Vec<RustiQData>,
        json_output: bool,
    ) -> CommandResult {
        let total = calculations.len();
        let tasks =
            calculations
                .into_iter()
                .enumerate()
                .map(|(index, data)| PortableCalculationTask {
                    command: self,
                    data,
                    position: index + 1,
                    total,
                });
        self.execute_campaign(tasks, json_output, None)
    }

    fn execute_portable_calculation(
        &self,
        data: RustiQData,
    ) -> Result<CalculationSummary, CalculationExecutionError> {
        let metadata = data.metadata().cloned();
        let prepared = data
            .prepare_calculation()
            .into_diagnostic()
            .map_err(|report| with_code(report, "rustiq::run::portable_prepare_failed"))
            .map_err(CalculationExecutionError::recoverable)?;
        let show_scf = true;
        let json_output = self.format == CalculationOutputFormat::Json;
        let mut collector = CalculationSummaryCollector::default();
        {
            let stdout = cli::color::stdout();
            let progress = !json_output && std::io::stderr().is_terminal();
            let mut reporter = CalculationReporter::new(stdout.lock(), !json_output, show_scf);
            let context = ExecutionContext::builder()
                .with_token(crate::cancellation::TOKEN_SOURCE.token())
                .with_event(|event| {
                    collector.on_event(&event);
                    reporter.on_event(event);
                })
                .with_progress(progress)
                .build();
            let outcome = prepared.execute_with_context(context);
            if let Some(error) = reporter.take_error() {
                return Err(CalculationExecutionError::fatal(ReportWriteError(error)));
            }
            outcome
                .map_err(Report::new)
                .map_err(CalculationExecutionError::recoverable)?
        };
        let mut output = collector.finish();
        if let Some(metadata) = metadata {
            output.metadata = serde_json::from_value(metadata)
                .into_diagnostic()
                .map_err(CalculationExecutionError::recoverable)?;
        }
        output.set_integral_request(prepared.request());
        output
            .ensure_finite()
            .map_err(CalculationExecutionError::recoverable)?;
        Ok(output)
    }

    fn execute_single(
        &self,
        parsed: crate::runfile::parser::ParsedRunFile,
        source_name: &str,
        source_content: &str,
        json_output: bool,
        artifacts: &ArtifactSession,
    ) -> CommandResult {
        let result = CalculationTask {
            command: self,
            artifacts,
            parsed: Ok(parsed),
            source_name,
            source_content,
            batch_position: None,
        }
        .execute()
        .map_err(CalculationExecutionError::into_report)?;
        result.ensure_finite()?;
        let publication = artifacts.publish();
        if json_output {
            json_output::print_calculation(&result, self.pretty)?;
        }
        publication?;
        crate::cancellation::check()?;
        Self::check_convergence(&result)
    }

    fn execute_batch(
        &self,
        resolved: Input,
        source_name: &str,
        source_content: &str,
        json_output: bool,
        artifacts: &ArtifactSession,
    ) -> CommandResult {
        let total = resolved.len();
        let tasks = resolved
            .into_iter()
            .enumerate()
            .map(|(index, calculation)| CalculationTask {
                command: self,
                artifacts,
                parsed: crate::runfile::parser::parsed_calculation(calculation),
                source_name,
                source_content,
                batch_position: Some((index + 1, total)),
            });
        self.execute_campaign(tasks, json_output, Some(artifacts))
    }

    fn execute_campaign<I, Item>(
        &self,
        tasks: I,
        json_output: bool,
        artifacts: Option<&ArtifactSession>,
    ) -> CommandResult
    where
        I: IntoIterator<Item = Item>,
        Item: Executable<Output = CalculationSummary, Error = CalculationExecutionError>,
    {
        let campaign =
            batch_orchestration::execute_batch(tasks, crate::cancellation::TOKEN_SOURCE.token())
                .map_err(CalculationExecutionError::into_report)?;
        let summary = campaign.summary();
        let publication = if summary.failed == 0 || crate::cancellation::TOKEN_SOURCE.is_cancelled()
        {
            artifacts.map_or(Ok(()), ArtifactSession::publish)
        } else {
            Ok(())
        };
        self.report_campaign(&campaign, json_output)?;
        publication?;
        crate::cancellation::check()?;
        if summary.failed + summary.non_converged > 0 {
            let general_errors = campaign.results.iter().filter(|outcome| {
                matches!(outcome, Err(error) if !exit_status::is_non_convergence(error.report()))
            }).count();
            return Err(IncompleteBatch {
                succeeded: summary.succeeded,
                non_converged: summary.non_converged,
                failed: summary.failed,
                general_errors,
            }
            .into());
        }
        Ok(())
    }

    fn report_campaign(
        &self,
        campaign: &batch_orchestration::CampaignResult<
            CalculationSummary,
            CalculationExecutionError,
        >,
        json_output: bool,
    ) -> CommandResult {
        if json_output {
            return json_output::print_campaign(
                campaign,
                self.pretty,
                CalculationExecutionError::report,
            );
        }
        let mut cancelled = 0;
        for (index, outcome) in campaign.results.iter().enumerate() {
            if let Err(error) = outcome {
                if exit_status::is_cancelled(error.report()) {
                    cancelled += 1;
                    continue;
                }
                writeln!(
                    io::stderr().lock(),
                    "Calculation {}: {:?}",
                    index + 1,
                    error.report()
                )
                .into_diagnostic()?;
            }
        }
        let summary = campaign.summary();
        let mut stdout = cli::color::stdout().lock();
        write!(
            stdout,
            "\nBatch: {} succeeded, {} non-converged, {} failed",
            summary.succeeded,
            summary.non_converged,
            summary.failed - cancelled
        )
        .into_diagnostic()?;
        if cancelled > 0 {
            write!(stdout, ", {cancelled} cancelled").into_diagnostic()?;
        }
        writeln!(stdout).into_diagnostic()
    }
}

impl RunCommand {
    #[allow(
        clippy::too_many_lines,
        reason = "Keep preparation and execution in their scientific order"
    )]
    fn execute_calculation(
        &self,
        parsed: crate::runfile::parser::ParsedRunFile,
        source_name: &str,
        source_content: &str,
        artifacts: &ArtifactSession,
    ) -> Result<CalculationSummary, CalculationExecutionError> {
        let json_output = self.format == CalculationOutputFormat::Json;
        let run = parsed
            .resolved
            .single_calculation()
            .into_diagnostic()
            .map_err(CalculationExecutionError::recoverable)?;
        let (molecule_path, geom, geometry_source) = match &run.molecule.geometry {
            GeometryInput::Path(_) => {
                let path = run.resource_path(self.input.as_deref());
                let source = fs::read_to_string(&path)
                    .into_diagnostic()
                    .wrap_err_with(|| format!("failed to read geometry {}", path.display()))
                    .map_err(|report| with_code(report, "rustiq::run::geometry_read_failed"))
                    .map_err(CalculationExecutionError::recoverable)?;
                let geometry = Geometry::from_source(path.display().to_string(), &source)
                    .map_err(Report::new)
                    .map_err(CalculationExecutionError::recoverable)?;
                (path, geometry, Some(source))
            }
            GeometryInput::Inline(inline) => {
                let atoms = inline
                    .atoms
                    .iter()
                    .map(|atom| {
                        let (element, coordinates) = atom
                            .components()
                            .map_err(|error| miette!("invalid inline atom: {error}"))?;
                        let element = element
                            .as_str()
                            .map_or_else(|| element.to_string(), str::to_owned);
                        let element =
                            rustiq_core::molecules::element_parser::parse_element(&element)
                                .into_diagnostic()?;
                        let coordinate = |index: usize| {
                            coordinates[index].as_f64().ok_or_else(|| {
                                miette!("inline atom coordinates must be finite numbers")
                            })
                        };
                        Ok(Atom::new(
                            element,
                            nalgebra::Point3::new(coordinate(0)?, coordinate(1)?, coordinate(2)?),
                        ))
                    })
                    .collect::<miette::Result<Vec<_>>>()
                    .map_err(CalculationExecutionError::recoverable)?;
                // The runfile is the original source. The portable request and
                // resolved snapshots already retain the exact coordinates.
                (
                    PathBuf::from("<inline geometry>"),
                    Geometry::new(inline.comment.clone(), atoms),
                    None,
                )
            }
        };
        if !json_output {
            let mut stdout = cli::color::stdout();
            writeln!(stdout, "{}", cli::color::title("Loading basis set..."))
                .map_err(ReportWriteError)
                .map_err(CalculationExecutionError::fatal)?;
        }
        let step_start = Instant::now();
        let basis_file = self
            .resolve_basis(&run.basis.name, parsed.basis_name_span)
            .map_err(|error| {
                let error = if error.is::<MissingOfflineBasis>() && parsed.basis_name_span.is_some()
                {
                    error.with_source_code(NamedSource::new(source_name, source_content.to_owned()))
                } else {
                    error
                };
                CalculationExecutionError::recoverable(error)
            })?;
        if !json_output {
            let mut stdout = cli::color::stdout();
            writeln!(
                stdout,
                "{} {:?}",
                cli::color::value(basis_file.name()),
                basis_file.function_types()
            )
            .map_err(ReportWriteError)
            .map_err(CalculationExecutionError::fatal)?;
            writeln!(
                stdout,
                "{} {}",
                cli::color::title("Basis file loaded in"),
                crate::cli::ux::format_duration(step_start.elapsed())
            )
            .map_err(ReportWriteError)
            .map_err(CalculationExecutionError::fatal)?;
        }
        let representation = &parsed.integral_config.representation;
        let density_fitting = match &representation.value {
            rustiq_core::config::IntegralRepresentation::DensityFitting(config) => {
                let file = self
                    .resolve_basis(&config.auxiliary_basis, parsed.auxiliary_basis_span)
                    .map_err(CalculationExecutionError::recoverable)?;
                Some(file)
            }
            _ => None,
        };
        let auxiliary = density_fitting
            .as_ref()
            .map(DensityFittingBasis::for_jk)
            .transpose()
            .map_err(Report::new)
            .map_err(CalculationExecutionError::recoverable)?;
        if !json_output {
            if let Some(file) = &density_fitting {
                writeln!(
                    cli::color::stdout(),
                    "Density fitting auxiliary basis: {}",
                    cli::color::value(file.name()),
                )
                .map_err(ReportWriteError)
                .map_err(CalculationExecutionError::fatal)?;
            }
        }
        let representation_span = representation.span;
        let show_scf = true;
        let mut calculation = CalculationBuilder::new(&geom, &basis_file)
            .with_basis_label(&run.basis.name)
            .with_molecule_config(parsed.molecule_config)
            .with_integrals(parsed.integral_config)
            .with_mp2(parsed.mp2_config);
        if let Some(value) = auxiliary {
            calculation.density_fitting(rustiq_core::config::Located {
                value,
                span: representation_span,
            });
        }
        let calculation = if run.cache.enabled {
            let cache_root = self
                .cache_dir
                .clone()
                .unwrap_or_else(cli::directories::cache_path);
            calculation.with_eri_cache(EriCache::new(cache_root))
        } else {
            calculation
        };
        let calculation = if let Some(hf_config) = parsed.hf_config {
            calculation.with_hf(hf_config)
        } else {
            calculation
        };
        let prepared = {
            let stdout = cli::color::stdout();
            let mut reporter = CalculationReporter::new(stdout.lock(), !json_output, show_scf);
            let context = ExecutionContext::builder()
                .with_token(crate::cancellation::TOKEN_SOURCE.token())
                .with_event(|event| {
                    reporter.on_event(event);
                })
                .build();
            let prepared = calculation.prepare_with_context(context);
            if let Some(error) = reporter.take_error() {
                return Err(CalculationExecutionError::fatal(ReportWriteError(error)));
            }
            prepared
                .map_err(|error| with_input_source(error, source_name, source_content))
                .map_err(CalculationExecutionError::recoverable)?
        };
        let (prepared, mut artifact_report) = artifacts
            .prepare(prepared)
            .map_err(CalculationExecutionError::recoverable)?;
        if !json_output {
            let requested = requested_calculation(prepared.request(), run.cache.enabled)
                .into_diagnostic()
                .map_err(CalculationExecutionError::recoverable)?;
            {
                let mut stdout = cli::color::stdout();
                writeln!(
                    stdout,
                    "\n{}",
                    cli::color::title("Requested calculation (canonical TOML)")
                )
                .map_err(ReportWriteError)
                .map_err(CalculationExecutionError::fatal)?;
            }
            bat::print_toml(&requested.toml);
            {
                let mut stdout = cli::color::stdout();
                writeln!(
                    stdout,
                    "\n{}",
                    cli::color::title(format!(
                        "Requested geometry (canonical XYZ, {})",
                        requested.units
                    ))
                )
                .map_err(ReportWriteError)
                .map_err(CalculationExecutionError::fatal)?;
            }
            bat::print_xyz(&requested.xyz);
            writeln!(
                cli::color::stdout(),
                "\n{}",
                calculation_summary(&prepared, &molecule_path)
            )
            .map_err(ReportWriteError)
            .map_err(CalculationExecutionError::fatal)?;
        }
        let mut collector = CalculationSummaryCollector::default();
        let result = {
            let stdout = cli::color::stdout();
            let progress = !json_output && std::io::stderr().is_terminal();
            let mut reporter = CalculationReporter::new(stdout.lock(), !json_output, show_scf);
            let context = ExecutionContext::builder()
                .with_token(crate::cancellation::TOKEN_SOURCE.token())
                .with_event(|event| {
                    collector.on_event(&event);
                    if let Some(report) = &mut artifact_report {
                        report.on_event(&event);
                    }
                    reporter.on_event(event);
                })
                .with_progress(progress)
                .build();
            let outcome = prepared.execute_with_context(context);
            if let Some(error) = reporter.take_error() {
                return Err(CalculationExecutionError::fatal(ReportWriteError(error)));
            }
            outcome
                .map_err(|error| with_input_source(error, source_name, source_content))
                .map_err(CalculationExecutionError::recoverable)?
        };
        let mut output = collector.finish();
        output.metadata.clone_from(&run.metadata);
        output.set_integral_request(prepared.request());
        output
            .ensure_finite()
            .map_err(CalculationExecutionError::recoverable)?;
        let geometry_source_name = molecule_path.display().to_string();
        artifacts
            .retain(
                &prepared,
                &result,
                &run.metadata,
                std::iter::once((source_name, source_content.as_bytes())).chain(
                    geometry_source
                        .as_ref()
                        .map(|source| (geometry_source_name.as_str(), source.as_bytes())),
                ),
            )
            .map_err(CalculationExecutionError::recoverable)?;
        if let Some(report) = artifact_report {
            if !json_output {
                writeln!(
                    cli::color::stdout(),
                    "Artifact {}: {}; origin {}{}",
                    report.name,
                    report.decision,
                    report.origin,
                    report
                        .source_index
                        .map_or_else(String::new, |index| format!("; source index {index}"))
                )
                .map_err(ReportWriteError)
                .map_err(CalculationExecutionError::fatal)?;
            }
            output.artifacts = Some(vec![report]);
        }
        Ok(output)
    }
}

fn with_source<E>(error: E, source: &NamedSource<String>) -> Report
where
    E: Diagnostic + Send + Sync + 'static,
{
    Report::new(error).with_source_code(source.clone())
}

fn with_input_source<E>(error: E, name: &str, content: &str) -> Report
where
    E: Diagnostic + Send + Sync + 'static,
{
    let source = NamedSource::new(name, content.to_owned());
    with_source(error, &source)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "online")]
    use rstest::rstest;

    #[test]
    fn metadata_label_is_optional_trimmed_and_terminal_safe() {
        let metadata = rustiq_input::config::Metadata::from_value(serde_json::json!({
            "label": "  H2\nscan\u{001b}[31m  "
        }))
        .unwrap();
        assert_eq!(display_label(&metadata).as_deref(), Some("H2scan[31m"));
        assert_eq!(
            display_label(&rustiq_input::config::Metadata::default()),
            None
        );
    }

    #[test]
    fn memory_discovery_failure_keeps_its_actionable_message_and_span() {
        use rustiq_core::{
            calculation::{CalculationError, Mp2Error},
            config::MemoryDiscoveryError,
        };
        let source = "[method.mp2]\nmemory_limit = '75%'\n";
        let span = (source.find("'75%'").unwrap(), "'75%'".len()).into();
        let error = CalculationError::Mp2 {
            error: Mp2Error::MemoryDiscovery(MemoryDiscoveryError { percentage: 75 }),
            span: Some(span),
        };
        let report = with_input_source(error, "input.toml", source);
        let mut rendered = String::new();
        miette::GraphicalReportHandler::new_themed(miette::GraphicalTheme::none())
            .render_report(&mut rendered, report.as_ref())
            .unwrap();
        for message in [
            "75% memory limit",
            "Set a fixed byte limit",
            "MP2 memory limit",
            "input.toml",
        ] {
            assert!(rendered.contains(message), "{rendered}");
        }
    }

    #[test]
    fn test_parse_runfile_reports_toml_span() {
        let result = parse_runfile("calculation.toml".to_string(), "hf = \"not a table\"");

        let err = result.unwrap_err();
        assert!(format!("{err:?}").contains("nickel"));
    }

    #[cfg(feature = "online")]
    #[rstest]
    #[case::unset(None, false)]
    #[case::one(Some("1"), true)]
    #[case::true_lower(Some("true"), true)]
    #[case::true_upper(Some("TRUE"), true)]
    #[case::true_mixed(Some("TrUe"), true)]
    #[case::zero(Some("0"), false)]
    #[case::false_lower(Some("false"), false)]
    #[case::false_upper(Some("FALSE"), false)]
    #[case::false_mixed(Some("FaLsE"), false)]
    #[case::garbage(Some("yes"), false)]
    fn test_resolve_auto_download_reads_env_values(
        #[case] value: Option<&str>,
        #[case] expected: bool,
    ) {
        temp_env::with_var("RUSTIQ_AUTO_DOWNLOAD", value, || {
            let command = RunCommand {
                input: None,
                post_scf: None,
                calculation_selection:
                    super::super::bundle_selection::BundleCalculationSelection::default(),
                methods: Vec::new(),
                auto_download: false,
                no_auto_download: false,
                format: CalculationOutputFormat::Text,
                pretty: false,
                cache_dir: None,
                reuse: None,
                artifact: None,
                output_options: crate::cli::commands::OutputOptions::default(),
            };

            assert_eq!(command.resolve_auto_download(), expected);
        });
    }

    #[cfg(feature = "online")]
    #[test]
    fn test_resolve_auto_download_prefers_cli_flags_over_env() {
        temp_env::with_var("RUSTIQ_AUTO_DOWNLOAD", Some("false"), || {
            let command = RunCommand {
                input: None,
                post_scf: None,
                calculation_selection:
                    super::super::bundle_selection::BundleCalculationSelection::default(),
                methods: Vec::new(),
                auto_download: true,
                no_auto_download: false,
                format: CalculationOutputFormat::Text,
                pretty: false,
                cache_dir: None,
                reuse: None,
                artifact: None,
                output_options: crate::cli::commands::OutputOptions::default(),
            };

            assert!(command.resolve_auto_download());
        });

        temp_env::with_var("RUSTIQ_AUTO_DOWNLOAD", Some("true"), || {
            let command = RunCommand {
                input: None,
                post_scf: None,
                calculation_selection:
                    super::super::bundle_selection::BundleCalculationSelection::default(),
                methods: Vec::new(),
                auto_download: false,
                no_auto_download: true,
                format: CalculationOutputFormat::Text,
                pretty: false,
                cache_dir: None,
                reuse: None,
                artifact: None,
                output_options: crate::cli::commands::OutputOptions::default(),
            };

            assert!(!command.resolve_auto_download());
        });
    }

    #[cfg(feature = "online")]
    #[test]
    fn test_resolve_auto_download_defaults_to_false_when_unset_and_no_flags_are_present() {
        temp_env::with_var("RUSTIQ_AUTO_DOWNLOAD", Option::<&str>::None, || {
            let command = RunCommand {
                input: None,
                post_scf: None,
                calculation_selection:
                    super::super::bundle_selection::BundleCalculationSelection::default(),
                methods: Vec::new(),
                auto_download: false,
                no_auto_download: false,
                format: CalculationOutputFormat::Text,
                pretty: false,
                cache_dir: None,
                reuse: None,
                artifact: None,
                output_options: crate::cli::commands::OutputOptions::default(),
            };

            assert!(!command.resolve_auto_download());
        });
    }
}
