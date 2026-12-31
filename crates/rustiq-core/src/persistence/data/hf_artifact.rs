use std::sync::Arc;

use nalgebra::{DMatrix, DVector};
use relative_path::RelativePath;
use serde::{Deserialize, Serialize};

use super::{artifact::private, Artifact, RustiQData, HF_ARTIFACT};
use crate::{
    calculation::{AnyHfSolution, PreparedCalculation},
    config::{ResolvedHfMethod, ResolvedIntegralBackend},
    persistence::{ArtifactError, Sha256Digest},
};

pub(super) const HF_PATH: &str = "orbitals/converged-hf.json";
pub(super) const HF_REPRESENTATION: &str = "rustiq-converged-hf-orbitals-v1";
pub(super) const HF_REPRESENTATION_V2: &str = "rustiq-converged-hf-orbitals-v2";
const MAX_HF_BYTES: u64 = 256 * 1024 * 1024;

/// Converged HF orbitals, independently owned and cheap to clone. Contains no AO integrals.
/// Restoring a stored HF reference for post-SCF execution requires compatible AO integrals.
/// Direct and density-fitted references can regenerate conventional integrals on demand.
#[derive(Clone, Debug)]
pub struct ConvergedHf(Arc<HfRecord>);

/// One spatial-orbital channel. Coefficients are column-major, in original AO row order.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HfOrbitalChannel {
    coefficients: Vec<f64>,
    energies: Vec<f64>,
    occupied: u64,
}
impl HfOrbitalChannel {
    /// Borrows column-major coefficients; the parent artifact supplies the AO row count.
    #[must_use]
    pub fn coefficients(&self) -> &[f64] {
        &self.coefficients
    }
    /// Orbital energies in Hartree, in coefficient-column order.
    #[must_use]
    pub fn energies(&self) -> &[f64] {
        &self.energies
    }
    /// Number of occupied columns, forming a prefix of the channel.
    #[must_use]
    pub fn occupied(&self) -> u64 {
        self.occupied
    }
    fn from_solution(c: &DMatrix<f64>, e: &DVector<f64>, occupied: usize) -> Self {
        Self {
            coefficients: c.as_slice().to_vec(),
            energies: e.as_slice().to_vec(),
            occupied: occupied as u64,
        }
    }
}

/// Reference-specific orbital layout; RHF orbitals are doubly occupied, UHF singly occupied.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "reference", rename_all = "lowercase", deny_unknown_fields)]
pub enum HfOrbitals<C = HfOrbitalChannel> {
    Rhf(RhfOrbitals<C>),
    Uhf(UhfOrbitals<C>),
    Rohf(RohfOrbitals<C>),
}

/// Shared spatial orbitals whose occupied columns each hold two electrons.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RhfOrbitals<C = HfOrbitalChannel> {
    pub shared: C,
}

/// Shared orbitals with separate alpha and beta occupation counts.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RohfOrbitals<C = HfOrbitalChannel> {
    /// Shared orbital data, including the alpha occupation count.
    pub shared: C,
    pub beta_occupied: u64,
}

