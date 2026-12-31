use super::{
    AnyHfSolution, CalculationExecutionError, Converged, HfMethodDescriptor, Mp2Calculation,
    ScfSolution,
};
use crate::{
    calculation::{
        CalculationError, CalculationEvent, ExecutionContext, HfCalculationResult, HfOutcome,
        ScfResult,
    },
    config::Mp2Config,
    eri::CompactEri,
    mp2::{self, Mp2Result, Mp2SpinInput},
    scf::hf::reference::{
        HfReference, MoCoefficients, Occupations, OrbitalEnergies, Restricted, RestrictedOpenShell,
        Unrestricted,
    },
};

/// Immutable HF output owning the orbitals and any retained AO integrals.
/// Cloning shares scientific data without copying the integral tensor.
/// The reference determines both the allowed method and the orbital component shape.
/// For an unconverged solution, retained orbitals are diagnostic snapshots. They are
/// not guaranteed to diagonalize the final Fock matrix or reproduce the last damped
/// density and its reported energy. Final canonical orbitals are guaranteed only
/// for converged solutions produced by SCF. Restored solutions trust the persisted
/// convergence and orbital data without repeating canonicality checks.
///
/// ```compile_fail
/// use rustiq_core::calculation::{HfSolution, Restricted, Unrestricted};
/// fn invalid(hf: HfSolution<Restricted>) -> HfSolution<Unrestricted> { hf }
/// ```
#[derive(Debug)]
pub struct HfSolution<R: HfReference, State = Converged>(ScfSolution<HfMethodDescriptor<R>, State>);

impl<R: HfReference, State> Clone for HfSolution<R, State> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

/// Restricted closed-shell HF solution, converged by default.
pub type RhfSolution<State = Converged> = HfSolution<Restricted, State>;

/// Unrestricted HF solution, converged by default.
pub type UhfSolution<State = Converged> = HfSolution<Unrestricted, State>;

/// Restricted open-shell HF solution, converged by default.
pub type RohfSolution<State = Converged> = HfSolution<RestrictedOpenShell, State>;

impl<R: HfReference, State> HfSolution<R, State> {
    /// Borrows the method-independent owned output via [`AsRef`].
    /// No scientific data is copied.
    #[must_use]
    pub fn as_scf(&self) -> &ScfSolution<HfMethodDescriptor<R>, State> {
        self.as_ref()
    }

    /// Takes the method-independent output via [`From`], preserving the shared allocation.
    #[must_use]
    pub fn into_scf(self) -> ScfSolution<HfMethodDescriptor<R>, State> {
        self.into()
    }

    /// Restores the HF wrapper via [`From`], preserving method identity and convergence state.
    #[must_use]
    pub fn from_scf(solution: ScfSolution<HfMethodDescriptor<R>, State>) -> Self {
        solution.into()
    }

    /// Borrows the stored AO ERIs if present. This never generates integrals.
    #[must_use]
    pub fn ao_eri(&self) -> Option<&CompactEri> {
        self.0.retained_data().as_ref()
    }

    #[must_use]
    pub fn summary(&self) -> &HfCalculationResult {
        self.0.summary()
    }

    /// Returns the method allowed by this reference type.
    #[must_use]
    pub fn method(&self) -> R::Method {
        self.0.method_descriptor().method()
    }

    /// Actual backend used for HF, independent of retained AO ERIs.
    #[must_use]
    pub fn integral_backend(&self) -> crate::config::ResolvedIntegralBackend {
        self.0.method_descriptor().integral_backend()
    }

    /// Borrows shared MO coefficients, or separate alpha and beta coefficients.
    /// Rows follow the AO basis ordering; columns correspond to orbital energies.
    /// Occupied orbitals are the first `n` columns for the relevant occupied count.
    /// Unconverged snapshots need not reproduce the last damped density.
    #[must_use]
    pub fn mo_coefficients(&self) -> &MoCoefficients<R> {
        self.0.mo_coefficients()
    }

    /// Borrows orbital energies in Hartree in the reference-specific representation.
    /// Entries correspond to the coefficient columns. Final-Fock canonicality is
    /// guaranteed for converged solutions produced by SCF; restoration trusts the
    /// persisted orbital data without independently checking canonicality.
    #[must_use]
    pub fn orbital_energies(&self) -> &OrbitalEnergies<R> {
        self.0.orbital_energies()
    }

