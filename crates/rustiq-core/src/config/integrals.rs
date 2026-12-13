use super::{validated::PositiveFiniteF64, Located, MemoryLimit};

/// Default Schwarz screening threshold for electron-repulsion integrals.
pub const DEFAULT_ERI_SCHWARZ_THRESHOLD: f64 = 1e-12;

/// Requested strategy for evaluating electron-repulsion integrals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum IntegralStrategy {
    /// Let the calculation select an available strategy.
    #[default]
    Auto,
    /// Materialize and reuse the AO electron-repulsion integrals.
    Stored,
    /// Evaluate contractions directly without storing the AO ERI tensor.
    Direct,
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
    /// Maximum bytes used by the AO ERI payload, excluding other allocations.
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