/// Independent spin channels whose occupied columns each hold one electron.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UhfOrbitals<C = HfOrbitalChannel> {
    #[serde(flatten)]
    pub channels: Spin<C>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HfRecord<O = HfOrbitals, F = Arc<crate::scf::hf::spin::SpinMatrices>> {
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    integral_backend: Option<PersistedIntegralBackend>,
    identity: Sha256Digest,
    basis_dimension: u64,
    effective_rank: u64,
    iterations: u64,
    electronic_energy: f64,
    nuclear_repulsion_energy: f64,
    total_energy: f64,
    delta_energy: f64,
    residual_norm: f64,
    linear_dependency_threshold: f64,
    // S^2, ideal S^2, and contamination, absent for RHF.
    spin: Option<[f64; 3]>,
    orbitals: O,
    // Optional on older V2 Direct ROHF records, required for executing MBPT(2).
    #[serde(skip_serializing_if = "Option::is_none")]
    rohf_direct_spin_focks: Option<F>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum PersistedIntegralBackend {
    Stored,
    Direct,
    DensityFitting,
}

impl From<ResolvedIntegralBackend> for PersistedIntegralBackend {
    fn from(backend: ResolvedIntegralBackend) -> Self {
        match backend {
            ResolvedIntegralBackend::Stored => Self::Stored,
            ResolvedIntegralBackend::Direct => Self::Direct,
            ResolvedIntegralBackend::StoredDensityFitting => Self::DensityFitting,
        }
    }
}

impl From<PersistedIntegralBackend> for ResolvedIntegralBackend {
    fn from(backend: PersistedIntegralBackend) -> Self {
        match backend {
            PersistedIntegralBackend::Stored => Self::Stored,
            PersistedIntegralBackend::Direct => Self::Direct,
            PersistedIntegralBackend::DensityFitting => Self::StoredDensityFitting,
        }
    }
}

impl ConvergedHf {
    /// Copies orbital data from a converged solution, preserving its originating HF identity.
    /// AO integrals are neither copied nor retained.
    ///
    /// # Errors
    /// Returns an error if the solution lacks a portable scientific identity.
    pub fn from_solution(solution: &AnyHfSolution) -> Result<Self, ArtifactError> {
        match solution {
            AnyHfSolution::RestrictedOpenShell(hf) => hf.as_scf().to_artifact(),
            AnyHfSolution::Restricted(hf) => hf.as_scf().to_artifact(),
            AnyHfSolution::Unrestricted(hf) => hf.as_scf().to_artifact(),
        }
    }

    fn from_runtime(solution: &AnyHfSolution) -> Result<Self, ArtifactError> {
        let s = &solution.summary().scf;
        let orbitals = match solution {
            AnyHfSolution::RestrictedOpenShell(hf) => HfOrbitals::Rohf(RohfOrbitals {
                shared: HfOrbitalChannel::from_solution(
                    hf.mo_coefficients(),
                    hf.orbital_energies(),
                    hf.occupied_orbitals().alpha,
                ),
                beta_occupied: hf.occupied_orbitals().beta as u64,
            }),
            AnyHfSolution::Restricted(hf) => HfOrbitals::Rhf(RhfOrbitals {
                shared: HfOrbitalChannel::from_solution(
                    hf.mo_coefficients(),
                    hf.orbital_energies(),
                    *hf.occupied_orbitals(),
                ),
            }),
            AnyHfSolution::Unrestricted(hf) => HfOrbitals::Uhf(UhfOrbitals {
                channels: Spin {
                    alpha: HfOrbitalChannel::from_solution(
                        &hf.mo_coefficients().alpha,
                        &hf.orbital_energies().alpha,
                        hf.occupied_orbitals().alpha,
                    ),
                    beta: HfOrbitalChannel::from_solution(
                        &hf.mo_coefficients().beta,
                        &hf.orbital_energies().beta,
                        hf.occupied_orbitals().beta,
                    ),
                },
            }),
        };
        let rohf_direct_spin_focks = match solution {
            AnyHfSolution::RestrictedOpenShell(hf) => hf.direct_spin_focks().cloned(),
            _ => None,
        };
        Ok(Self(Arc::new(HfRecord {
            version: 2,
            integral_backend: Some(solution.integral_backend().into()),
            identity: solution
                .summary()
                .persistence_identity
                .ok_or_else(|| invalid("solution has no portable HF identity"))?,
            basis_dimension: s.orthogonalization.basis_dimension as u64,
            effective_rank: s.orthogonalization.effective_rank as u64,
            iterations: s.iterations as u64,
            electronic_energy: s.electronic_energy,
            nuclear_repulsion_energy: s.nuclear_repulsion_energy,
            total_energy: s.total_energy,
            delta_energy: s.delta_energy,
            residual_norm: s.residual_norm,
            linear_dependency_threshold: s.orthogonalization.relative_threshold,
            spin: s
                .spin
                .map(|v| [v.s_squared, v.ideal_s_squared, v.spin_contamination]),
            orbitals,
            rohf_direct_spin_focks,
        })))
    }
    /// HF context identity, distinct from the entry's AO ERI identity.
    /// A density-fitted context also identifies its auxiliary basis and fitting parameters.
    #[must_use]
    pub fn identity(&self) -> Sha256Digest {
        self.0.identity
    }
    #[must_use]
    pub fn version(&self) -> u32 {
        self.0.version
    }
    /// Actual HF backend. V1 artifacts predate direct HF and used stored integrals.
    #[must_use]
    pub fn integral_backend(&self) -> ResolvedIntegralBackend {
        self.0.integral_backend()
    }
    #[must_use]
    pub fn linear_dependency_threshold(&self) -> f64 {
        self.0.linear_dependency_threshold
    }
    #[must_use]
    pub fn orbitals(&self) -> &HfOrbitals {
        &self.0.orbitals
    }
    #[must_use]
    pub fn basis_dimension(&self) -> u64 {
        self.0.basis_dimension
    }
    #[must_use]
    pub fn effective_rank(&self) -> u64 {
        self.0.effective_rank
    }
    /// Electronic, nuclear repulsion, and total HF energies, respectively, in Hartree.
    #[must_use]
    pub fn energies(&self) -> [f64; 3] {
        [
            self.0.electronic_energy,
            self.0.nuclear_repulsion_energy,
            self.0.total_energy,
        ]
    }
    #[must_use]
    pub fn iterations(&self) -> u64 {
        self.0.iterations
    }
    /// Final absolute energy change (Hartree) and SCF residual norm.
    #[must_use]
    pub fn convergence(&self) -> [f64; 2] {
        [self.0.delta_energy, self.0.residual_norm]
    }
    /// S^2, ideal S^2, and spin contamination for UHF.
    #[must_use]
    pub fn spin(&self) -> Option<[f64; 3]> {
        self.0.spin
    }

    pub(super) fn validate(&self, data: &RustiQData) -> Result<(), ArtifactError> {
        if let Some(focks) = &self.0.rohf_direct_spin_focks {
            let rank =
                usize::try_from(self.0.effective_rank).map_err(|_| invalid("HF rank overflow"))?;
            for matrix in [&focks.alpha, &focks.beta] {
                if matrix.shape() != (rank, rank) || matrix.iter().any(|value| !value.is_finite()) {
                    return Err(invalid(
                        "invalid Direct ROHF spin Fock dimensions or values",
                    ));
                }
            }
        }
        self.0.validate(
            data,
            |c| c.occupied,
            |c| {
                let r = &self.0;
                if c.energies.len() as u64 != r.effective_rank
                    || r.basis_dimension.checked_mul(r.effective_rank)
                        != Some(c.coefficients.len() as u64)
                    || c.coefficients
                        .iter()
                        .chain(&c.energies)
                        .any(|v| !v.is_finite())
                {
                    Err(invalid(
                        "invalid HF orbital dimensions, occupations or values",
                    ))
                } else {
                    Ok(())
                }
            },
        )
    }
}

impl<C, F> HfRecord<HfOrbitals<C>, F> {
    fn validate_representation(&self) -> Result<(), ArtifactError> {
        if !matches!(
            (self.version, self.integral_backend),
            (1, None) | (2, Some(_))
        ) {
            return Err(ArtifactError::UnsupportedRepresentation(format!(
                "HF version {}",
                self.version
            )));
        }
        if self.rohf_direct_spin_focks.is_some()
            && (self.integral_backend() != ResolvedIntegralBackend::Direct
                || !matches!(self.orbitals, HfOrbitals::Rohf(_)))
        {
            return Err(invalid(
                "reference spin Focks are only supported on Direct ROHF",
            ));
        }
        Ok(())
    }

    fn validate(
        &self,
        data: &RustiQData,
        occupied_count: impl Fn(&C) -> u64,
        check_values: impl Fn(&C) -> Result<(), ArtifactError>,
    ) -> Result<(), ArtifactError> {
        let context = data
            .context
            .as_ref()
            .ok_or_else(|| invalid("HF requires resolved context"))?;
        let r = self;
        r.validate_representation()?;
        if context.has_density_fitting()
            != (r.integral_backend() == ResolvedIntegralBackend::StoredDensityFitting)
        {
            return Err(invalid("HF backend disagrees with density fitting context"));
        }
        if context
            .0
            .hf_identity()
            .map_err(|e| invalid(&e.to_string()))?
            != r.identity
        {
            return Err(invalid("HF identity disagrees with resolved context"));
        }
        if context.0.computation_version() != crate::persistence::AO_ERI_COMPUTATION_VERSION {
            return Err(ArtifactError::UnsupportedRepresentation(
                "HF AO computation version".into(),
            ));
        }
        let n = context.basis().len() as u64;
        let rank = r.effective_rank;
        if r.basis_dimension != n
            || rank == 0
            || rank > n
            || r.iterations == 0
            || r.iterations > context.max_iterations() as u64
        {
            return Err(invalid("invalid HF dimensions or iteration count"));
        }
        let finite = [
            r.electronic_energy,
            r.nuclear_repulsion_energy,
            r.total_energy,
            r.delta_energy,
            r.residual_norm,
            r.linear_dependency_threshold,
        ];
        if finite.iter().any(|v| !v.is_finite())
            || r.spin.is_some_and(|v| v.iter().any(|x| !x.is_finite()))
            || r.delta_energy < 0.0
            || r.residual_norm < 0.0
            || r.delta_energy >= context.convergence_threshold()
            || r.residual_norm >= context.convergence_threshold()
            || r.linear_dependency_threshold.to_bits()
                != context.linear_dependency_threshold().to_bits()
        {
            return Err(invalid("invalid HF convergence metadata"));
        }
        let electrons =
            context.atoms().map(|(z, _)| i64::from(z)).sum::<i64>() - i64::from(context.charge());
        let unpaired = i64::from(context.multiplicity()) - 1;
        let alpha = u64::try_from(electrons.midpoint(unpaired))
            .map_err(|_| invalid("invalid electrons"))?;
        let beta =
            u64::try_from((electrons - unpaired) / 2).map_err(|_| invalid("invalid electrons"))?;
        let check = |channel: &C, expected| {
            let occupied = occupied_count(channel);
            if occupied != expected || occupied > rank {
                return Err(invalid("invalid HF orbital occupations"));
            }
            check_values(channel)
        };
        match (&r.orbitals, context.hf_method()) {
            (HfOrbitals::Rhf(RhfOrbitals { shared }), ResolvedHfMethod::Rhf)
                if r.spin.is_none() =>
            {
                check(shared, alpha)
            }
            (
                HfOrbitals::Uhf(UhfOrbitals {
                    channels: Spin { alpha: a, beta: b },
                }),
                ResolvedHfMethod::Uhf,
            ) if r.spin.is_some() => {
                check(a, alpha)?;
                check(b, beta)
            }
            (
                HfOrbitals::Rohf(RohfOrbitals {
                    shared,
                    beta_occupied,
                }),
                ResolvedHfMethod::Rohf,
            ) if r.spin.is_some() && *beta_occupied == beta => check(shared, alpha),
            _ => Err(invalid("HF reference disagrees with context")),
        }
    }
}
fn invalid(message: &str) -> ArtifactError {
    ArtifactError::InvalidMetadata(message.into())
}

/// Typed marker for converged HF orbital data, stored separately from AO integrals.
pub struct ConvergedHfArtifact;
impl private::Sealed for ConvergedHfArtifact {}
impl Artifact for ConvergedHfArtifact {
    type Value = ConvergedHf;
    const NAME: &'static str = HF_ARTIFACT;
    fn is_present(data: &RustiQData) -> bool {
        data.manifest.artifacts.contains_key(Self::NAME)
    }
    fn is_compatible(data: &RustiQData, calculation: &PreparedCalculation) -> bool {
        let requested = crate::persistence::calculation::Snapshot::from_calculation(calculation)
            .ok()
            .and_then(|s| s.hf_identity().ok());
        requested.is_some()
            && requested == data.context.as_ref().and_then(|c| c.0.hf_identity().ok())
    }
    fn borrow(value: &ConvergedHf) -> super::ArtifactRef<'_> {
        super::ArtifactRef::hf(value)
    }
    fn get(data: &RustiQData) -> Result<Option<ConvergedHf>, ArtifactError> {
        let Some(a) = data.manifest.artifacts.get(Self::NAME) else {
            return Ok(None);
        };
        let (record, source) = Self::read_record(data, a)?;
        let record = record.read_orbitals::<DMatrix<f64>, DVector<f64>, _>(
            source,
            |coefficients, energies, occupied| HfOrbitalChannel {
                coefficients: coefficients.data.into(),
                energies: energies.data.into(),
                occupied,
            },
        )?;
        let common = record.with_orbitals((), None::<()>);
        let value = ConvergedHf(Arc::new(
            common.with_orbitals(record.orbitals, record.rohf_direct_spin_focks.map(Arc::new)),
        ));
        value.validate(data)?;
        Ok(Some(value))
    }

    fn check(data: &RustiQData) -> Result<(), ArtifactError> {
        let artifact = data
            .manifest
            .artifacts
            .get(Self::NAME)
            .ok_or(ArtifactError::Missing)?;
        let (record, source) = Self::read_record(data, artifact)?;
        let checked = record
            .read_orbitals::<CheckedNpy<DMatrix<f64>>, CheckedNpy<DVector<f64>>, _>(
                source,
                |_, _, occupied| occupied,
            )?;
        checked.validate(data, |occupied| *occupied, |_| Ok(()))
    }
}

