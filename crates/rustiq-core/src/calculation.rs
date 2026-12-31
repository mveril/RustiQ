//! Frontend-independent HF execution and optional MP2 correlation.
//!
//! [`CalculationBuilder`] validates options, converts coordinates to Bohr, builds
//! the basis and orchestrates HF/MP2. Its prepared inputs can be reused.
//! [`PreparedCalculation::run_hf`] produces an owned [`HfOutcome`]. Its converged
//! variant contains an [`AnyHfSolution<Converged>`] reusable for MP2.
//! Execution errors retain completed HF output. File loading remains with the caller.
//!
//! # Self-consistent field
//!
//! In the AO basis, restricted HF uses the closed-shell density and Fock matrix
//!
//! <div>
//! $$
//! P_{\mu\nu}=2\sum_{i\in\mathrm{occ}}C_{\mu i}C_{\nu i},\qquad
//! F_{\mu\nu}=H^{\mathrm{core}}_{\mu\nu}
//! +\sum_{\lambda\sigma}P_{\lambda\sigma}
//! \left[(\mu\nu\mid\lambda\sigma)
//! -\tfrac12(\mu\sigma\mid\lambda\nu)\right].
//! $$
//! </div>
//!
//! Unrestricted HF has one density per spin, without the factor of two:
//!
//! <div>
//! $$
//! P^s_{\mu\nu}=\sum_{i\in\mathrm{occ}(s)}C^s_{\mu i}C^s_{\nu i},\qquad
//! F^s_{\mu\nu}=H^{\mathrm{core}}_{\mu\nu}
//! +\sum_{\lambda\sigma}(P^\alpha+P^\beta)_{\lambda\sigma}
//! (\mu\nu\mid\lambda\sigma)
//! -\sum_{\lambda\sigma}P^s_{\lambda\sigma}
//! (\mu\sigma\mid\lambda\nu),\quad s\in\{\alpha,\beta\}.
//! $$
//! </div>
//!
//! The Roothaan--Hall equations are $FC=SC\varepsilon$ (one per spin for UHF).
//! Both the change in electronic energy and the norm of the commutator
//! $FPS-SPF$ must be below the configured convergence threshold. The reported
//! total HF energy adds the nuclear repulsion to the electronic energy.
//!
//! With DIIS enabled, RHF rejects energy-increasing proposals beyond roundoff,
//! clears the DIIS history, and applies optimal damping to a fresh physical
//! Roothaan--Hall step. The mixing fraction minimizes the exact quadratic RHF
//! energy along the density segment. Intermediate densities may have fractional
//! occupations; convergence requires an unmixed occupied-orbital density before
//! final canonicalization. See [Cances and Le Bris](https://cermics.enpc.fr/cermics-rapports-recherche/1999/CERMICS-1999/CERMICS-1999-184.pdf)
//! for the optimal damping approach.
//!
//! The overlap eigendecomposition $S=U\Lambda U^\mathsf{T}$ gives an AO
//! orthogonalizer $X$ satisfying $X^\mathsf{T}SX=I$. With full rank, the code
//! uses symmetric orthogonalization $X=U\Lambda^{-1/2}U^\mathsf{T}$; when
//! eigenvalues fall below the configured relative cutoff, it retains only the
//! corresponding well-conditioned eigenvectors (canonical orthogonalization).
//!
//! # Second-order correlation
//!
//! From converged canonical RHF orbitals, the correlation correction is
//!
//! <div>
//! $$
//! E_\mathrm{MP2}=\sum_{ij\in\mathrm{occ}}\sum_{ab\in\mathrm{virt}}
//! \frac{(ia\mid jb)\bigl[2(ia\mid jb)-(ib\mid ja)\bigr]}
//! {\varepsilon_i+\varepsilon_j-\varepsilon_a-\varepsilon_b}.
//! $$
//! </div>
//!
//! The occupied sums exclude frozen orbitals. UHF MP2 uses separate same-spin
//! and opposite-spin contributions. [`Mp2Result::correlation_energy`] is the
//! correction alone, and [`Mp2Result::electronic_energy`] is the HF electronic
//! energy plus that correction. Add the HF nuclear-repulsion energy to obtain
//! total MP2 energy.