    /// Borrows the number of occupied spatial orbitals for each reference.
    /// RHF stores one doubly occupied count (`N / 2`); UHF stores separate alpha
    /// and beta counts (`N_alpha` and `N_beta`). Each count selects a prefix of
    /// the corresponding coefficient columns.
    #[must_use]
    pub fn occupied_orbitals(&self) -> &Occupations<R> {
        self.0.occupations()
    }

    pub(crate) fn new(
        (method, backend, basis): (
            R::Method,
            crate::config::ResolvedIntegralBackend,
            std::sync::Arc<crate::basis::Basis>,
        ),
        persistence_identity: Option<crate::persistence::Sha256Digest>,
        scf: ScfResult,
        coefficients: MoCoefficients<R>,
        energies: OrbitalEnergies<R>,
        occupations: Occupations<R>,
        integrals: Option<CompactEri>,
    ) -> Self {
        Self::new_with_core(
            (method, backend, basis),
            persistence_identity,
            scf,
            coefficients,
            energies,
            occupations,
            (integrals, None),
        )
    }

    pub(crate) fn new_with_core(
        (method, backend, basis): (
            R::Method,
            crate::config::ResolvedIntegralBackend,
            std::sync::Arc<crate::basis::Basis>,
        ),
        persistence_identity: Option<crate::persistence::Sha256Digest>,
        scf: ScfResult,
        coefficients: MoCoefficients<R>,
        energies: OrbitalEnergies<R>,
        occupations: Occupations<R>,
        (integrals, core): (Option<CompactEri>, Option<mp2::rohf::ReferenceFock>),
    ) -> Self {
        Self(ScfSolution::new(
            HfMethodDescriptor(
                method,
                backend,
                (backend != crate::config::ResolvedIntegralBackend::Stored).then_some(basis),
                core,
            ),
            HfCalculationResult {
                persistence_identity,
                method: method.into(),
                scf,
            },
            coefficients,
            energies,
            occupations,
            integrals,
        ))
    }
}