impl ConvergedHfArtifact {
    fn read_record<'a>(
        data: &'a RustiQData,
        a: &crate::persistence::ArtifactManifest,
    ) -> Result<(StoredHfRecord, &'a Storage), ArtifactError> {
        if !matches!(
            a.representation.as_str(),
            HF_REPRESENTATION | HF_REPRESENTATION_V2
        ) {
            return Err(ArtifactError::UnsupportedRepresentation(
                a.representation.clone(),
            ));
        }
        if a.path.as_str() != HF_PATH {
            return Err(ArtifactError::InvalidPath(a.path.to_string()));
        }
        if a.size > MAX_HF_BYTES {
            return Err(invalid("HF payload exceeds size limit"));
        }
        let source = data
            .artifact_source(Self::NAME)
            .ok_or(ArtifactError::Missing)?;
        if source.artifact_size(&a.path)? != a.size {
            return Err(ArtifactError::IntegrityMismatch(a.path.to_string()));
        }
        let metadata = source.artifact_metadata(&a.path)?;
        if metadata.size != a.size || metadata.digest != a.digest {
            return Err(ArtifactError::IntegrityMismatch(a.path.to_string()));
        }
        let record: StoredHfRecord = source
            .read_json(RelativePath::new(HF_PATH), MAX_HF_BYTES)
            .map_err(|e| invalid(&e.to_string()))?;
        if !matches!(
            (a.representation.as_str(), record.version),
            (HF_REPRESENTATION, 1) | (HF_REPRESENTATION_V2, 2)
        ) {
            return Err(invalid("HF representation and version disagree"));
        }
        Ok((record, source))
    }
}

