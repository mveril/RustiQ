use super::{BondAngle, BondLength, DihedralAngle};
use nalgebra::{Isometry3, Matrix3, Point3, Rotation3, Translation3, UnitQuaternion, Vector3};

use super::{Atom, Geometry, NuclearRepulsionError};
use crate::Element;

/// One Z-matrix entry. References are zero-based indices of earlier atoms.
/// Lengths use the caller's coordinate unit and angles are in radians.
#[derive(Debug, Clone)]
pub enum ZMatrixAtom {
    First {
        element: Element,
    },
    Second {
        element: Element,
        bond: usize,
        length: BondLength,
    },
    Third {
        element: Element,
        bond: usize,
        length: BondLength,
        angle_ref: usize,
        angle: BondAngle,
    },
    General {
        element: Element,
        bond: usize,
        length: BondLength,
        angle_ref: usize,
        angle: BondAngle,
        dihedral_ref: usize,
        dihedral: DihedralAngle,
    },
}

impl ZMatrixAtom {
    #[must_use]
    pub fn element(&self) -> Element {
        match *self {
            Self::First { element }
            | Self::Second { element, .. }
            | Self::Third { element, .. }
            | Self::General { element, .. } => element,
        }
    }
}

/// Errors in internal coordinates, reconstruction, or a reference frame.
#[derive(Debug, thiserror::Error)]
pub enum GeometryError {
    #[error("Z-matrix must contain at least one atom")]
    Empty,
    #[error("invalid Z-matrix entry or reference at atom {0}")]
    InvalidEntry(usize),
    #[error("non-finite reconstructed coordinates at atom {0} (zero-based)")]
    InvalidCoordinate(usize),
    #[error("rigid frame produced non-finite coordinates at atom {0} (zero-based)")]
    FrameOverflow(usize),
    #[error("degenerate reference configuration at atom {0}")]
    DegenerateReference(usize),
    #[error("frame directions must be finite, nonzero and non-collinear")]
    InvalidFrame,
    #[error(transparent)]
    NuclearRepulsion(NuclearRepulsionError),
}

/// Nonempty intrinsic internal coordinates, without a persistent Cartesian frame.
#[derive(Debug, Clone)]
pub struct ZMatrix {
    comment: String,
    atoms: Vec<ZMatrixAtom>,
}