/// Transfers HF output into generic output, preserving the shared allocation and state.
///
/// This runnable offline example uses the bundled H2/STO-3G fixture. Hidden setup
/// loads the fixture and runs RHF; the visible code borrows, converts through the
/// runtime enum, extracts the typed output, and evaluates MP2.
///
/// ```
/// # use rustiq_core::prelude::*;
/// # fn inspect<M: ScfMethod, State>(solution: &ScfSolution<M, State>) {
/// #     let _ = solution.mo_coefficients();
/// #     let _ = solution.orbital_energies();
/// #     let _ = solution.occupations();
/// #     let _ = solution.summary();
/// #     let _ = solution.retained_data();
/// # }
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let geometry = Geometry::from_reader(&include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/samples/h2/molecule.xyz"))[..])?;
/// # let basis = BasisFile::from_reader(&include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/sto-3g.json"))[..])?;
/// # let mut molecule = MoleculeConfig::default();
/// # molecule.units = Units::Angstrom;
/// # let prepared = CalculationBuilder::new(&geometry, &basis)
/// #     .with_molecule_config(molecule)
/// #     .prepare()?;
/// # let hf = prepared.run_hf()?.into_converged()?.into_restricted().unwrap_or_else(|_| panic!("H2 singlet should select RHF"));
/// inspect(hf.as_ref());
/// let scf: ScfSolution<HfMethodDescriptor<Restricted>> = hf.into();
/// let runtime: AnyHfSolution = scf.into();
/// let scf = ScfSolution::<HfMethodDescriptor<Restricted>>::try_from(runtime)
///     .unwrap_or_else(|_| panic!("the runtime solution should remain restricted"));
/// let hf = HfSolution::from_scf(scf);
/// assert!(hf.mp2(Mp2Config::default())?.correlation_energy < 0.0);
/// # Ok(())
/// # }
/// ```
///
/// Reference and convergence state cannot change through these conversions:
///
/// ```compile_fail
/// use rustiq_core::prelude::*;
/// fn invalid(solution: UhfSolution)
///     -> ScfSolution<HfMethodDescriptor<Restricted>> {
///     solution.into()
/// }
/// ```
///
/// ```compile_fail
/// use rustiq_core::prelude::*;
/// fn invalid(solution: ScfSolution<HfMethodDescriptor<Restricted>, Unconverged>)
///     -> RhfSolution<Converged> {
///     solution.into()
/// }
/// ```
impl<R: HfReference, State> From<HfSolution<R, State>>
    for ScfSolution<HfMethodDescriptor<R>, State>
{
    fn from(solution: HfSolution<R, State>) -> Self {
        solution.0
    }
}

/// Restores compatible HF output without copying scientific data or changing state.
impl<R: HfReference, State> From<ScfSolution<HfMethodDescriptor<R>, State>>
    for HfSolution<R, State>
{
    fn from(solution: ScfSolution<HfMethodDescriptor<R>, State>) -> Self {
        Self(solution)
    }
}

/// Borrows the generic owned output while keeping the HF specialization explicit.
impl<R: HfReference, State> AsRef<ScfSolution<HfMethodDescriptor<R>, State>>
    for HfSolution<R, State>
{
    fn as_ref(&self) -> &ScfSolution<HfMethodDescriptor<R>, State> {
        &self.0
    }
}

impl<R: HfReference> HfSolution<R, Converged> {
    fn with_mp2_source<T>(
        &self,
        budget: u64,
        token: crate::cancellation::CancellationToken<'_>,
        evaluate: impl FnOnce(mp2::Source<'_>) -> Result<T, mp2::Mp2Error>,
    ) -> Result<T, mp2::Mp2Error> {
        token.check()?;
        #[cfg(feature = "direct-scf")]
        if let Some(basis) = &self.0.method_descriptor().2 {
            // For a fitted HF reference, only the orbitals and their energies
            // come from the fit. MP2 transforms conventional orbital-basis ERIs.
            let source = mp2::direct::ShellIntegrals::new(basis, budget, token)?;
            return evaluate(mp2::Source::Direct(&source));
        }
        #[cfg(not(feature = "direct-scf"))]
        let _ = (budget, &self.0.method_descriptor().2);
        #[cfg(not(feature = "direct-scf"))]
        if self.integral_backend() == crate::config::ResolvedIntegralBackend::StoredDensityFitting {
            return Err(mp2::Mp2Error::DirectRequiredAfterDensityFitting);
        }
        if self.integral_backend() == crate::config::ResolvedIntegralBackend::Stored {
            if let Some(eri) = self.ao_eri() {
                return evaluate(mp2::Source::Stored(eri));
            }
        }
        Err(mp2::Mp2Error::MissingAoEri)
    }
}

impl HfSolution<Restricted, Converged> {
    /// Evaluates MP2 using this converged reference without rerunning HF.
    ///
    /// # Errors
    /// Returns an error retaining HF if AO ERIs are absent or MP2 fails.
    pub fn mp2(&self, config: Mp2Config) -> Result<Mp2Result, CalculationExecutionError> {
        Mp2Calculation::mp2(self, config)
    }

    /// Evaluates MP2 with runtime controls and MP2 progress events.
    ///
    /// # Errors
    /// Returns an error retaining HF if MP2 fails or is cancelled.
    pub fn mp2_with_context(
        &self,
        config: Mp2Config,
        context: ExecutionContext<'_, impl FnMut(CalculationEvent<'_>)>,
    ) -> Result<Mp2Result, CalculationExecutionError> {
        Mp2Calculation::mp2_with_context(self, config, context)
    }

    fn mp2_with_report(
        &self,
        config: Mp2Config,
        report: &mut impl FnMut(crate::mp2::Mp2MemoryPlan),
        token: crate::cancellation::CancellationToken<'_>,
    ) -> Result<Mp2Result, CalculationExecutionError> {
        let orbitals = self.as_scf();
        let correlation = token
            .check()
            .map_err(mp2::Mp2Error::from)
            .and_then(|()| config.memory_limit.value.resolve().map_err(Into::into))
            .and_then(|budget| {
                let budget = budget.as_u64();
                self.with_mp2_source(budget, token, |source| {
                    mp2::rhf_energy(
                        Mp2SpinInput {
                            mo_coefficients: orbitals.mo_coefficients(),
                            orbital_energies: orbitals.orbital_energies(),
                            occupied_orbitals: *orbitals.occupations(),
                            frozen_orbitals: config.frozen_orbitals.value,
                        },
                        source,
                        budget,
                        report,
                        token,
                    )
                })
            });
        finish_mp2(
            self.summary().scf.electronic_energy,
            config,
            correlation,
            token,
            |cause| {
                let retained: AnyHfSolution = self.clone().into();
                CalculationExecutionError::with_hf(cause, HfOutcome::from(retained))
            },
        )
    }
}

impl HfSolution<Unrestricted, Converged> {
    /// Evaluates MP2 using this converged reference without rerunning HF.
    ///
    /// # Errors
    /// Returns an error retaining HF if AO ERIs are absent or MP2 fails.
    pub fn mp2(&self, config: Mp2Config) -> Result<Mp2Result, CalculationExecutionError> {
        Mp2Calculation::mp2(self, config)
    }

    /// Evaluates MP2 with runtime controls and MP2 progress events.
    ///
    /// # Errors
    /// Returns an error retaining HF if MP2 fails or is cancelled.
    pub fn mp2_with_context(
        &self,
        config: Mp2Config,
        context: ExecutionContext<'_, impl FnMut(CalculationEvent<'_>)>,
    ) -> Result<Mp2Result, CalculationExecutionError> {
        Mp2Calculation::mp2_with_context(self, config, context)
    }

    fn mp2_with_report(
        &self,
        config: Mp2Config,
        report: &mut impl FnMut(crate::mp2::Mp2MemoryPlan),
        token: crate::cancellation::CancellationToken<'_>,
    ) -> Result<Mp2Result, CalculationExecutionError> {
        let orbitals = self.as_scf();
        let spin = |coefficients, energies, occupied| Mp2SpinInput {
            mo_coefficients: coefficients,
            orbital_energies: energies,
            occupied_orbitals: occupied,
            frozen_orbitals: config.frozen_orbitals.value,
        };
        let correlation = token
            .check()
            .map_err(mp2::Mp2Error::from)
            .and_then(|()| config.memory_limit.value.resolve().map_err(Into::into))
            .and_then(|budget| {
                let budget = budget.as_u64();
                self.with_mp2_source(budget, token, |source| {
                    mp2::uhf_correlation_energy_with_memory_cancellable(
                        spin(
                            &orbitals.mo_coefficients().alpha,
                            &orbitals.orbital_energies().alpha,
                            orbitals.occupations().alpha,
                        ),
                        spin(
                            &orbitals.mo_coefficients().beta,
                            &orbitals.orbital_energies().beta,
                            orbitals.occupations().beta,
                        ),
                        source,
                        budget,
                        report,
                        token,
                    )
                })
            });
        finish_mp2(
            self.summary().scf.electronic_energy,
            config,
            correlation,
            token,
            |cause| {
                let retained: AnyHfSolution = self.clone().into();
                CalculationExecutionError::with_hf(cause, HfOutcome::from(retained))
            },
        )
    }
}