impl RustiQData {
    /// Checks the supported HF context identity without loading orbital data.
    /// This does not verify payload integrity or make the artifact executable.
    #[must_use]
    pub fn hf_is_compatible(&self, calculation: &PreparedCalculation) -> bool {
        ConvergedHfArtifact::is_present(self)
            && (self
                .manifest
                .artifacts
                .get(ConvergedHfArtifact::NAME)
                .is_some_and(|a| {
                    matches!(
                        a.representation.as_str(),
                        HF_REPRESENTATION | HF_REPRESENTATION_V2
                    )
                }))
            && ConvergedHfArtifact::is_compatible(self, calculation)
    }
}

impl ConvergedHf {
    pub(super) fn write_to(
        &self,
        destination: &mut Storage,
    ) -> Result<crate::persistence::ArtifactManifest, ArtifactError> {
        let record = self.0.store(destination)?;
        let metadata = destination
            .write_json(RelativePath::new(HF_PATH), &record)
            .map_err(|e| invalid(&e.to_string()))?;
        if metadata.size > MAX_HF_BYTES {
            return Err(invalid("HF payload exceeds size limit"));
        }
        Ok(crate::persistence::ArtifactManifest {
            path: HF_PATH.into(),
            representation: if self.0.version == 2 {
                HF_REPRESENTATION_V2
            } else {
                HF_REPRESENTATION
            }
            .into(),
            size: metadata.size,
            digest: metadata.digest,
            attributes: crate::persistence::ArtifactAttributes::Unknown(
                std::collections::BTreeMap::default(),
            ),
        })
    }
}

