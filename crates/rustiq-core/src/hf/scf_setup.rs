use std::time::Instant;

use nalgebra::DMatrix;
use thiserror::Error;

use crate::calculation::{EriCacheEvent, EriProgress};
use crate::{
    basis::gaussian::basis::Basis,
    cancellation::CancellationToken,
    config::{
        validated::PositiveFiniteF64, IntegralConfig, OrthogonalizationConfig,
        DEFAULT_ERI_SCHWARZ_THRESHOLD,
    },
    eri::{CompactEri, EriError},
    molecules::Molecule,
    persistence::EriCache,
};

use super::{
    integrals::{IntegralBuilder, ScfIntegrals},
    numerical_error::NumericalError,
    orthogonalization::{ensure_sufficient_rank, orthogonalizer, OrthogonalizationInfo},
    scf_result::ScfSetupTimings,
};

/// A scientific stage performed while preparing an SCF calculation.
///
/// This deliberately carries no presentation text: frontends choose how to
/// describe these stages to their users.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScfSetupStep {
    CoreHamiltonian,
    OverlapMatrix,
    OverlapOrthogonalizer,
    OverlapOrthogonalized(OrthogonalizationInfo),
    ElectronRepulsionIntegrals,
    InitialDensityGuess,
}

/// Shared SCF setup state, prepared before constructing either SCF engine.
pub(crate) struct PreparedScfSetup<'a> {
    pub(crate) integrals: ScfIntegrals,
    pub(crate) stored_eri: Option<CompactEri>,
    pub(crate) direct_fock: Option<Box<dyn super::fock::DirectFock + 'a>>,
    pub(crate) orthogonalizer: DMatrix<f64>,
    pub(crate) orthogonalization: OrthogonalizationInfo,
    pub(crate) timings: ScfSetupTimings,
}

#[derive(Debug, Error)]
pub(crate) enum ScfPreparationError {
    #[error(transparent)]
    ElectronRepulsion(#[from] EriError),
    #[error(transparent)]
    Numerical(#[from] NumericalError),
}

pub(crate) fn prepare_scf_setup<'a>(
    molecule: &Molecule,
    basis: &Basis,
    required_occupied_orbitals: usize,
    linear_dependency_threshold: f64,
    progress: impl FnMut(ScfSetupStep),
) -> Result<PreparedScfSetup<'a>, ScfPreparationError> {
    prepare_scf_setup_with_thresholds(
        molecule,
        basis,
        required_occupied_orbitals,
        linear_dependency_threshold,
        Some(
            PositiveFiniteF64::try_new(DEFAULT_ERI_SCHWARZ_THRESHOLD)
                .expect("default ERI Schwarz threshold is valid"),
        ),
        crate::config::MemoryLimit::Auto,
        None,
        None,
        progress,
        |_| {},
        None,
        CancellationToken::default(),
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "Scientific setup requires these distinct inputs; preserve the existing interface"
)]
pub(crate) fn prepare_configured_scf_setup<'a>(
    molecule: &Molecule,
    basis: &Basis,
    required_occupied_orbitals: usize,
    orthogonalization: &OrthogonalizationConfig,
    integrals: &IntegralConfig,
    eri_cache: Option<&EriCache>,
    supplied_eri: Option<CompactEri>,
    progress: impl FnMut(ScfSetupStep),
    cache_event: impl FnMut(EriCacheEvent),
    eri_progress: Option<&mut dyn FnMut(EriProgress)>,
    token: CancellationToken<'_>,
) -> Result<PreparedScfSetup<'a>, ScfPreparationError> {
    prepare_scf_setup_with_thresholds(
        molecule,
        basis,
        required_occupied_orbitals,
        orthogonalization
            .linear_dependency_threshold
            .value
            .into_inner(),
        integrals.schwarz_threshold.value,
        integrals.memory_limit.value,
        eri_cache,
        supplied_eri,
        progress,
        cache_event,
        eri_progress,
        token,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "Scientific setup requires these distinct inputs; preserve the existing interface"
)]
fn prepare_scf_setup_with_thresholds<'a>(
    molecule: &Molecule,
    basis: &Basis,
    required_occupied_orbitals: usize,
    linear_dependency_threshold: f64,
    eri_schwarz_threshold: Option<PositiveFiniteF64>,
    eri_memory_limit: crate::config::MemoryLimit,
    eri_cache: Option<&EriCache>,
    supplied_eri: Option<CompactEri>,
    mut progress: impl FnMut(ScfSetupStep),
    mut cache_event: impl FnMut(EriCacheEvent),
    eri_progress: Option<&mut dyn FnMut(EriProgress)>,
    token: CancellationToken<'_>,
) -> Result<PreparedScfSetup<'a>, ScfPreparationError> {
    let setup_start = Instant::now();
    let mut timings = ScfSetupTimings::default();
    let builder = IntegralBuilder::new(
        molecule,
        basis,
        eri_schwarz_threshold,
        eri_cache,
        eri_memory_limit,
    );

    let OneElectronSetup {
        overlap,
        kinetic,
        nuclear_attraction,
        orthogonalizer,
        orthogonalization,
    } = prepare_one_electron_setup(
        &builder,
        required_occupied_orbitals,
        linear_dependency_threshold,
        &mut progress,
        &mut timings,
        token,
    )?;

    progress(ScfSetupStep::ElectronRepulsionIntegrals);
    token.check().map_err(NumericalError::from)?;
    let step_start = Instant::now();
    let (electron_repulsion, eri_cache_event) = match supplied_eri {
        Some(eri) => {
            let basis_functions = basis.nbasis();
            let expected = CompactEri::checked_storage_len(basis_functions)
                .ok_or(EriError::StorageSizeOverflow { basis_functions })?;
            if eri.len() != expected {
                return Err(EriError::InvalidValueCount {
                    basis_functions,
                    expected,
                    actual: eri.len(),
                }
                .into());
            }
            (eri, None)
        }
        None => builder.electron_repulsion_cancellable(token, eri_progress)?,
    };
    if let Some(event) = eri_cache_event {
        cache_event(event);
    }
    timings.electron_repulsion_integrals = step_start.elapsed();
    timings.total = setup_start.elapsed();

    Ok(PreparedScfSetup {
        integrals: ScfIntegrals {
            overlap,
            kinetic,
            nuclear_attraction,
        },
        stored_eri: Some(electron_repulsion),
        direct_fock: None,
        orthogonalizer,
        orthogonalization,
        timings,
    })
}

