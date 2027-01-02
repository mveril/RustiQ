#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use std::time::Instant;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
use web_time::Instant;

use nalgebra::DMatrix;
use thiserror::Error;

use crate::calculation::{EriCacheEvent, EriProgress};
use crate::{
    basis::gaussian::basis::Basis,
    cancellation::CancellationToken,
    config::{
        validated::PositiveFiniteF64, IntegralConfig, IntegralRepresentation, IntegralStrategy,
        OrthogonalizationConfig,
    },
    eri::{CompactEri, EriError, StoredEriPlan},
    molecules::Molecule,
    persistence::EriCache,
};

use super::{
    fock::FockBackend,
    integrals::{IntegralBuilder, ScfIntegrals},
    numerical_error::NumericalError,
    orthogonalization::{ensure_sufficient_rank, orthogonalizer, OrthogonalizationInfo},
    result::ScfSetupTimings,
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

/// Validated setup bound to the molecule and basis used to build its operators.
/// Only the preparation functions in this module can construct it.
pub(crate) struct PreparedScfSetup<'a> {
    parts: PreparedScfParts<'a>,
}

/// Owned components transferred once from a validated setup into an SCF engine.
/// This type cannot be converted back into a prepared setup.
pub(super) struct PreparedScfParts<'a> {
    pub(super) molecule: &'a Molecule,
    pub(super) basis: &'a Basis,
    pub(super) integrals: ScfIntegrals,
    pub(super) fock_backend: FockBackend,
    pub(super) orthogonalizer: DMatrix<f64>,
    pub(super) orthogonalization: OrthogonalizationInfo,
    pub(super) timings: ScfSetupTimings,
}

impl<'a> PreparedScfSetup<'a> {
    pub(super) fn into_parts(self) -> PreparedScfParts<'a> {
        self.parts
    }
}

/// Errors shared by restricted and unrestricted HF model initialization.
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

#[derive(Debug, Error)]
pub(crate) enum ScfPreparationError {
    #[error(transparent)]
    ElectronRepulsion(#[from] EriError),
    #[error(transparent)]
    Numerical(#[from] NumericalError),
}

pub(crate) fn prepare_scf_setup<'a>(
    molecule: &'a Molecule,
    basis: &'a Basis,
    required_occupied_orbitals: usize,
    linear_dependency_threshold: f64,
    progress: impl FnMut(ScfSetupStep),
) -> Result<PreparedScfSetup<'a>, ScfPreparationError> {
    prepare_scf_setup_with_integrals(
        molecule,
        basis,
        required_occupied_orbitals,
        linear_dependency_threshold,
        &IntegralConfig::default(),
        None,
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
    molecule: &'a Molecule,
    basis: &'a Basis,
    auxiliary_basis: Option<&Basis>,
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
    prepare_scf_setup_with_integrals(
        molecule,
        basis,
        required_occupied_orbitals,
        orthogonalization
            .linear_dependency_threshold
            .value
            .into_inner(),
        integrals,
        auxiliary_basis,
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
    reason = "Keep scientific inputs and progress callbacks explicit"
)]
fn prepare_scf_setup_with_integrals<'a>(
    molecule: &'a Molecule,
    basis: &'a Basis,
    required_occupied_orbitals: usize,
    linear_dependency_threshold: f64,
    integrals: &IntegralConfig,
    auxiliary_basis: Option<&Basis>,
    eri_cache: Option<&EriCache>,
    supplied_eri: Option<CompactEri>,
    mut progress: impl FnMut(ScfSetupStep),
    mut cache_event: impl FnMut(EriCacheEvent),
    eri_progress: Option<&mut dyn FnMut(EriProgress)>,
    token: CancellationToken<'_>,
) -> Result<PreparedScfSetup<'a>, ScfPreparationError> {
    let setup_start = Instant::now();
    let mut timings = ScfSetupTimings::default();
    token.check().map_err(NumericalError::from)?;
    if !matches!(
        integrals.strategy.value,
        IntegralStrategy::Auto | IntegralStrategy::Stored | IntegralStrategy::Direct
    ) {
        return Err(NumericalError::UnsupportedIntegralStrategy(integrals.strategy.value).into());
    }
    if integrals.strategy.value == IntegralStrategy::Direct
        && matches!(
            integrals.representation.value,
            IntegralRepresentation::DensityFitting(_)
        )
    {
        return Err(NumericalError::DirectDensityFittingUnsupported.into());
    }
    let integral_source = match supplied_eri {
        Some(eri) => FockIntegralSource::Supplied(eri),
        None => FockIntegralSource::Build {
            limit: integrals
                .memory_limit
                .value
                .resolve()
                .map_err(EriError::from)?
                .as_u64(),
        },
    };
    let builder = IntegralBuilder::new(
        molecule,
        basis,
        integrals.schwarz_threshold.value,
        eri_cache,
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
    let (fock_backend, eri_cache_event) = prepare_fock_backend(
        &builder,
        basis,
        auxiliary_basis,
        integrals,
        integral_source,
        token,
        eri_progress,
    )?;
    if let Some(event) = eri_cache_event {
        cache_event(event);
    }
    timings.electron_repulsion_integrals = step_start.elapsed();
    timings.total = setup_start.elapsed();

    Ok(PreparedScfSetup {
        parts: PreparedScfParts {
            molecule,
            basis,
            integrals: ScfIntegrals {
                overlap,
                kinetic,
                nuclear_attraction,
            },
            fock_backend,
            orthogonalizer,
            orthogonalization,
            timings,
        },
    })
}

