use std::borrow::Cow;

use nalgebra::{Isometry3, Rotation3, Translation3};

use super::{Geometry, GeometryError, MolecularGeometry, ZMatrix};

/// A borrowed Z-matrix with a separate rigid frame.
///
/// Transformations compose in world coordinates and do not alter internal
/// coordinates. Resolving a geometry is explicit and is not cached.
#[derive(Debug, Clone)]
pub struct PositionedZMatrix<'a> {
    matrix: &'a ZMatrix,
    frame: Isometry3<f64>,
}

impl<'a> PositionedZMatrix<'a> {
    /// Positions the matrix in its canonical frame.
    #[must_use]
    pub fn new(matrix: &'a ZMatrix) -> Self {
        Self {
            matrix,
            frame: Isometry3::identity(),
        }
    }

    /// Positions the matrix with the supplied frame.
    #[must_use]
    pub fn with_frame(matrix: &'a ZMatrix, frame: Isometry3<f64>) -> Self {
        Self { matrix, frame }
    }

    #[must_use]
    pub fn matrix(&self) -> &'a ZMatrix {
        self.matrix
    }

    #[must_use]
    pub fn frame(&self) -> &Isometry3<f64> {
        &self.frame
    }

    /// Resolves the intrinsic coordinates in the current frame.
    ///
    /// # Errors
    /// Returns an error if reconstruction or the frame is invalid.
    pub fn to_cartesian(&self) -> Result<Geometry, GeometryError> {
        self.matrix.to_cartesian_with_frame(&self.frame)
    }

    /// Applies a world-space rigid transformation after the existing frame.
    pub fn transform(&mut self, transformation: &Isometry3<f64>) {
        self.frame = transformation * self.frame;
    }

    pub fn translate(&mut self, translation: Translation3<f64>) {
        self.transform(&Isometry3::from_parts(
            translation,
            nalgebra::UnitQuaternion::identity(),
        ));
    }

    pub fn rotate(&mut self, rotation: Rotation3<f64>) {
        self.transform(&Isometry3::from_parts(
            Translation3::identity(),
            rotation.into(),
        ));
    }

    /// Translates the geometric center to the origin.
    ///
    /// # Errors
    /// Returns an error if reconstruction fails.
    pub fn centering(&mut self) -> Result<(), GeometryError> {
        let center = self.to_cartesian()?.center();
        self.translate(Translation3::from(-center.coords));
        Ok(())
    }

    /// Translates the mass center to the origin.
    ///
    /// # Errors
    /// Returns an error if reconstruction fails.
    pub fn mass_centering(&mut self) -> Result<(), GeometryError> {
        let center = self.to_cartesian()?.mass_center();
        self.translate(Translation3::from(-center.coords));
        Ok(())
    }

    /// Translates the nuclear charge center to the origin.
    ///
    /// # Errors
    /// Returns an error if reconstruction fails.
    pub fn charge_centering(&mut self) -> Result<(), GeometryError> {
        let center = self.to_cartesian()?.charge_center();
        self.translate(Translation3::from(-center.coords));
        Ok(())
    }

    /// Centers by mass and aligns with the principal inertia axes.
    ///
    /// # Errors
    /// Returns an error if reconstruction fails; the frame is unchanged.
    pub fn orient_along_principal_axes(&mut self) -> Result<(), GeometryError> {
        let mut geometry = self.to_cartesian()?;
        let center = geometry.mass_center();
        geometry.mass_centering();
        let rotation = Rotation3::from_matrix_unchecked(geometry.principal_axes().transpose());
        let transformation = Isometry3::from_parts(Translation3::identity(), rotation.into())
            * Isometry3::translation(-center.x, -center.y, -center.z);
        self.transform(&transformation);
        Ok(())
    }
}

impl MolecularGeometry for PositionedZMatrix<'_> {
    type Elements<'a>
        = <ZMatrix as MolecularGeometry>::Elements<'a>
    where
        Self: 'a;
    fn elements(&self) -> Self::Elements<'_> {
        self.matrix.elements()
    }
    fn atom_count(&self) -> usize {
        self.matrix.atom_count()
    }
    fn cartesian(&self) -> Result<Cow<'_, Geometry>, GeometryError> {
        self.to_cartesian().map(Cow::Owned)
    }
}

