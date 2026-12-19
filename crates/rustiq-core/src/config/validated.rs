//! Validated scalar parameters for scientific calculations.
use nutype::nutype;

#[nutype(
    validate(finite, greater = 0.0),
    derive(Debug, Clone, Copy, PartialEq, PartialOrd, TryFrom, Into)
)]
pub struct PositiveFiniteF64(f64);

#[nutype(
    validate(finite, greater_or_equal = 0.0),
    derive(Debug, Clone, Copy, PartialEq, PartialOrd, TryFrom, Into)
)]
pub struct NonNegativeFiniteF64(f64);

#[nutype(
    validate(greater = 1),
    derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, TryFrom, Into)
)]
pub struct DiisSize(usize);

/// An integer percentage of currently available memory, from 1 through 100.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryPercentage(u8);

impl MemoryPercentage {
    /// Constructs a percentage if it is in the supported range.
    #[must_use]
    pub const fn new(value: u8) -> Option<Self> {
        if value >= 1 && value <= 100 {
            Some(Self(value))
        } else {
            None
        }
    }

    /// Returns the integer percentage.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}