enum FockIntegralSource {
    Supplied(CompactEri),
    Build { limit: u64 },
}

fn prepare_fock_backend(
    builder: &IntegralBuilder<'_>,
    basis: &Basis,
    auxiliary_basis: Option<&Basis>,
    integrals: &IntegralConfig,
    source: FockIntegralSource,
    token: CancellationToken<'_>,
    eri_progress: Option<&mut dyn FnMut(EriProgress)>,
) -> Result<(FockBackend, Option<EriCacheEvent>), ScfPreparationError> {
    let strategy = integrals.strategy.value;
    let density_fitting = matches!(
        integrals.representation.value,
        IntegralRepresentation::DensityFitting(_)
    );
    let limit = match source {
        FockIntegralSource::Build { limit } => limit,
        FockIntegralSource::Supplied(eri) => {
            if strategy == IntegralStrategy::Direct {
                return Err(NumericalError::DirectWithSuppliedEri.into());
            }
            if density_fitting {
                return Err(NumericalError::DensityFittingWithSuppliedEri.into());
            }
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
            return Ok((FockBackend::Stored(eri), None));
        }
    };
    if density_fitting {
        let backend =
            prepare_density_fitting_backend(basis, auxiliary_basis, limit, token, eri_progress)?;
        return Ok((backend, None));
    }

    let direct = || prepare_direct_backend(basis, integrals.schwarz_threshold.value, limit, token);
    if strategy == IntegralStrategy::Direct {
        return Ok((direct()?, None));
    }
    match StoredEriPlan::admit(basis, limit) {
        Ok(plan) => {
            let (eri, event) = builder.electron_repulsion_cancellable(plan, token, eri_progress)?;
            Ok((FockBackend::Stored(eri), event))
        }
        Err(
            EriError::MemoryBudgetExceeded { .. }
            | EriError::StoredBackendMemoryBudgetExceeded { .. },
        ) if cfg!(feature = "direct-scf") && strategy == IntegralStrategy::Auto => {
            Ok((direct()?, None))
        }
        Err(error) => Err(error.into()),
    }
}

fn prepare_density_fitting_backend(
    basis: &Basis,
    auxiliary_basis: Option<&Basis>,
    budget: u64,
    token: CancellationToken<'_>,
    progress: Option<&mut dyn FnMut(EriProgress)>,
) -> Result<FockBackend, NumericalError> {
    #[cfg(feature = "density-fitting")]
    {
        let auxiliary = auxiliary_basis.ok_or(NumericalError::MissingAuxiliaryBasis)?;
        let builder = super::density_fitting::DensityFittedFockBuilder::new(
            basis, auxiliary, budget, token, progress,
        )
        .map_err(|error| match error {
            super::density_fitting::DensityFittingError::Cancelled(cancelled) => {
                NumericalError::Cancelled(cancelled)
            }
            other => NumericalError::DensityFittingSetup(Box::new(other)),
        })?;
        Ok(FockBackend::DensityFitting(Box::new(builder)))
    }
    #[cfg(not(feature = "density-fitting"))]
    {
        let _ = (basis, auxiliary_basis, budget, token, progress);
        Err(NumericalError::DensityFittingUnavailable)
    }
}