#[cfg(test)]
mod tests {
    use nalgebra::Point3;

    use super::*;
    use crate::molecules::{Atom, CartesianToZMatrixError};
    use crate::Element;

    fn geometry() -> Geometry {
        Geometry::new(
            "example".into(),
            vec![
                Atom::new(Element::O, Point3::new(1.0, 2.0, 3.0)),
                Atom::new(Element::H, Point3::new(1.0, 2.0, 5.0)),
                Atom::new(Element::H, Point3::new(2.0, 2.0, 5.0)),
                Atom::new(Element::C, Point3::new(1.0, 1.0, 5.0)),
            ],
        )
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn conversion_and_positioned_operations_preserve_geometry() {
        let source = geometry();
        let matrix = ZMatrix::try_from(&source).unwrap();
        assert_eq!(matrix.iter().count(), source.atoms.len());
        assert_eq!((&matrix).into_iter().count(), source.atoms.len());
        assert_eq!(matrix[0].element(), Element::O);
        let canonical = matrix.to_cartesian().unwrap();
        for i in 0..4 {
            for j in 0..i {
                assert!(
                    ((source[i].position - source[j].position).norm()
                        - (canonical[i].position - canonical[j].position).norm())
                    .abs()
                        < 1e-10
                );
            }
        }
        let sign = |g: &Geometry| {
            (g[1].position - g[0].position)
                .cross(&(g[2].position - g[0].position))
                .dot(&(g[3].position - g[0].position))
        };
        assert!((sign(&source) - sign(&canonical)).abs() < 1e-10);
        let mut positioned = PositionedZMatrix::new(&matrix);
        let rotation = Rotation3::from_euler_angles(0.2, 0.4, -0.5);
        let translation = Translation3::new(2.0, -3.0, 4.0);
        positioned.rotate(rotation);
        positioned.translate(translation);
        let mut expected = canonical.clone();
        expected.rotate(rotation);
        expected.translate(translation);
        let actual = positioned.to_cartesian().unwrap();
        for i in 0..4 {
            assert!((expected[i].position - actual[i].position).norm() < 1e-10);
        }
        assert!((positioned.mass_center().unwrap() - expected.mass_center()).norm() < 1e-10);
        positioned.orient_along_principal_axes().unwrap();
        let oriented = positioned.to_cartesian().unwrap();
        assert!(oriented.mass_center().coords.norm() < 1e-10);
        let tensor = oriented.inertia_tensor();
        assert!(
            tensor[(0, 1)].abs() < 1e-10
                && tensor[(0, 2)].abs() < 1e-10
                && tensor[(1, 2)].abs() < 1e-10
        );
        for i in 0..4 {
            for j in 0..i {
                assert!(
                    ((canonical[i].position - canonical[j].position).norm()
                        - (oriented[i].position - oriented[j].position).norm())
                    .abs()
                        < 1e-10
                );
            }
        }
        assert_eq!(matrix[0].element(), Element::O);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn failed_centering_does_not_change_frame() {
        let matrix = ZMatrix::new(
            String::new(),
            vec![crate::molecules::ZMatrixAtom::Second {
                element: Element::H,
                bond: 0,
                length: 1.0,
            }],
        );
        let mut positioned = PositionedZMatrix::new(&matrix);
        let before = *positioned.frame();
        assert!(positioned.orient_along_principal_axes().is_err());
        assert_eq!(*positioned.frame(), before);
        assert!(positioned.centering().is_err());
        assert_eq!(*positioned.frame(), before);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn conversion_reports_degenerate_references() {
        let mut source = geometry();
        source.atoms[2].position = Point3::new(1.0, 2.0, 6.0);
        assert!(matches!(
            ZMatrix::try_from(&source),
            Err(CartesianToZMatrixError::CollinearReference(4))
        ));
    }
}