impl ZMatrix {
    /// Creates a nonempty matrix after validating entry order and dependency indices.
    ///
    /// # Errors
    /// Returns an error for an empty matrix or an entry with invalid, repeated,
    /// or forward references.
    pub fn new(comment: String, atoms: Vec<ZMatrixAtom>) -> Result<Self, GeometryError> {
        if atoms.is_empty() {
            return Err(GeometryError::Empty);
        }
        for (i, atom) in atoms.iter().enumerate() {
            let valid = match *atom {
                ZMatrixAtom::First { .. } => i == 0,
                ZMatrixAtom::Second { bond, .. } => i == 1 && bond == 0,
                ZMatrixAtom::Third {
                    bond, angle_ref, ..
                } => i == 2 && bond < i && angle_ref < i && bond != angle_ref,
                ZMatrixAtom::General {
                    bond,
                    angle_ref,
                    dihedral_ref,
                    ..
                } => {
                    i >= 3
                        && bond < i
                        && angle_ref < i
                        && dihedral_ref < i
                        && bond != angle_ref
                        && bond != dihedral_ref
                        && angle_ref != dihedral_ref
                }
            };
            if !valid {
                return Err(GeometryError::InvalidEntry(i));
            }
        }
        Ok(Self { comment, atoms })
    }
    /// Returns a borrowed atom if the index exists.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<super::InternalAtomRef<'_>> {
        (index < self.atoms.len()).then(|| super::InternalAtomRef::new(self, index))
    }
    /// Iterates over borrowed atoms in molecular order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = super::InternalAtomRef<'_>> + '_ {
        (0..self.atoms.len()).map(|index| super::InternalAtomRef::new(self, index))
    }

    #[must_use]
    pub fn atoms(&self) -> &[ZMatrixAtom] {
        &self.atoms
    }

    /// Resolves in a right-handed canonical frame. The first atom is at the
    /// origin, the second on +Z, and the third in the XZ plane with X >= 0.
    /// For subsequent atoms, let e point from bond reference to angle reference,
    /// n = normalize(e × (dihedral reference - angle reference)), and
    /// m = n × e. The displacement is r(cos(angle)e + sin(angle)
    /// (cos(dihedral)m + sin(dihedral)n)). Thus positive dihedrals rotate
    /// from m toward n around e by the right-hand rule.
    ///
    /// # Errors
    /// Returns an error for invalid entries or degenerate references.
    pub fn to_cartesian(&self) -> Result<Geometry, GeometryError> {
        self.to_cartesian_with_frame(&Isometry3::identity())
    }

    /// # Errors
    /// Returns an error for invalid coordinates, references, or frame values.
    pub fn to_cartesian_with_frame(
        &self,
        frame: &Isometry3<f64>,
    ) -> Result<Geometry, GeometryError> {
        self.resolve(frame, self.comment.clone())
    }

    /// # Errors
    /// Returns an error for invalid coordinates, references, or frame values.
    pub fn into_cartesian_with_frame(
        self,
        frame: &Isometry3<f64>,
    ) -> Result<Geometry, GeometryError> {
        let Self { comment, atoms } = self;
        Self::resolve_atoms(&atoms, frame, comment)
    }

    fn resolve(&self, frame: &Isometry3<f64>, comment: String) -> Result<Geometry, GeometryError> {
        Self::resolve_atoms(&self.atoms, frame, comment)
    }

    fn resolve_atoms(
        entries: &[ZMatrixAtom],
        frame: &Isometry3<f64>,
        comment: String,
    ) -> Result<Geometry, GeometryError> {
        if !frame.to_homogeneous().iter().all(|v| v.is_finite()) {
            return Err(GeometryError::InvalidFrame);
        }
        let mut atoms: Vec<Atom> = Vec::with_capacity(entries.len());
        for (i, entry) in entries.iter().enumerate() {
            let position = match *entry {
                ZMatrixAtom::First { .. } => Point3::origin(),
                ZMatrixAtom::Second { length, .. } => Point3::new(0.0, 0.0, length.value()),
                ZMatrixAtom::Third {
                    bond,
                    length,
                    angle_ref,
                    angle,
                    ..
                } => {
                    let e = unit(atoms[angle_ref].position - atoms[bond].position, i)?;
                    let (sin, cos) = bond_angle_components(angle);
                    atoms[bond].position + length.value() * (cos * e + sin * Vector3::x())
                }
                ZMatrixAtom::General {
                    bond,
                    length,
                    angle_ref,
                    angle,
                    dihedral_ref,
                    dihedral,
                    ..
                } => {
                    let e = unit(atoms[angle_ref].position - atoms[bond].position, i)?;
                    let plane = unit(atoms[dihedral_ref].position - atoms[angle_ref].position, i)?;
                    let n = e
                        .cross(&plane)
                        .try_normalize(1e-12)
                        .ok_or(GeometryError::DegenerateReference(i))?;
                    let m = n.cross(&e);
                    let (sin, cos) = bond_angle_components(angle);
                    let (torsion_sin, torsion_cos) = dihedral.radians().sin_cos();
                    atoms[bond].position
                        + length.value() * (cos * e + sin * (torsion_cos * m + torsion_sin * n))
                }
            };
            if !position.coords.iter().all(|x| x.is_finite()) {
                return Err(GeometryError::InvalidCoordinate(i));
            }
            atoms.push(Atom::new(entry.element(), position));
        }
        let mut geometry = Geometry::new(comment, atoms);
        geometry.transform(frame);
        for (index, atom) in geometry.atoms.iter().enumerate() {
            if !atom.position.coords.iter().all(|value| value.is_finite()) {
                return Err(GeometryError::FrameOverflow(index));
            }
        }
        Ok(geometry)
    }
}

impl<'a> IntoIterator for &'a ZMatrix {
    type Item = super::InternalAtomRef<'a>;
    type IntoIter = super::internal_atom_ref::InternalAtoms<'a>;
    fn into_iter(self) -> Self::IntoIter {
        super::internal_atom_ref::InternalAtoms::new(self)
    }
}

