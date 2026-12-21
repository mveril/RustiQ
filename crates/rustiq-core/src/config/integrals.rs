use super::{validated::PositiveFiniteF64, Located, MemoryLimit};

/// Default Schwarz screening threshold for electron-repulsion integrals.
pub const DEFAULT_ERI_SCHWARZ_THRESHOLD: f64 = 1e-12;

/// Requested strategy for evaluating electron-repulsion integrals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum IntegralStrategy {
    /// Prefer stored ERIs when the backend fits the budget, then try Direct HF
    /// if available.
    #[default]
    Auto,
    /// Materialize and reuse conventional AO integrals or density-fitting factors.
    Stored,
    /// Evaluate contractions directly without storing the AO ERI tensor.
    Direct,
}

/// Representation of the AO electron-repulsion integrals.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum IntegralRepresentation {
    /// Conventional four-center integrals.
    #[default]
    Conventional,
    /// Approximate Coulomb and exchange using an explicit auxiliary basis.
    DensityFitting(DensityFittingConfig),
}

/// Settings specific to density-fitted electron-repulsion integrals.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DensityFittingConfig {
    /// Label of the auxiliary basis supplied during preparation.
    pub auxiliary_basis: String,
}

impl DensityFittingConfig {
    /// Select the auxiliary basis by its requested label.
    #[must_use]
    pub fn new(auxiliary_basis: impl Into<String>) -> Self {
        Self {
            auxiliary_basis: auxiliary_basis.into(),
        }
    }
}

/// Supported combinations of integral representation and evaluation strategy.
///
/// Unlike [`IntegralStrategy`], this type cannot represent automatic selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ResolvedIntegralBackend {
    /// Materialized AO electron-repulsion integrals.
    Stored,
    /// Direct contraction without materializing the AO ERI tensor.
    Direct,
    /// Stored fitting factors for Coulomb and exchange.
    StoredDensityFitting,
}

/// Previous name for the resolved integral backend.
pub type ResolvedIntegralStrategy = ResolvedIntegralBackend;

impl From<ResolvedIntegralBackend> for IntegralStrategy {
    /// Return the storage strategy, independently of the integral representation.
    fn from(backend: ResolvedIntegralBackend) -> Self {
        match backend {
            ResolvedIntegralBackend::Stored | ResolvedIntegralBackend::StoredDensityFitting => {
                Self::Stored
            }
            ResolvedIntegralBackend::Direct => Self::Direct,
        }
    }
}

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct IntegralConfig {
    /// Requested AO electron-repulsion integral representation.
    pub representation: Located<IntegralRepresentation>,
    /// Requested AO electron-repulsion integral strategy.
    pub strategy: Located<IntegralStrategy>,
    /// Schwarz screening cutoff for ERIs. Larger values discard more small
    /// integrals, reducing ERI computation time at the cost of accuracy;
    /// `None` disables screening. Density fitting does not use this cutoff.
    pub schwarz_threshold: Located<Option<PositiveFiniteF64>>,
    /// Budget for integral backend admission. Native stored ERIs and artifact
    /// loads check the packed payload size. Fresh experimental stored ERIs
    /// also budget for estimated workspace, and Direct HF uses a workspace
    /// estimate. Density fitting estimates factor storage and construction workspace.
    pub memory_limit: Located<MemoryLimit>,
}

impl IntegralConfig {
    /// Whether HF may use a stored conventional AO ERI artifact.
    #[must_use]
    pub fn allows_stored_ao_eri(&self) -> bool {
        self.representation.value == IntegralRepresentation::Conventional
            && matches!(
                self.strategy.value,
                IntegralStrategy::Auto | IntegralStrategy::Stored
            )
    }
}

impl Default for IntegralConfig {
    fn default() -> Self {
        Self {
            representation: IntegralRepresentation::default().into(),
            strategy: IntegralStrategy::Auto.into(),
            schwarz_threshold: Some(
                PositiveFiniteF64::try_new(DEFAULT_ERI_SCHWARZ_THRESHOLD)
                    .expect("default ERI Schwarz threshold is valid"),
            )
            .into(),
            memory_limit: MemoryLimit::Auto.into(),
        }
    }
}
