use std::f64::consts::PI;

/// A finite, strictly positive distance in the caller's coordinate unit.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct BondLength(f64);

/// A finite bond angle in the closed interval from zero to pi radians.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct BondAngle(f64);

/// A finite signed dihedral angle. Its value is kept without wrapping.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct DihedralAngle(f64);

/// An invalid scalar internal coordinate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum InternalCoordinateError {
    #[error("bond length must be finite and positive")]
    BondLength,
    #[error("bond angle must be finite and between 0 and pi radians")]
    BondAngle,
    #[error("dihedral angle must be finite")]
    DihedralAngle,
}

impl BondLength {
    /// Creates a distance in the caller's coordinate unit.
    ///
    /// # Errors
    /// Returns an error for zero, negative, or non-finite distances.
    pub fn new(value: f64) -> Result<Self, InternalCoordinateError> {
        (value.is_finite() && value > 0.0)
            .then_some(Self(value))
            .ok_or(InternalCoordinateError::BondLength)
    }

    #[must_use]
    pub fn value(self) -> f64 {
        self.0
    }
}

impl BondAngle {
    /// # Errors
    /// Returns an error if the angle is outside the interval from 0 to pi.
    pub fn from_radians(value: f64) -> Result<Self, InternalCoordinateError> {
        (0.0..=PI)
            .contains(&value)
            .then_some(Self(value))
            .ok_or(InternalCoordinateError::BondAngle)
    }

    /// # Errors
    /// Returns an error if the angle is outside the interval from 0 to 180.
    pub fn from_degrees(value: f64) -> Result<Self, InternalCoordinateError> {
        if !(0.0..=180.0).contains(&value) {
            return Err(InternalCoordinateError::BondAngle);
        }
        Self::from_radians(value.to_radians())
    }

    #[must_use]
    pub fn radians(self) -> f64 {
        self.0
    }

    #[must_use]
    pub fn degrees(self) -> f64 {
        self.0.to_degrees()
    }
}

impl DihedralAngle {
    /// # Errors
    /// Returns an error if the angle is non-finite.
    pub fn from_radians(value: f64) -> Result<Self, InternalCoordinateError> {
        value
            .is_finite()
            .then_some(Self(value))
            .ok_or(InternalCoordinateError::DihedralAngle)
    }

    /// # Errors
    /// Returns an error if the angle is non-finite.
    pub fn from_degrees(value: f64) -> Result<Self, InternalCoordinateError> {
        Self::from_radians(value.to_radians())
    }

    #[must_use]
    pub fn radians(self) -> f64 {
        self.0
    }

    /// Converts to degrees, wrapping by a full turn if the unwrapped value
    /// would overflow.
    #[must_use]
    pub fn degrees(self) -> f64 {
        let degrees = self.0.to_degrees();
        if degrees.is_finite() {
            degrees
        } else {
            // Recover the equivalent phase using the same argument reduction
            // as Cartesian reconstruction.
            self.0.sin().atan2(self.0.cos()).to_degrees()
        }
    }
}