/// Forwards the orbital leaves without decoding or retaining their arrays.
pub(super) fn copy_payloads(
    source: &Storage,
    destination: &mut Storage,
) -> Result<(), ArtifactError> {
    let record: StoredHfRecord = source
        .read_json(RelativePath::new(HF_PATH), MAX_HF_BYTES)
        .map_err(|e| invalid(&e.to_string()))?;
    if let Some(focks) = &record.rohf_direct_spin_focks {
        focks
            .alpha
            .copy_to(source, destination, "orbitals/reference-fock/alpha")?;
        focks
            .beta
            .copy_to(source, destination, "orbitals/reference-fock/beta")?;
    }
    let copy = |channel: &StoredChannel,
                coefficient_stem: &str,
                energy_stem: &str,
                destination: &mut Storage| {
        channel
            .coefficients
            .copy_to(source, destination, coefficient_stem)?;
        channel.energies.copy_to(source, destination, energy_stem)
    };
    match &record.orbitals {
        HfOrbitals::Rhf(RhfOrbitals { shared }) | HfOrbitals::Rohf(RohfOrbitals { shared, .. }) => {
            copy(
                shared,
                "orbitals/coefficients",
                "orbitals/energies",
                destination,
            )
        }
        HfOrbitals::Uhf(UhfOrbitals {
            channels: Spin { alpha, beta },
        }) => {
            copy(
                alpha,
                "orbitals/coefficients/alpha",
                "orbitals/energies/alpha",
                destination,
            )?;
            copy(
                beta,
                "orbitals/coefficients/beta",
                "orbitals/energies/beta",
                destination,
            )
        }
    }
}