use miette::{Diagnostic, SourceSpan};
use thiserror::Error;

mod setup_error;
pub use setup_error::HfSetupError;
mod solution;
pub use crate::config::{RestrictedMethod, UnrestrictedMethod};
use crate::scf::hf::result::ScfOutcome;
pub use crate::scf::hf::{
    reference::{
        HfReference, MoCoefficients, Occupations, OrbitalEnergies, Restricted, RestrictedOpenShell,
        RohfMethod, Unrestricted,
    },
    spin::Spin,
};
pub use solution::{
    AnyHfSolution, CalculationExecutionError, Converged, HfMethodDescriptor, HfOutcome,
    HfReferenceKind, HfReferenceMismatch, HfSolution, Mp2Calculation, RhfSolution, RohfSolution,
    ScfMethod, ScfSolution, UhfSolution, Unconverged,
};
mod artifact_reuse;
mod builder;
mod execution;
mod prepared_calculation;
mod request;
use crate::basis::{Basis, BasisError};
use crate::cancellation::CancellationToken;
pub use crate::eri::EriError;
pub use crate::mp2::Mp2Sector;
#[cfg(feature = "density-fitting")]
pub use crate::scf::hf::density_fitting::DensityFittingError;
use crate::scf::hf::{setup::ScfSetupError, uhf::UhfSetupError};
pub use crate::scf::iteration::ScfIteration;
pub use crate::{
    mp2::{Mp2Error, Mp2Result},
    scf::hf::{
        density_guess::DensityGuessError,
        diis::DiisError,
        energy_details::ScfEnergyDetails,
        numerical_error::NumericalError,
        orthogonalization::OrthogonalizationInfo,
        result::{ScfResult, ScfSetupTimings, ScfTimings, SpinDiagnostics},
        setup::ScfSetupStep,
    },
};
pub use builder::CalculationBuilder;
pub use execution::{
    ArtifactReuseDecision, ArtifactReuseEvent, CalculationEvent, CalculationExecution,
    CalculationResult, EriCacheAction, EriCacheEvent, EriProgress, ExecutionContext,
    ExecutionContextBuilder, HfCalculationResult, Mp2MemoryPlan,
};
pub use prepared_calculation::PreparedCalculation;
pub use request::CalculationRequest;

use crate::{
    config::{
        HfConfig, HfConfigError, HfMethodResolutionError, IntegralConfig, MoleculeConfigError,
        Mp2Config, ResolvedHfMethod,
    },
    molecules::{Molecule, MoleculeError},
    mp2,
    persistence::EriCache,
    scf::hf::{
        rhf::RhfCalculation,
        setup::{prepare_configured_scf_setup, ScfPreparationError},
        uhf::{alpha_beta_occupied_orbitals, UhfCalculation},
    },
};