fn prepare_direct_backend(
    basis: &Basis,
    cutoff: Option<PositiveFiniteF64>,
    limit: u64,
    token: CancellationToken<'_>,
) -> Result<FockBackend, NumericalError> {
    #[cfg(feature = "direct-scf")]
    {
        use super::direct::{DirectFockBuilder, IntegralAdapterError};
        DirectFockBuilder::with_budget(basis, cutoff, limit, token)
            .map(|builder| FockBackend::Direct(Box::new(builder)))
            .map_err(|error| match error {
                IntegralAdapterError::Cancelled(cancelled) => NumericalError::Cancelled(cancelled),
                IntegralAdapterError::MemoryBudgetExceeded { required, budget } => {
                    NumericalError::DirectMemoryBudget { required, budget }
                }
                other => NumericalError::DirectSetup {
                    reason: other.to_string(),
                },
            })
    }
    #[cfg(not(feature = "direct-scf"))]
    {
        let _ = (basis, cutoff, limit, token);
        Err(NumericalError::DirectUnavailable)
    }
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
    molecule: &'a Molecule,
    basis: &'a Basis,
    occupied: usize,
    direct_fock: super::fock::TestFock,
) -> Result<PreparedScfSetup<'a>, ScfPreparationError> {
    prepare_scf_setup_with_test_backend(molecule, basis, occupied, FockBackend::Test(direct_fock))
}

#[cfg(test)]
fn prepare_scf_setup_with_test_backend<'a>(
    molecule: &'a Molecule,
    basis: &'a Basis,
    occupied: usize,
    fock_backend: FockBackend,
) -> Result<PreparedScfSetup<'a>, ScfPreparationError> {
    let start = Instant::now();
    let mut timings = ScfSetupTimings::default();
    let builder = IntegralBuilder::new(molecule, basis, None, None);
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
        parts: PreparedScfParts {
            molecule,
            basis,
            integrals: ScfIntegrals {
                overlap: one.overlap,
                kinetic: one.kinetic,
                nuclear_attraction: one.nuclear_attraction,
            },
            orthogonalizer: one.orthogonalizer,
            orthogonalization: one.orthogonalization,
            fock_backend,
            timings,
        },
    })
}

