use super::{
    Converged, HfMethodDescriptor, HfReferenceKind, HfReferenceMismatch, HfSolution, RhfSolution,
    RohfSolution, ScfSolution, UhfSolution,
};
use crate::{
    calculation::{HfCalculationResult, HfState, ScfResult},
    config::{ResolvedHfMethod, RestrictedMethod, UnrestrictedMethod},
    eri::CompactEri,
    scf::hf::reference::{Restricted, Unrestricted},
};

/// An HF solution whose reference is selected at runtime.
///
/// MP2 is available on the typed, converged HF solutions rather than on this runtime enum, so
/// adding another reference does not imply that an MP2 formulation is supported for it.
///
/// ```compile_fail
/// use rustiq_core::prelude::{
///     AnyHfSolution,
///     Converged,
///     Mp2Calculation,
/// };
///
/// fn require_mp2<T: Mp2Calculation>() {}
///
/// fn main() {
///     require_mp2::<AnyHfSolution<Converged>>();
/// }
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub enum AnyHfSolution<State = Converged> {
    Restricted(RhfSolution<State>),
    Unrestricted(UhfSolution<State>),
    RestrictedOpenShell(RohfSolution<State>),
}

impl<State> Clone for AnyHfSolution<State> {
    fn clone(&self) -> Self {
        match self {
            Self::RestrictedOpenShell(solution) => Self::RestrictedOpenShell(solution.clone()),
            Self::Restricted(solution) => Self::Restricted(solution.clone()),
            Self::Unrestricted(solution) => Self::Unrestricted(solution.clone()),
        }
    }
}

impl<State> AnyHfSolution<State> {
    /// Borrows the stored AO ERIs if present. This never generates integrals.
    #[must_use]
    pub fn ao_eri(&self) -> Option<&CompactEri> {
        match self {
            Self::RestrictedOpenShell(hf) => hf.ao_eri(),
            Self::Restricted(hf) => hf.ao_eri(),
            Self::Unrestricted(hf) => hf.ao_eri(),
        }
    }

    #[must_use]
    pub fn summary(&self) -> &HfCalculationResult {
        match self {
            Self::RestrictedOpenShell(hf) => hf.summary(),
            Self::Restricted(hf) => hf.summary(),
            Self::Unrestricted(hf) => hf.summary(),
        }
    }

    #[must_use]
    pub fn method(&self) -> ResolvedHfMethod {
        match self {
            Self::RestrictedOpenShell(_) => ResolvedHfMethod::Rohf,
            Self::Restricted(hf) => hf.method().into(),
            Self::Unrestricted(hf) => hf.method().into(),
        }
    }

    /// Actual integral backend used for HF.
    #[must_use]
    pub fn integral_backend(&self) -> crate::config::ResolvedIntegralBackend {
        match self {
            Self::RestrictedOpenShell(hf) => hf.integral_backend(),
            Self::Restricted(hf) => hf.integral_backend(),
            Self::Unrestricted(hf) => hf.integral_backend(),
        }
    }

    /// Borrows the restricted solution while preserving its convergence state.
    ///
    /// `AnyHfSolution` itself does not expose MP2; call it on a typed, converged HF variant.
    #[must_use]
    pub fn as_restricted(&self) -> Option<&RhfSolution<State>> {
        match self {
            Self::Restricted(hf) => Some(hf),
            _ => None,
        }
    }

    /// Borrows the unrestricted solution while preserving its convergence state.
    #[must_use]
    pub fn as_unrestricted(&self) -> Option<&UhfSolution<State>> {
        match self {
            Self::Unrestricted(hf) => Some(hf),
            _ => None,
        }
    }

    /// Borrows the shared orbitals and spin occupations of a ROHF solution.
    #[must_use]
    pub fn as_restricted_open_shell(&self) -> Option<&super::RohfSolution<State>> {
        match self {
            Self::RestrictedOpenShell(solution) => Some(solution),
            _ => None,
        }
    }

