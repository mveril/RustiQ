use std::borrow::Cow;

use nalgebra::{Matrix3, Point3};

use super::{Geometry, GeometryError, NuclearRepulsionError, ZMatrix};
use crate::Element;

/// Shared access to molecular composition and resolved Cartesian geometry.
///
/// Resolve once with [`Self::cartesian`] when evaluating several properties.
/// Coordinates use the caller's length unit; nuclear repulsion requires Bohr.
pub trait MolecularGeometry {
    /// Iterator over element identifiers, in atom order.
    type Elements<'a>: Iterator<Item = Element> + 'a
    where
        Self: 'a;

    fn elements(&self) -> Self::Elements<'_>;

    fn atom_count(&self) -> usize;

    /// Returns a borrowed Cartesian geometry when possible.
    ///
    /// # Errors
    /// Returns an error when internal coordinates cannot be resolved.
    fn cartesian(&self) -> Result<Cow<'_, Geometry>, GeometryError>;

    fn total_mass(&self) -> f64 {
        self.elements().map(|e| f64::from(e.atomic_weight())).sum()
    }

    /// # Errors
    /// Returns an error if Cartesian reconstruction fails.
    fn center(&self) -> Result<Point3<f64>, GeometryError> {
        Ok(self.cartesian()?.center())
    }

    /// # Errors
    /// Returns an error if Cartesian reconstruction fails.
    fn mass_center(&self) -> Result<Point3<f64>, GeometryError> {
        Ok(self.cartesian()?.mass_center())
    }

    /// # Errors
    /// Returns an error if Cartesian reconstruction fails.
    fn charge_center(&self) -> Result<Point3<f64>, GeometryError> {
        Ok(self.cartesian()?.charge_center())
    }

    /// Inertia tensor about the current coordinate origin.
    ///
    /// # Errors
    /// Returns an error if Cartesian reconstruction fails.
    fn inertia_tensor(&self) -> Result<Matrix3<f64>, GeometryError> {
        Ok(self.cartesian()?.inertia_tensor())
    }

    /// Principal axes of the inertia tensor about the current origin.
    ///
    /// # Errors
    /// Returns an error if Cartesian reconstruction fails.
    fn principal_axes(&self) -> Result<Matrix3<f64>, GeometryError> {
        Ok(self.cartesian()?.principal_axes())
    }

    /// # Errors
    /// Returns an error if reconstruction fails or nuclei coincide.
    fn nucl_repulsion(&self) -> Result<f64, GeometryError> {
        self.cartesian()?
            .nucl_repulsion()
            .map_err(GeometryError::from)
    }
}

impl MolecularGeometry for Geometry {
    type Elements<'a> =
        std::iter::Map<std::slice::Iter<'a, super::Atom>, fn(&super::Atom) -> Element>;

    fn elements(&self) -> Self::Elements<'_> {
        self.atoms.iter().map(|atom| atom.element)
    }

    fn atom_count(&self) -> usize {
        self.atoms.len()
    }

    fn cartesian(&self) -> Result<Cow<'_, Geometry>, GeometryError> {
        Ok(Cow::Borrowed(self))
    }
}

impl MolecularGeometry for ZMatrix {
    type Elements<'a> = std::iter::Map<
        std::slice::Iter<'a, super::ZMatrixAtom>,
        fn(&super::ZMatrixAtom) -> Element,
    >;

    fn elements(&self) -> Self::Elements<'_> {
        self.atoms().iter().map(super::ZMatrixAtom::element)
    }
    fn atom_count(&self) -> usize {
        self.atoms().len()
    }
    fn cartesian(&self) -> Result<Cow<'_, Geometry>, GeometryError> {
        self.to_cartesian().map(Cow::Owned)
    }
}

impl From<NuclearRepulsionError> for GeometryError {
    fn from(value: NuclearRepulsionError) -> Self {
        Self::NuclearRepulsion(value)
    }
}