impl std::ops::Index<usize> for ZMatrix {
    type Output = ZMatrixAtom;
    fn index(&self, index: usize) -> &Self::Output {
        &self.atoms[index]
    }
}

fn bond_angle_components(angle: BondAngle) -> (f64, f64) {
    let radians = angle.radians();
    if radians.to_bits() == std::f64::consts::PI.to_bits() {
        (0.0, -1.0)
    } else {
        radians.sin_cos()
    }
}

fn unit(v: Vector3<f64>, i: usize) -> Result<Vector3<f64>, GeometryError> {
    normalize_direction(v).ok_or(GeometryError::DegenerateReference(i))
}

// Scale first to avoid overflow or underflow in the norm.
pub(super) fn normalize_direction(v: Vector3<f64>) -> Option<Vector3<f64>> {
    let scale = v.amax();
    if scale == 0.0 || !v.iter().all(|value| value.is_finite()) {
        return None;
    }
    v.map(|value| value / scale).try_normalize(0.0)
}

/// Constructs a right-handed frame from its origin, +Z direction and a
/// secondary direction whose projection defines +X.
///
/// # Errors
/// Returns an error for non-finite, zero, or collinear directions.
pub fn geometry_frame(
    origin: Point3<f64>,
    z_direction: Vector3<f64>,
    secondary: Vector3<f64>,
) -> Result<Isometry3<f64>, GeometryError> {
    if !origin
        .coords
        .iter()
        .chain(z_direction.iter())
        .chain(secondary.iter())
        .all(|v| v.is_finite())
    {
        return Err(GeometryError::InvalidFrame);
    }
    let z = normalize_direction(z_direction).ok_or(GeometryError::InvalidFrame)?;
    let secondary = normalize_direction(secondary).ok_or(GeometryError::InvalidFrame)?;
    let y = z
        .cross(&secondary)
        .try_normalize(1e-12)
        .ok_or(GeometryError::InvalidFrame)?;
    let x = y.cross(&z);
    let rotation = Rotation3::from_matrix_unchecked(Matrix3::from_columns(&[x, y, z]));
    Ok(Isometry3::from_parts(
        Translation3::from(origin.coords),
        UnitQuaternion::from_rotation_matrix(&rotation),
    ))
}

