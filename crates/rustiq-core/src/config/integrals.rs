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
    /// Materialize and reuse the AO electron-repulsion integrals.
    Stored,
    /// Evaluate contractions directly without storing the AO ERI tensor.
    Direct,
}

/// Concrete backend used to evaluate electron-repulsion integrals.
///
/// Unlike [`IntegralStrategy`], this type cannot represent automatic selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ResolvedIntegralStrategy {
    /// Materialized AO electron-repulsion integrals.
    Stored,
    /// Direct contraction without materializing the AO ERI tensor.
    Direct,
}

impl From<ResolvedIntegralStrategy> for IntegralStrategy {
    fn from(backend: ResolvedIntegralStrategy) -> Self {
        match backend {
            ResolvedIntegralStrategy::Stored => Self::Stored,
            ResolvedIntegralStrategy::Direct => Self::Direct,
        }
    }
}

#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct IntegralConfig {
    /// Requested AO electron-repulsion integral strategy.
    pub strategy: Located<IntegralStrategy>,
    /// Schwarz screening cutoff for ERIs. Larger values discard more small
    /// integrals, reducing ERI computation time at the cost of accuracy;
    /// `None` disables screening.
    pub schwarz_threshold: Located<Option<PositiveFiniteF64>>,
    /// Budget for integral backend admission. Native stored ERIs and artifact
    /// loads check the packed payload size. Fresh experimental stored ERIs
    /// also budget for estimated workspace, and Direct HF uses a workspace
    /// estimate.
    pub memory_limit: Located<MemoryLimit>,
}

impl Default for IntegralConfig {
    fn default() -> Self {
        Self {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concrete_backends_convert_to_explicit_strategies() {
        assert_eq!(
            IntegralStrategy::from(ResolvedIntegralStrategy::Stored),
            IntegralStrategy::Stored
        );
        assert_eq!(
            IntegralStrategy::from(ResolvedIntegralStrategy::Direct),
            IntegralStrategy::Direct
        );
    }
}