#[cfg(test)]
mod direct_selection_tests {
    use super::*;
    #[cfg(feature = "direct-scf")]
    use crate::scf::driver::ScfControls;
    use crate::{calculation::EriCacheAction, config::MemoryLimit, molecules::Units, test_utils};

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn density_fitting_strategy_resolution_preserves_representation() {
        use crate::config::ResolvedIntegralBackend;
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let molecule =
            Molecule::try_new(geometry, Units::Bohr, 0, std::num::NonZeroU8::MIN).unwrap();
        let representation = IntegralRepresentation::DensityFitting(
            crate::config::DensityFittingConfig::new("sto-3g"),
        );
        let prepare = |strategy: IntegralStrategy, budget, token| {
            prepare_scf_setup_with_integrals(
                &molecule,
                &basis,
                1,
                1e-8,
                &IntegralConfig {
                    schwarz_threshold: None.into(),
                    memory_limit: MemoryLimit::Fixed(bytesize::ByteSize::b(budget)).into(),
                    strategy: strategy.into(),
                    representation: representation.clone().into(),
                },
                Some(&basis),
                None,
                None,
                |_| {},
                |_| {},
                None,
                token,
            )
        };
        assert!(matches!(
            prepare(IntegralStrategy::Direct, 1, CancellationToken::never()),
            Err(ScfPreparationError::Numerical(
                NumericalError::DirectDensityFittingUnsupported
            ))
        ));
        let source = crate::cancellation::CancellationTokenSource::new();
        source.cancel();
        for strategy in [IntegralStrategy::Auto, IntegralStrategy::Stored] {
            assert!(matches!(
                prepare(strategy, 1, source.token()),
                Err(ScfPreparationError::Numerical(NumericalError::Cancelled(_)))
            ));
            let result = prepare(strategy, 1024 * 1024 * 1024, CancellationToken::never());
            if cfg!(feature = "density-fitting") {
                assert_eq!(
                    result.unwrap().parts.fock_backend.integral_backend(),
                    ResolvedIntegralBackend::StoredDensityFitting,
                );
            } else {
                assert!(matches!(
                    result,
                    Err(ScfPreparationError::Numerical(
                        NumericalError::DensityFittingUnavailable
                    ))
                ));
            }
            #[cfg(feature = "density-fitting")]
            assert!(matches!(
                prepare(strategy, 1, CancellationToken::never()),
                Err(ScfPreparationError::Numerical(NumericalError::DensityFittingSetup(error)))
                    if matches!(*error, super::super::density_fitting::DensityFittingError::MemoryBudget {budget: 1, ..})
            ));
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn supplied_integrals_take_precedence_over_stored_admission() {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let molecule =
            Molecule::try_new(geometry, Units::Bohr, 0, std::num::NonZeroU8::MIN).unwrap();
        let eri = crate::eri::electron_repulsion_ints_with_threshold(&basis, None).unwrap();
        let prepare = |strategy: IntegralStrategy, supplied| {
            prepare_scf_setup_with_integrals(
                &molecule,
                &basis,
                1,
                1e-8,
                &IntegralConfig {
                    schwarz_threshold: None.into(),
                    memory_limit: MemoryLimit::Fixed(bytesize::ByteSize::b(1)).into(),
                    strategy: strategy.into(),
                    representation: IntegralRepresentation::Conventional.into(),
                },
                None,
                None,
                supplied,
                |_| {},
                |_| {},
                None,
                CancellationToken::never(),
            )
        };
        let prepared = prepare(IntegralStrategy::Auto, Some(eri)).unwrap();
        assert!(prepared.parts.fock_backend.stored_eri().is_some());
        assert!(matches!(
            prepare(IntegralStrategy::Stored, None),
            Err(ScfPreparationError::ElectronRepulsion(
                EriError::MemoryBudgetExceeded {
                    required: 48,
                    limit: 1
                }
            ))
        ));
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn configured_screening_and_cache_provenance_are_preserved() {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let molecule =
            Molecule::try_new(geometry, Units::Bohr, 0, std::num::NonZeroU8::MIN).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let cache = EriCache::new(dir.path());
        let mut fingerprints = Vec::new();
        let mut results = Vec::new();
        for threshold in [None, Some(PositiveFiniteF64::try_new(100.0).unwrap())] {
            let mut events = Vec::new();
            for expected_action in [EriCacheAction::Stored, EriCacheAction::Hit] {
                let setup = prepare_scf_setup_with_integrals(
                    &molecule,
                    &basis,
                    1,
                    1e-8,
                    &IntegralConfig {
                        schwarz_threshold: threshold.into(),
                        memory_limit: MemoryLimit::Auto.into(),
                        strategy: IntegralStrategy::Stored.into(),
                        representation: IntegralRepresentation::Conventional.into(),
                    },
                    None,
                    Some(&cache),
                    None,
                    |_| {},
                    |event| events.push(event),
                    None,
                    CancellationToken::never(),
                )
                .unwrap();
                let actual = setup.parts.fock_backend.stored_eri().unwrap();
                let expected =
                    crate::eri::electron_repulsion_ints_with_threshold(&basis, threshold).unwrap();
                assert_eq!(actual.ordered_values(), expected.ordered_values());
                if cfg!(feature = "experimental-stored-integral") {
                    assert_eq!(events.len(), 0);
                } else {
                    assert_eq!(events.last().unwrap().action, expected_action);
                }
                if expected_action == EriCacheAction::Stored {
                    results.push(actual.ordered_values().to_vec());
                }
            }
            if !cfg!(feature = "experimental-stored-integral") {
                assert_eq!(events.len(), 2);
                assert_eq!(events[0].fingerprint, events[1].fingerprint);
                fingerprints.push(events[0].fingerprint.clone());
            }
        }
        if !cfg!(feature = "experimental-stored-integral") {
            assert_ne!(fingerprints[0], fingerprints[1]);
        }
        assert_ne!(results[0], results[1]);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    #[cfg(feature = "direct-scf")]
    fn concrete_direct_backend_runs_both_scf_references() {
        use crate::scf::hf::{
            density_guess::core_hamiltonian::CoreHamiltonian, direct::DirectFockBuilder,
            fock::FockBackend, result::ScfOutcome, rhf::RhfCalculation, uhf::UhfCalculation,
        };
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let molecule =
            Molecule::try_new(geometry, Units::Bohr, 0, std::num::NonZeroU8::MIN).unwrap();
        let prepare = |direct, cutoff| {
            if direct {
                let builder =
                    DirectFockBuilder::new(&basis, cutoff, CancellationToken::never()).unwrap();
                let setup = prepare_scf_setup_with_test_backend(
                    &molecule,
                    &basis,
                    1,
                    FockBackend::Direct(Box::new(builder)),
                )
                .unwrap();
                assert!(setup.parts.fock_backend.stored_eri().is_none());
                return setup;
            }
            prepare_scf_setup_with_integrals(
                &molecule,
                &basis,
                1,
                1e-8,
                &IntegralConfig {
                    schwarz_threshold: cutoff.into(),
                    memory_limit: MemoryLimit::Auto.into(),
                    strategy: IntegralStrategy::Stored.into(),
                    representation: IntegralRepresentation::Conventional.into(),
                },
                None,
                None,
                None,
                |_| {},
                |_| {},
                None,
                CancellationToken::never(),
            )
            .unwrap()
        };
        let controls = ScfControls {
            max_iterations: 30,
            convergence_threshold: 1e-8,
        };
        let rhf = |direct, cutoff| {
            let mut calc = RhfCalculation::new_with_prepared(
                controls,
                CoreHamiltonian::default(),
                prepare(direct, cutoff),
                |_| {},
            )
            .unwrap();
            match calc.run().unwrap() {
                ScfOutcome::Converged(result) => result.total_energy,
                ScfOutcome::Unconverged(_) => panic!("RHF did not converge"),
            }
        };
        let uhf = |direct, cutoff| {
            let mut calc = UhfCalculation::new_with_prepared(
                controls,
                CoreHamiltonian::default(),
                prepare(direct, cutoff),
                |_| {},
            )
            .unwrap();
            match calc.run().unwrap() {
                ScfOutcome::Converged(result) => result.total_energy,
                ScfOutcome::Unconverged(_) => panic!("UHF did not converge"),
            }
        };
        // STO-3G H2 has one AO per shell, so both Schwarz policies use
        // the same pair bounds to numerical precision.
        for cutoff in [None, Some(PositiveFiniteF64::try_new(0.4).unwrap())] {
            assert!((rhf(true, cutoff) - rhf(false, cutoff)).abs() < 1e-9);
            assert!((uhf(true, cutoff) - uhf(false, cutoff)).abs() < 1e-9);
        }
        assert!(
            (rhf(true, None) - rhf(true, Some(PositiveFiniteF64::try_new(0.4).unwrap()))).abs()
                > 1e-3
        );
    }
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    #[cfg(feature = "direct-scf")]
    fn hydroxyl_doublet_direct_uhf_matches_stored() {
        use crate::scf::hf::{
            density_guess::core_hamiltonian::CoreHamiltonian, result::ScfOutcome,
            uhf::UhfCalculation,
        };
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/oh/oh.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let molecule = Molecule::try_new(
            geometry,
            Units::Bohr,
            0,
            std::num::NonZeroU8::new(2).unwrap(),
        )
        .unwrap();
        let token = CancellationToken::never();
        let cutoff = Some(PositiveFiniteF64::try_new(1e-12).unwrap());
        let prepare = |strategy: IntegralStrategy, memory_limit: MemoryLimit| {
            prepare_scf_setup_with_integrals(
                &molecule,
                &basis,
                5,
                1e-8,
                &IntegralConfig {
                    schwarz_threshold: cutoff.into(),
                    memory_limit: memory_limit.into(),
                    strategy: strategy.into(),
                    representation: IntegralRepresentation::Conventional.into(),
                },
                None,
                None,
                None,
                |_| {},
                |_| {},
                None,
                token,
            )
        };
        let direct = prepare(IntegralStrategy::Direct, MemoryLimit::Auto).unwrap();
        let stored = prepare(IntegralStrategy::Stored, MemoryLimit::Auto).unwrap();
        assert!(matches!(
            prepare(
                IntegralStrategy::Direct,
                MemoryLimit::Fixed(bytesize::ByteSize::b(1))
            ),
            Err(ScfPreparationError::Numerical(
                NumericalError::DirectMemoryBudget { budget: 1, .. }
            ))
        ));
        assert!(direct.parts.fock_backend.stored_eri().is_none());
        assert!(stored.parts.fock_backend.stored_eri().is_some());
        let energy = |setup| {
            let mut calc = UhfCalculation::new_with_prepared(
                ScfControls {
                    max_iterations: 100,
                    convergence_threshold: 1e-8,
                },
                CoreHamiltonian::default(),
                setup,
                |_| {},
            )
            .unwrap();
            match calc.run().unwrap() {
                ScfOutcome::Converged(result) => result.total_energy,
                ScfOutcome::Unconverged(_) => panic!("OH doublet did not converge"),
            }
        };
        assert!((energy(direct) - energy(stored)).abs() < 1e-8);
    }
}