impl TryFrom<&ZMatrix> for Geometry {
    type Error = GeometryError;
    fn try_from(value: &ZMatrix) -> Result<Self, Self::Error> {
        value.to_cartesian()
    }
}
impl TryFrom<ZMatrix> for Geometry {
    type Error = GeometryError;
    fn try_from(value: ZMatrix) -> Result<Self, Self::Error> {
        value.into_cartesian_with_frame(&Isometry3::identity())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::molecules::MolecularGeometry;
    use std::f64::consts::FRAC_PI_2;

    fn example() -> ZMatrix {
        ZMatrix::new(
            "example".into(),
            vec![
                ZMatrixAtom::First {
                    element: Element::O,
                },
                ZMatrixAtom::Second {
                    element: Element::H,
                    bond: 0,
                    length: BondLength::new(2.0).unwrap(),
                },
                ZMatrixAtom::Third {
                    element: Element::H,
                    bond: 1,
                    length: BondLength::new(1.0).unwrap(),
                    angle_ref: 0,
                    angle: BondAngle::from_radians(FRAC_PI_2).unwrap(),
                },
                ZMatrixAtom::General {
                    element: Element::C,
                    bond: 1,
                    length: BondLength::new(1.0).unwrap(),
                    angle_ref: 0,
                    angle: BondAngle::from_radians(FRAC_PI_2).unwrap(),
                    dihedral_ref: 2,
                    dihedral: DihedralAngle::from_radians(FRAC_PI_2).unwrap(),
                },
            ],
        )
        .unwrap()
    }
    fn close(a: Point3<f64>, b: Point3<f64>) {
        assert!((a - b).norm() < 1e-10, "{a:?} != {b:?}");
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn constructor_rejects_empty_matrix_and_accepts_single_atom() {
        assert!(matches!(
            ZMatrix::new(String::new(), Vec::new()),
            Err(GeometryError::Empty)
        ));
        let matrix = ZMatrix::new(
            "single atom".into(),
            vec![ZMatrixAtom::First {
                element: Element::He,
            }],
        )
        .unwrap();
        assert_eq!(matrix.atom_count(), 1);
        let geometry = matrix.to_cartesian().unwrap();
        assert_eq!(geometry.comment, "single atom");
        assert_eq!(geometry[0].element, Element::He);
        close(geometry[0].position, Point3::origin());
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn canonical_and_sign() {
        let g = example().to_cartesian().unwrap();
        close(g[0].position, Point3::origin());
        close(g[1].position, Point3::new(0.0, 0.0, 2.0));
        close(g[2].position, Point3::new(1.0, 0.0, 2.0));
        close(g[3].position, Point3::new(0.0, -1.0, 2.0));
        assert_eq!(example().atom_count(), 4);
        assert_eq!(
            example().elements().collect::<Vec<_>>(),
            vec![Element::O, Element::H, Element::H, Element::C]
        );
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn frames_conversions_and_properties() {
        let z = example();
        let base = z.to_cartesian().unwrap();
        let converted = Geometry::try_from(&z).unwrap();
        let identity = z.to_cartesian_with_frame(&Isometry3::identity()).unwrap();
        let owned = Geometry::try_from(z.clone()).unwrap();
        for i in 0..4 {
            close(base[i].position, converted[i].position);
            close(base[i].position, identity[i].position);
            close(base[i].position, owned[i].position);
        }
        close(MolecularGeometry::center(&z).unwrap(), base.center());
        close(
            MolecularGeometry::mass_center(&z).unwrap(),
            base.mass_center(),
        );
        close(
            MolecularGeometry::charge_center(&z).unwrap(),
            base.charge_center(),
        );
        assert!(
            (MolecularGeometry::inertia_tensor(&z).unwrap() - base.inertia_tensor()).norm() < 1e-10
        );
        assert!(
            (MolecularGeometry::nucl_repulsion(&z).unwrap() - base.nucl_repulsion().unwrap()).abs()
                < 1e-10
        );
        let frame = geometry_frame(Point3::new(1.0, 2.0, 3.0), Vector3::x(), Vector3::y()).unwrap();
        let extra = Isometry3::new(Vector3::new(-1.0, 0.4, 2.0), Vector3::new(0.2, 0.3, 0.4));
        let moved = z.to_cartesian_with_frame(&(extra * frame)).unwrap();
        for i in 0..4 {
            close(moved[i].position, extra * frame * base[i].position);
        }
        for i in 0..4 {
            for j in 0..i {
                assert!(
                    ((moved[i].position - moved[j].position).norm()
                        - (base[i].position - base[j].position).norm())
                    .abs()
                        < 1e-10
                );
            }
        }
        let mut existing = base;
        existing.transform(&(extra * frame));
        for i in 0..4 {
            close(moved[i].position, existing[i].position);
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn invalid_and_degenerate_inputs() {
        assert!(matches!(
            geometry_frame(Point3::origin(), Vector3::z(), Vector3::z()),
            Err(GeometryError::InvalidFrame)
        ));
        assert!(matches!(
            geometry_frame(Point3::origin(), Vector3::zeros(), Vector3::x()),
            Err(GeometryError::InvalidFrame)
        ));
        let mut z = example();
        if let ZMatrixAtom::Third { angle, .. } = &mut z.atoms[2] {
            *angle = BondAngle::from_radians(0.0).unwrap();
        }
        assert!(matches!(
            z.to_cartesian(),
            Err(GeometryError::DegenerateReference(3))
        ));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn framed_reconstruction_rejects_coordinate_overflow() {
        let z: ZMatrix = "H\nH 1 1e308".parse().unwrap();
        let frame = Isometry3::translation(0.0, 0.0, 1e308);
        assert!(matches!(
            z.to_cartesian_with_frame(&frame),
            Err(GeometryError::FrameOverflow(1))
        ));
    }
}