struct OneElectronSetup {
    overlap: DMatrix<f64>,
    kinetic: DMatrix<f64>,
    nuclear_attraction: DMatrix<f64>,
    orthogonalizer: DMatrix<f64>,
    orthogonalization: OrthogonalizationInfo,
}

/// Prepare the one-electron matrices independently of the two-electron operator.
fn prepare_one_electron_setup(
    builder: &IntegralBuilder<'_>,
    required_occupied_orbitals: usize,
    linear_dependency_threshold: f64,
    progress: &mut impl FnMut(ScfSetupStep),
    timings: &mut ScfSetupTimings,
    token: CancellationToken<'_>,
) -> Result<OneElectronSetup, ScfPreparationError> {
    progress(ScfSetupStep::CoreHamiltonian);
    token.check().map_err(NumericalError::from)?;
    let step_start = Instant::now();
    let (kinetic, nuclear_attraction) = builder
        .core_hamiltonian(token)
        .map_err(NumericalError::from)?;
    timings.core_hamiltonian = step_start.elapsed();

    progress(ScfSetupStep::OverlapMatrix);
    token.check().map_err(NumericalError::from)?;
    let step_start = Instant::now();
    let overlap = builder.overlap(token).map_err(NumericalError::from)?;
    timings.overlap = step_start.elapsed();
    crate::math_utils::debug_assert_is_symmetric!(&overlap, 1e-8);

    progress(ScfSetupStep::OverlapOrthogonalizer);
    token.check().map_err(NumericalError::from)?;
    let step_start = Instant::now();
    let orthogonalization_result =
        orthogonalizer(&overlap, "overlap", linear_dependency_threshold)?;
    let orthogonalization = orthogonalization_result.info;
    ensure_sufficient_rank(orthogonalization, required_occupied_orbitals)?;
    let orthogonalizer = orthogonalization_result.matrix;
    timings.orthogonalizer = step_start.elapsed();
    progress(ScfSetupStep::OverlapOrthogonalized(orthogonalization));

    Ok(OneElectronSetup {
        overlap,
        kinetic,
        nuclear_attraction,
        orthogonalizer,
        orthogonalization,
    })
}

#[cfg(test)]
pub(super) fn prepare_direct_scf_setup<'a>(
    molecule: &Molecule,
    basis: &Basis,
    occupied: usize,
    direct_fock: Box<dyn super::fock::DirectFock + 'a>,
) -> Result<PreparedScfSetup<'a>, ScfPreparationError> {
    let start = Instant::now();
    let mut timings = ScfSetupTimings::default();
    let builder = IntegralBuilder::new(
        molecule,
        basis,
        None,
        None,
        crate::config::MemoryLimit::Fixed(bytesize::ByteSize::b(1)),
    );
    let one = prepare_one_electron_setup(
        &builder,
        occupied,
        1e-8,
        &mut |_| {},
        &mut timings,
        CancellationToken::default(),
    )?;
    timings.total = start.elapsed();
    Ok(PreparedScfSetup {
        integrals: ScfIntegrals {
            overlap: one.overlap,
            kinetic: one.kinetic,
            nuclear_attraction: one.nuclear_attraction,
        },
        orthogonalizer: one.orthogonalizer,
        orthogonalization: one.orthogonalization,
        stored_eri: None,
        direct_fock: Some(direct_fock),
        timings,
    })
}