    /// Takes the ROHF solution without copying its scientific data.
    ///
    /// # Errors
    /// Returns the original solution inside a reference mismatch error for RHF or UHF.
    pub fn into_restricted_open_shell(
        self,
    ) -> Result<super::RohfSolution<State>, HfReferenceMismatch<State>> {
        self.try_into()
    }

    /// Takes the restricted solution without cloning its scientific data.
    ///
    /// # Errors
    /// Returns an error containing the original solution if its reference is unrestricted.
    pub fn into_restricted(self) -> Result<RhfSolution<State>, HfReferenceMismatch<State>> {
        self.try_into()
    }

    /// Takes the unrestricted solution without cloning its scientific data.
    ///
    /// # Errors
    /// Returns an error containing the original solution if its reference is restricted.
    pub fn into_unrestricted(self) -> Result<UhfSolution<State>, HfReferenceMismatch<State>> {
        self.try_into()
    }

    pub(in crate::calculation) fn from_state(
        scf: ScfResult,
        state: HfState<'_>,
        (identity, prepared): (
            Option<crate::persistence::Sha256Digest>,
            &crate::calculation::PreparedCalculation,
        ),
    ) -> Self {
        let basis = prepared.shared_basis();
        match state {
            HfState::Rohf(s) => {
                let parts = s.into_solution_parts();
                let backend_kind = parts.backend.integral_backend();
                Self::RestrictedOpenShell(HfSolution::new_with_core(
                    (crate::scf::hf::reference::RohfMethod, backend_kind, basis),
                    identity,
                    scf,
                    parts.coefficients,
                    parts.energies,
                    parts.occupations,
                    (
                        parts.backend.into_stored_eri(),
                        Some(crate::mp2::rohf::ReferenceFock::new(
                            parts.core,
                            prepared,
                            parts.direct_spin_focks.map(std::sync::Arc::new),
                        )),
                    ),
                ))
            }
            HfState::Rhf(s) => {
                let backend = s.integral_backend();
                let (coefficients, energies, occupations, integrals) = s.into_solution_parts();
                Self::Restricted(HfSolution::new(
                    (RestrictedMethod::Rhf, backend, basis),
                    identity,
                    scf,
                    coefficients,
                    energies,
                    occupations,
                    integrals,
                ))
            }
            HfState::Uhf(s) => {
                let backend = s.integral_backend();
                let (coefficients, energies, occupations, integrals) = s.into_solution_parts();
                Self::Unrestricted(HfSolution::new(
                    (UnrestrictedMethod::Uhf, backend, basis),
                    identity,
                    scf,
                    coefficients,
                    energies,
                    occupations,
                    integrals,
                ))
            }
        }
    }
}

/// Extracts an existing restricted solution without changing its convergence state.
impl<State> TryFrom<AnyHfSolution<State>> for RhfSolution<State> {
    type Error = HfReferenceMismatch<State>;

    fn try_from(hf: AnyHfSolution<State>) -> Result<Self, Self::Error> {
        match hf {
            AnyHfSolution::Restricted(hf) => Ok(hf),
            other @ AnyHfSolution::RestrictedOpenShell(_) => Err(HfReferenceMismatch::new(
                HfReferenceKind::Restricted,
                HfReferenceKind::RestrictedOpenShell,
                other,
            )),
            other @ AnyHfSolution::Unrestricted(_) => Err(HfReferenceMismatch::new(
                HfReferenceKind::Restricted,
                HfReferenceKind::Unrestricted,
                other,
            )),
        }
    }
}

/// Extracts an existing unrestricted solution without changing its convergence state.
impl<State> TryFrom<AnyHfSolution<State>> for UhfSolution<State> {
    type Error = HfReferenceMismatch<State>;

    fn try_from(hf: AnyHfSolution<State>) -> Result<Self, Self::Error> {
        match hf {
            other @ AnyHfSolution::Restricted(_) => Err(HfReferenceMismatch::new(
                HfReferenceKind::Unrestricted,
                HfReferenceKind::Restricted,
                other,
            )),
            AnyHfSolution::Unrestricted(hf) => Ok(hf),
            other @ AnyHfSolution::RestrictedOpenShell(_) => Err(HfReferenceMismatch::new(
                HfReferenceKind::Unrestricted,
                HfReferenceKind::RestrictedOpenShell,
                other,
            )),
        }
    }
}