mod restore;
#[cfg(test)]
mod tests;

macro_rules! persist_hf {
    ($reference:ty) => {
        impl crate::persistence::PersistScf for crate::calculation::HfMethodDescriptor<$reference> {
            type Artifact = ConvergedHfArtifact;
            fn to_artifact(
                solution: &crate::calculation::ScfSolution<Self>,
            ) -> Result<ConvergedHf, ArtifactError> {
                // Clone shares the solution allocation; conversion never copies retained ERIs.
                let runtime: AnyHfSolution = solution.clone().into();
                ConvergedHf::from_runtime(&runtime)
            }
        }
    };
}
persist_hf!(crate::calculation::Restricted);
persist_hf!(crate::calculation::Unrestricted);
persist_hf!(crate::calculation::RestrictedOpenShell);

use crate::calculation::Spin;
use crate::persistence::payload::{CheckedNpy, MatrixSlice, Payload, PayloadRef, PayloadWrite};
use crate::persistence::Storage;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredChannel {
    coefficients: PayloadRef,
    energies: PayloadRef,
    occupied: u64,
}

type StoredHfRecord = HfRecord<HfOrbitals<StoredChannel>, Spin<PayloadRef>>;

impl<O, F> HfRecord<O, F> {
    // Validated V1 records omit the field; V2 records must provide it.
    fn integral_backend(&self) -> ResolvedIntegralBackend {
        self.integral_backend
            .map_or(ResolvedIntegralBackend::Stored, Into::into)
    }

    fn with_orbitals<P, G>(
        &self,
        orbitals: P,
        rohf_direct_spin_focks: Option<G>,
    ) -> HfRecord<P, G> {
        HfRecord {
            version: self.version,
            integral_backend: self.integral_backend,
            identity: self.identity,
            basis_dimension: self.basis_dimension,
            effective_rank: self.effective_rank,
            iterations: self.iterations,
            electronic_energy: self.electronic_energy,
            nuclear_repulsion_energy: self.nuclear_repulsion_energy,
            total_energy: self.total_energy,
            delta_energy: self.delta_energy,
            residual_norm: self.residual_norm,
            linear_dependency_threshold: self.linear_dependency_threshold,
            spin: self.spin,
            orbitals,
            rohf_direct_spin_focks,
        }
    }
}