/// Typed errors with optional input locations, but no source text or renderer.
#[derive(Debug, Error, Diagnostic)]
#[non_exhaustive]
pub enum CalculationError {
    #[error("an auxiliary basis file can only be supplied for density fitting")]
    #[diagnostic(code(rustiq::calculation::unexpected_auxiliary_basis))]
    UnexpectedAuxiliaryBasis,
    #[error("density fitting requires an auxiliary basis file")]
    MissingAuxiliaryBasis,
    #[error("density fitting requires a nonempty auxiliary basis name")]
    InvalidAuxiliaryBasisName,
    #[error("direct density fitting is unsupported")]
    #[diagnostic(code(rustiq::calculation::integral_strategy))]
    UnsupportedIntegralStrategy {
        #[label("requested integral strategy")]
        span: Option<SourceSpan>,
    },
    /// A cooperative cancellation request was acknowledged.
    #[error(transparent)]
    #[diagnostic(code(rustiq::calculation::cancelled))]
    Cancelled(#[from] crate::cancellation::Cancelled),
    #[error(transparent)]
    #[diagnostic(code(rustiq::calculation::basis))]
    Basis(#[from] BasisError),
    #[error("{error}")]
    #[diagnostic(code(rustiq::calculation::molecule))]
    Molecule {
        #[source]
        error: MoleculeError,
        #[label("molecular charge")]
        charge_span: Option<SourceSpan>,
        #[label("spin multiplicity")]
        multiplicity_span: Option<SourceSpan>,
    },
    #[error("{error}")]
    #[diagnostic(code(rustiq::calculation::hf_method))]
    Method {
        #[source]
        error: HfMethodResolutionError,
        #[label("requested HF method")]
        span: Option<SourceSpan>,
    },
    #[error("{error}")]
    #[diagnostic(code(rustiq::calculation::hf_setup))]
    HfSetup {
        method: ResolvedHfMethod,
        #[source]
        error: HfSetupError,
        #[label("{}", error.input_label())]
        span: Option<SourceSpan>,
    },
    #[error(transparent)]
    #[diagnostic(code(rustiq::calculation::numerical))]
    Numerical(#[from] NumericalError),
    #[error(transparent)]
    #[diagnostic(code(rustiq::calculation::diis))]
    Diis(#[from] DiisError),
    #[error(transparent)]
    #[diagnostic(code(rustiq::calculation::artifact))]
    Artifact(#[from] crate::persistence::ArtifactError),
    #[error("{error}")]
    #[diagnostic(code(rustiq::calculation::mp2))]
    Mp2 {
        #[source]
        error: Mp2Error,
        #[label("{}", error.input_label())]
        span: Option<SourceSpan>,
    },
    #[error(
        "MP2 requires converged HF orbitals, but HF did not converge after {iterations} iterations"
    )]
    #[diagnostic(code(rustiq::scf::non_convergence))]
    HfNotConverged { iterations: usize },
}

impl CalculationError {
    /// Returns whether cooperative cancellation was acknowledged.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        matches!(self, Self::Cancelled(_))
    }
}

impl From<MoleculeConfigError> for CalculationError {
    fn from(error: MoleculeConfigError) -> Self {
        Self::Molecule {
            error: error.error,
            charge_span: error.charge_span,
            multiplicity_span: error.multiplicity_span,
        }
    }
}

impl From<HfConfigError> for CalculationError {
    fn from(error: HfConfigError) -> Self {
        Self::Method {
            error: error.error,
            span: error.method_span,
        }
    }
}

enum HfState<'a> {
    Rhf(RhfCalculation<'a>),
    Uhf(UhfCalculation<'a>),
    Rohf(crate::scf::hf::rohf::Model<'a>),
}

/// A configured RHF or UHF calculation using the canonical scientific engine.
pub(crate) struct HfCalculation<'a> {
    state: HfState<'a>,
    result: Option<ScfOutcome>,
}

impl<'a> HfCalculation<'a> {
    pub(crate) fn new(
        molecule: &'a Molecule,
        basis: &'a Basis,
        config: &HfConfig,
        integrals: &IntegralConfig,
    ) -> Result<Self, CalculationError> {
        Self::new_with_progress(molecule, basis, config, integrals, None, |_| {})
    }

    pub(crate) fn new_with_progress(
        molecule: &'a Molecule,
        basis: &'a Basis,
        config: &HfConfig,
        integrals: &IntegralConfig,
        eri_cache: Option<&'a EriCache>,
        progress: impl FnMut(ScfSetupStep),
    ) -> Result<Self, CalculationError> {
        Self::new_with_progress_and_cache(
            molecule,
            basis,
            None,
            config,
            integrals,
            eri_cache,
            None,
            progress,
            |_| {},
            None,
            CancellationToken::default(),
        )
    }

    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "Keep shared integral preparation and reference dispatch together"
    )]
    pub(crate) fn new_with_progress_and_cache(
        molecule: &'a Molecule,
        basis: &'a Basis,
        auxiliary_basis: Option<&Basis>,
        config: &HfConfig,
        integrals: &IntegralConfig,
        eri_cache: Option<&'a EriCache>,
        supplied_eri: Option<crate::eri::CompactEri>,
        mut progress: impl FnMut(ScfSetupStep),
        mut cache_event: impl FnMut(EriCacheEvent),
        eri_progress: Option<&mut dyn FnMut(EriProgress)>,
        token: CancellationToken<'_>,
    ) -> Result<Self, CalculationError> {
        let method = config.resolve_method(molecule)?;
        let required_occupied_orbitals = match method {
            ResolvedHfMethod::Rhf => molecule.occupied_orbitals(),
            ResolvedHfMethod::Uhf | ResolvedHfMethod::Rohf => {
                let occupied = alpha_beta_occupied_orbitals(molecule);
                occupied.alpha.max(occupied.beta)
            }
        };
        let prepared = prepare_configured_scf_setup(
            molecule,
            basis,
            auxiliary_basis,
            required_occupied_orbitals,
            &config.orthogonalization,
            integrals,
            eri_cache,
            supplied_eri,
            &mut progress,
            &mut cache_event,
            eri_progress,
            token,
        )
        .map_err(|error| {
            if let ScfPreparationError::ElectronRepulsion(crate::eri::EriError::Cancelled(
                cancelled,
            ))
            | ScfPreparationError::Numerical(NumericalError::Cancelled(cancelled)) = error
            {
                return CalculationError::Cancelled(cancelled);
            }
            CalculationError::HfSetup {
                method,
                span: match &error {
                    ScfPreparationError::Numerical(
                        NumericalError::InsufficientOverlapRank { .. }
                        | NumericalError::InvalidLinearDependencyThreshold { .. },
                    ) => config.orthogonalization.linear_dependency_threshold.span,
                    ScfPreparationError::ElectronRepulsion(
                        crate::eri::EriError::MemoryDiscovery(_),
                    ) => integrals.memory_limit.span,
                    ScfPreparationError::ElectronRepulsion(_)
                    | ScfPreparationError::Numerical(_) => None,
                },
                error: match error {
                    ScfPreparationError::ElectronRepulsion(error) => error.into(),
                    ScfPreparationError::Numerical(error) => error.into(),
                },
            }
        })?;
        let controls = crate::scf::driver::ScfControls {
            max_iterations: config.max_iterations.get(),
            convergence_threshold: config.convergence_threshold.into_inner(),
        };
        let state = match method {
            ResolvedHfMethod::Rohf => {
                progress(ScfSetupStep::InitialDensityGuess);
                HfState::Rohf(crate::scf::hf::rohf::Model::new(prepared, config).map_err(
                    |error| CalculationError::HfSetup {
                        method,
                        span: config.guess.span,
                        error: ScfSetupError::DensityGuess(error).into(),
                    },
                )?)
            }
            ResolvedHfMethod::Rhf => {
                let mut scf = RhfCalculation::new_with_prepared(
                    controls,
                    config.guess.into_inner(),
                    prepared,
                    progress,
                )
                .map_err(|error| CalculationError::HfSetup {
                    method,
                    span: setup_span(&error, config),
                    error: error.into(),
                })?;
                scf.configure_diis(&config.diis);
                HfState::Rhf(scf)
            }
            ResolvedHfMethod::Uhf => {
                let mut scf = UhfCalculation::new_with_prepared(
                    controls,
                    config.guess.into_inner(),
                    prepared,
                    progress,
                )
                .map_err(|error| CalculationError::HfSetup {
                    method,
                    span: match &error {
                        UhfSetupError::Scf(error) => setup_span(error, config),
                        UhfSetupError::ElectronRepulsion(_) => None,
                    },
                    error: error.into(),
                })?;
                scf.configure_diis(&config.diis);
                HfState::Uhf(scf)
            }
        };
        Ok(Self {
            state,
            result: None,
        })
    }

    pub(crate) fn method(&self) -> ResolvedHfMethod {
        match &self.state {
            HfState::Rhf(_) => ResolvedHfMethod::Rhf,
            HfState::Uhf(_) => ResolvedHfMethod::Uhf,
            HfState::Rohf(_) => ResolvedHfMethod::Rohf,
        }
    }

    pub(crate) fn run(&mut self) -> Result<ScfOutcome, CalculationError> {
        self.run_with_iterations(|_| {})
    }

    pub(crate) fn run_with_iterations(
        &mut self,
        mut observer: impl FnMut(&ScfIteration),
    ) -> Result<ScfOutcome, CalculationError> {
        self.run_with_iterations_cancellable(&mut observer, CancellationToken::default())
    }

    pub(crate) fn run_with_iterations_cancellable(
        &mut self,
        mut observer: impl FnMut(&ScfIteration),
        token: CancellationToken<'_>,
    ) -> Result<ScfOutcome, CalculationError> {
        self.result = None;
        let result = match &mut self.state {
            HfState::Rhf(scf) => scf.run_with_iterations_cancellable(&mut observer, token),
            HfState::Uhf(scf) => scf.run_with_iterations_cancellable(&mut observer, token),
            HfState::Rohf(scf) => scf.run(&mut observer, token),
        }
        .map_err(|error| match error {
            NumericalError::Cancelled(cancelled) => CalculationError::Cancelled(cancelled),
            other => CalculationError::Numerical(other),
        })?;
        self.result = Some(result.clone());
        Ok(result)
    }

    /// Evaluate MP2 only after this calculation has produced converged orbitals.
    pub(crate) fn mp2(&self, config: &Mp2Config) -> Result<Mp2Result, CalculationError> {
        if !matches!(self.result, Some(ScfOutcome::Converged(_))) {
            return Err(CalculationError::HfNotConverged {
                iterations: self
                    .result
                    .as_ref()
                    .map_or(0, |result| result.summary().iterations),
            });
        }
        let budget = config
            .memory_limit
            .value
            .resolve()
            .map_err(|error| CalculationError::Mp2 {
                error: error.into(),
                span: config.memory_limit.span,
            })?
            .as_u64();
        match &self.state {
            HfState::Rohf(scf) => scf.mp2(config.frozen_orbitals.value, budget),
            HfState::Rhf(scf) => {
                mp2::rhf_closed_shell_with_memory(scf, config.frozen_orbitals.into_inner(), budget)
            }
            HfState::Uhf(scf) => {
                mp2::uhf_unrestricted_with_memory(scf, config.frozen_orbitals.into_inner(), budget)
            }
        }
        .map_err(|error| CalculationError::Mp2 {
            span: match error {
                Mp2Error::InvalidFrozenOrbitalCount { .. } => config.frozen_orbitals.span,
                Mp2Error::InvalidMemoryLimit
                | Mp2Error::InsufficientMemory { .. }
                | Mp2Error::SizeOverflow => config.memory_limit.span,
                _ => None,
            },
            error,
        })
    }
}

fn setup_span(error: &ScfSetupError<DensityGuessError>, config: &HfConfig) -> Option<SourceSpan> {
    match error {
        ScfSetupError::DensityGuess(DensityGuessError::DistributionCreation(_)) => {
            config.guess.span
        }
        ScfSetupError::Numerical(
            NumericalError::InsufficientOverlapRank { .. }
            | NumericalError::InvalidLinearDependencyThreshold { .. },
        ) => config.orthogonalization.linear_dependency_threshold.span,
        _ => None,
    }
}
