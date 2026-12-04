pub mod basis;
pub(crate) mod contraction;
pub(crate) mod shell;

// Bounds keep polynomial factorials and integral angular indices representable.
pub(crate) const MAX_SPHERICAL_ANGULAR_MOMENTUM: u8 = 10;
pub(crate) const MAX_CARTESIAN_ANGULAR_MOMENTUM: u8 = 15;