impl HfRecord {
    fn store(&self, storage: &mut Storage) -> Result<StoredHfRecord, ArtifactError> {
        let channel = |storage: &mut Storage,
                       c: &HfOrbitalChannel,
                       stem: &str|
         -> Result<StoredChannel, ArtifactError> {
            let rows = usize::try_from(self.basis_dimension)
                .map_err(|_| invalid("HF dimension overflow"))?;
            let cols = c.energies.len();
            Ok(StoredChannel {
                coefficients: MatrixSlice {
                    values: &c.coefficients,
                    shape: (rows, cols),
                    order: npyz::Order::Fortran,
                }
                .save_payload(storage, &format!("{stem}/coefficients"))?,
                energies: c
                    .energies
                    .as_slice()
                    .save_payload(storage, &format!("{stem}/energies"))?,
                occupied: c.occupied,
            })
        };
        let orbitals = match &self.orbitals {
            HfOrbitals::Rhf(RhfOrbitals { shared }) => HfOrbitals::Rhf(RhfOrbitals {
                shared: channel(storage, shared, "orbitals")?,
            }),
            HfOrbitals::Rohf(RohfOrbitals {
                shared,
                beta_occupied,
            }) => HfOrbitals::Rohf(RohfOrbitals {
                shared: channel(storage, shared, "orbitals")?,
                beta_occupied: *beta_occupied,
            }),
            HfOrbitals::Uhf(UhfOrbitals { channels }) => {
                let rows = usize::try_from(self.basis_dimension)
                    .map_err(|_| invalid("HF dimension overflow"))?;
                let coefficients = channels
                    .as_ref()
                    .map(|c| MatrixSlice {
                        values: &c.coefficients,
                        shape: (rows, c.energies.len()),
                        order: npyz::Order::Fortran,
                    })
                    .save_payload(storage, "orbitals/coefficients")?;
                let energies = channels
                    .as_ref()
                    .map(|c| c.energies.as_slice())
                    .save_payload(storage, "orbitals/energies")?;
                HfOrbitals::Uhf(UhfOrbitals {
                    channels: coefficients
                        .zip_map(energies, |coefficients, energies| (coefficients, energies))
                        .zip_map(channels.as_ref(), |(coefficients, energies), c| {
                            StoredChannel {
                                coefficients,
                                energies,
                                occupied: c.occupied,
                            }
                        }),
                })
            }
        };
        let focks = self
            .rohf_direct_spin_focks
            .as_ref()
            .map(|focks| {
                focks
                    .as_ref()
                    .as_ref()
                    .map(MatrixSlice::from)
                    .save_payload(storage, "orbitals/reference-fock")
            })
            .transpose()?;
        Ok(self.with_orbitals(orbitals, focks))
    }
}

impl StoredHfRecord {
    fn read_orbitals<M, V, C>(
        self,
        storage: &Storage,
        channel: impl Fn(M, V, u64) -> C,
    ) -> Result<HfRecord<HfOrbitals<C>, Spin<M>>, ArtifactError>
    where
        M: Payload<Reference = PayloadRef, Shape = (usize, usize)>,
        V: Payload<Reference = PayloadRef, Shape = (usize, usize)>,
    {
        let rows =
            usize::try_from(self.basis_dimension).map_err(|_| invalid("HF dimension overflow"))?;
        let cols =
            usize::try_from(self.effective_rank).map_err(|_| invalid("HF dimension overflow"))?;
        let record = self.with_orbitals((), None::<()>);
        let focks = self
            .rohf_direct_spin_focks
            .map(|focks| Spin::<M>::load(storage, "orbitals/reference-fock", focks, (cols, cols)))
            .transpose()?;
        let orbitals = match self.orbitals {
            HfOrbitals::Rhf(RhfOrbitals { shared }) => HfOrbitals::Rhf(RhfOrbitals {
                shared: channel(
                    M::load(
                        storage,
                        "orbitals/coefficients",
                        shared.coefficients,
                        (rows, cols),
                    )?,
                    V::load(storage, "orbitals/energies", shared.energies, (cols, 1))?,
                    shared.occupied,
                ),
            }),
            HfOrbitals::Rohf(RohfOrbitals {
                shared,
                beta_occupied,
            }) => HfOrbitals::Rohf(RohfOrbitals {
                shared: channel(
                    M::load(
                        storage,
                        "orbitals/coefficients",
                        shared.coefficients,
                        (rows, cols),
                    )?,
                    V::load(storage, "orbitals/energies", shared.energies, (cols, 1))?,
                    shared.occupied,
                ),
                beta_occupied,
            }),
            HfOrbitals::Uhf(UhfOrbitals {
                channels: Spin { alpha, beta },
            }) => {
                let occupied = Spin::new(alpha.occupied, beta.occupied);
                let coefficients = Spin::<M>::load(
                    storage,
                    "orbitals/coefficients",
                    Spin::new(alpha.coefficients, beta.coefficients),
                    (rows, cols),
                )?;
                let energies = Spin::<V>::load(
                    storage,
                    "orbitals/energies",
                    Spin::new(alpha.energies, beta.energies),
                    (cols, 1),
                )?;
                let channels = coefficients
                    .zip_map(energies, |c, e| (c, e))
                    .zip_map(occupied, |(coefficients, energies), occupied| {
                        channel(coefficients, energies, occupied)
                    });
                HfOrbitals::Uhf(UhfOrbitals { channels })
            }
        };
        Ok(record.with_orbitals(orbitals, focks))
    }
}