impl Mp2Calculation for HfSolution<Restricted, Converged> {
    fn mp2_with_context(
        &self,
        config: Mp2Config,
        mut context: ExecutionContext<'_, impl FnMut(CalculationEvent<'_>)>,
    ) -> Result<Mp2Result, CalculationExecutionError> {
        let (token, events) = context.split();
        let result = self.mp2_with_report(
            config,
            &mut |plan| events(CalculationEvent::Mp2Planned(plan)),
            token,
        )?;
        events(CalculationEvent::Mp2Completed {
            hf: self.summary(),
            result: &result,
        });
        Ok(result)
    }
}

impl Mp2Calculation for HfSolution<Unrestricted, Converged> {
    fn mp2_with_context(
        &self,
        config: Mp2Config,
        mut context: ExecutionContext<'_, impl FnMut(CalculationEvent<'_>)>,
    ) -> Result<Mp2Result, CalculationExecutionError> {
        let (token, events) = context.split();
        let result = self.mp2_with_report(
            config,
            &mut |plan| events(CalculationEvent::Mp2Planned(plan)),
            token,
        )?;
        events(CalculationEvent::Mp2Completed {
            hf: self.summary(),
            result: &result,
        });
        Ok(result)
    }
}

impl HfSolution<RestrictedOpenShell, Converged> {
    /// Evaluates MP2 using this converged reference without rerunning HF.
    ///
    /// # Errors
    /// Returns an error retaining HF if AO ERIs are absent or MP2 fails.
    pub fn mp2(&self, config: Mp2Config) -> Result<Mp2Result, CalculationExecutionError> {
        Mp2Calculation::mp2(self, config)
    }