impl<State> From<RhfSolution<State>> for AnyHfSolution<State> {
    fn from(hf: RhfSolution<State>) -> Self {
        Self::Restricted(hf)
    }
}

impl<State> From<UhfSolution<State>> for AnyHfSolution<State> {
    fn from(hf: UhfSolution<State>) -> Self {
        Self::Unrestricted(hf)
    }
}

/// Wraps restricted generic HF output in its runtime variant without copying data.
impl<State> From<ScfSolution<HfMethodDescriptor<Restricted>, State>> for AnyHfSolution<State> {
    fn from(solution: ScfSolution<HfMethodDescriptor<Restricted>, State>) -> Self {
        RhfSolution::from(solution).into()
    }
}

/// Wraps unrestricted generic HF output in its runtime variant without copying data.
impl<State> From<ScfSolution<HfMethodDescriptor<Unrestricted>, State>> for AnyHfSolution<State> {
    fn from(solution: ScfSolution<HfMethodDescriptor<Unrestricted>, State>) -> Self {
        UhfSolution::from(solution).into()
    }
}

/// Extracts restricted generic HF output, preserving allocation and convergence state.
/// Returns [`HfReferenceMismatch`] if its reference is unrestricted; the error retains the
/// original solution for recovery.
/// The runnable conversion example on [`HfSolution`] exercises this extraction.
impl<State> TryFrom<AnyHfSolution<State>> for ScfSolution<HfMethodDescriptor<Restricted>, State> {
    type Error = HfReferenceMismatch<State>;

    fn try_from(value: AnyHfSolution<State>) -> Result<Self, Self::Error> {
        RhfSolution::<State>::try_from(value).map(Into::into)
    }
}

/// Extracts unrestricted generic HF output, preserving allocation and convergence state.
/// Returns [`HfReferenceMismatch`] if its reference is restricted; the error retains the
/// original solution for recovery.
impl<State> TryFrom<AnyHfSolution<State>> for ScfSolution<HfMethodDescriptor<Unrestricted>, State> {
    type Error = HfReferenceMismatch<State>;

    fn try_from(value: AnyHfSolution<State>) -> Result<Self, Self::Error> {
        UhfSolution::<State>::try_from(value).map(Into::into)
    }
}

impl<State> From<super::RohfSolution<State>> for AnyHfSolution<State> {
    fn from(solution: super::RohfSolution<State>) -> Self {
        Self::RestrictedOpenShell(solution)
    }
}

impl<State> From<ScfSolution<HfMethodDescriptor<crate::calculation::RestrictedOpenShell>, State>>
    for AnyHfSolution<State>
{
    fn from(
        solution: ScfSolution<HfMethodDescriptor<crate::calculation::RestrictedOpenShell>, State>,
    ) -> Self {
        super::RohfSolution::from(solution).into()
    }
}

impl<State> TryFrom<AnyHfSolution<State>> for super::RohfSolution<State> {
    type Error = HfReferenceMismatch<State>;

    fn try_from(solution: AnyHfSolution<State>) -> Result<Self, Self::Error> {
        match solution {
            AnyHfSolution::RestrictedOpenShell(solution) => Ok(solution),
            other => {
                let actual = match other {
                    AnyHfSolution::Restricted(_) => HfReferenceKind::Restricted,
                    _ => HfReferenceKind::Unrestricted,
                };
                Err(HfReferenceMismatch::new(
                    HfReferenceKind::RestrictedOpenShell,
                    actual,
                    other,
                ))
            }
        }
    }
}

impl<State> TryFrom<AnyHfSolution<State>>
    for ScfSolution<HfMethodDescriptor<crate::calculation::RestrictedOpenShell>, State>
{
    type Error = HfReferenceMismatch<State>;

    fn try_from(solution: AnyHfSolution<State>) -> Result<Self, Self::Error> {
        super::RohfSolution::<State>::try_from(solution).map(Into::into)
    }
}