    /// Evaluates MP2 with runtime controls and MP2 progress events.
    ///
    /// # Errors
    /// Returns an error retaining HF if MP2 fails or is cancelled.
    pub fn mp2_with_context(
        &self,
        config: Mp2Config,
        context: ExecutionContext<'_, impl FnMut(CalculationEvent<'_>)>,
    ) -> Result<Mp2Result, CalculationExecutionError> {
        Mp2Calculation::mp2_with_context(self, config, context)
    }

    pub(crate) fn direct_spin_focks(
        &self,
    ) -> Option<&std::sync::Arc<crate::scf::hf::spin::SpinMatrices>> {
        self.as_scf()
            .method_descriptor()
            .3
            .as_ref()?
            .direct_spin_focks()
    }

    fn mp2_with_report(
        &self,
        config: Mp2Config,
        report: &mut impl FnMut(crate::mp2::Mp2MemoryPlan),
        token: crate::cancellation::CancellationToken<'_>,
    ) -> Result<Mp2Result, CalculationExecutionError> {
        let correlation = (|| {
            token.check()?;
            #[cfg(not(feature = "direct-scf"))]
            if self.integral_backend()
                == crate::config::ResolvedIntegralBackend::StoredDensityFitting
            {
                return Err(mp2::Mp2Error::DirectRequiredAfterDensityFitting);
            }
            let budget = config.memory_limit.value.resolve()?.as_u64();
            let descriptor = self.as_scf().method_descriptor();
            let reference = descriptor
                .3
                .as_ref()
                .ok_or(mp2::Mp2Error::MissingRohfReferenceFock)?;
            let occupations = (*self.occupied_orbitals(), config.frozen_orbitals.value);
            let orbitals =
                if self.integral_backend() == crate::config::ResolvedIntegralBackend::Direct {
                    let focks = reference
                        .direct_spin_focks()
                        .ok_or(mp2::Mp2Error::MissingRohfDirectSpinFocks)?;
                    mp2::rohf::prepare_direct(
                        self.mo_coefficients(),
                        occupations,
                        focks,
                        budget,
                        token,
                    )?
                } else {
                    mp2::rohf::prepare(
                        self.mo_coefficients(),
                        occupations,
                        budget,
                        token,
                        |density, workspace| {
                            reference.build(
                                self.integral_backend(),
                                self.ao_eri(),
                                descriptor.2.as_deref(),
                                density,
                                workspace,
                                token,
                            )
                        },
                    )?
                };
            orbitals.energy(budget, report, token, |workspace, evaluate| {
                self.with_mp2_source(workspace, token, evaluate)
            })
        })();
        finish_mp2(
            self.summary().scf.electronic_energy,
            config,
            correlation,
            token,
            |cause| {
                CalculationExecutionError::with_hf(
                    cause,
                    HfOutcome::from(AnyHfSolution::from(self.clone())),
                )
            },
        )
    }
}

impl Mp2Calculation for HfSolution<RestrictedOpenShell, Converged> {
    fn mp2_with_context(
        &self,
        config: Mp2Config,
        mut context: ExecutionContext<'_, impl FnMut(CalculationEvent<'_>)>,
    ) -> Result<Mp2Result, CalculationExecutionError> {
        let (token, events) = context.split();
        let result = self.mp2_with_report(
            config,
            &mut |plan| events(CalculationEvent::Mp2Planned(plan)),
            token,
        )?;
        events(CalculationEvent::Mp2Completed {
            hf: self.summary(),
            result: &result,
        });
        Ok(result)
    }
}

fn finish_mp2(
    electronic_energy: f64,
    config: Mp2Config,
    correlation: Result<f64, mp2::Mp2Error>,
    token: crate::cancellation::CancellationToken<'_>,
    on_error: impl FnOnce(CalculationError) -> CalculationExecutionError,
) -> Result<Mp2Result, CalculationExecutionError> {
    let correlation_energy = match correlation {
        Ok(energy) => energy,
        Err(mp2::Mp2Error::Cancelled(error)) => return Err(on_error(error.into())),
        Err(error) => {
            let span = match error {
                mp2::Mp2Error::InvalidFrozenOrbitalCount { .. } => config.frozen_orbitals.span,
                mp2::Mp2Error::InvalidMemoryLimit
                | mp2::Mp2Error::InsufficientMemory { .. }
                | mp2::Mp2Error::MemoryDiscovery(_)
                | mp2::Mp2Error::SizeOverflow => config.memory_limit.span,
                _ => None,
            };
            let cause = CalculationError::Mp2 { error, span };
            return Err(on_error(cause));
        }
    };

    token.check().map_err(|error| on_error(error.into()))?;
    Ok(Mp2Result {
        correlation_energy,
        electronic_energy: electronic_energy + correlation_energy,
    })
}

#[cfg(test)]
mod clone_tests {
    use super::{AnyHfSolution, HfSolution};
    use crate::scf::hf::reference::Restricted;

    struct NonCloneState;

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn solutions_are_cloneable_without_cloning_the_state_marker() {
        fn assert_clone<T: Clone>() {}

        assert_clone::<HfSolution<Restricted, NonCloneState>>();
        assert_clone::<AnyHfSolution<NonCloneState>>();
    }
}
