use super::{Atom, GeometryError, ZMatrix, ZMatrixAtom};
use super::{BondAngle, BondLength, DihedralAngle};
use crate::Element;

/// A lightweight atom view borrowing its owning Z-matrix.
///
/// ```compile_fail
/// use rustiq_core::molecules::ZMatrix;
/// let atom = {
///     let matrix: ZMatrix = "H".parse().unwrap();
///     matrix.get(0).unwrap()
/// };
/// let _ = atom.element();
/// ```
///
/// ```compile_fail
/// use rustiq_core::molecules::ZMatrix;
/// let mut matrix: ZMatrix = "H".parse().unwrap();
/// let atom = matrix.get(0).unwrap();
/// matrix = "He".parse().unwrap();
/// let _ = atom.element();
/// ```
#[derive(Debug, Clone, Copy)]
pub struct InternalAtomRef<'a> {
    geometry: &'a ZMatrix,
    index: usize,
}

impl<'a> InternalAtomRef<'a> {
    pub(crate) fn new(geometry: &'a ZMatrix, index: usize) -> Self {
        Self { geometry, index }
    }
    #[must_use]
    pub fn index(&self) -> usize {
        self.index
    }
    #[must_use]
    pub fn element(&self) -> Element {
        self.geometry.atoms()[self.index].element()
    }

    #[must_use]
    pub fn position(&self) -> InternalPositionRef<'a> {
        match self.geometry.atoms()[self.index] {
            ZMatrixAtom::First { .. } => InternalPositionRef::Origin,
            ZMatrixAtom::Second { bond, length, .. } => {
                InternalPositionRef::Bond(BondPositionRef {
                    geometry: self.geometry,
                    bond,
                    length,
                })
            }
            ZMatrixAtom::Third {
                bond,
                length,
                angle_ref,
                angle,
                ..
            } => InternalPositionRef::Angle(AnglePositionRef {
                geometry: self.geometry,
                bond,
                length,
                angle_ref,
                angle,
            }),
            ZMatrixAtom::General {
                bond,
                length,
                angle_ref,
                angle,
                dihedral_ref,
                dihedral,
                ..
            } => InternalPositionRef::Dihedral(DihedralPositionRef {
                geometry: self.geometry,
                bond,
                length,
                angle_ref,
                angle,
                dihedral_ref,
                dihedral,
            }),
        }
    }

    /// Returns the bond, angle, and dihedral references in that order.
    #[must_use]
    pub fn references(&self) -> InternalReferences<'a> {
        let (indices, len) = match self.geometry.atoms()[self.index] {
            ZMatrixAtom::First { .. } => ([0, 0, 0], 0),
            ZMatrixAtom::Second { bond, .. } => ([bond, 0, 0], 1),
            ZMatrixAtom::Third {
                bond, angle_ref, ..
            } => ([bond, angle_ref, 0], 2),
            ZMatrixAtom::General {
                bond,
                angle_ref,
                dihedral_ref,
                ..
            } => ([bond, angle_ref, dihedral_ref], 3),
        };
        InternalReferences {
            geometry: self.geometry,
            indices,
            next: 0,
            len,
        }
    }

    /// Resolves the canonical Cartesian atom by reconstructing the whole matrix.
    ///
    /// For repeated queries, resolve the matrix once. The result retains atom
    /// order, so a handle from that matrix can index the resolved geometry.
    ///
    /// ```
    /// use rustiq_core::molecules::{Geometry, ZMatrix};
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let matrix: ZMatrix = "O\nH 1 1.8\nH 1 1.8 2 104.5".parse()?;
    /// let resolved = Geometry::try_from(&matrix)?;
    /// for atom in &matrix {
    ///     let position = resolved[atom.index()].position;
    ///     assert!(position.coords.iter().all(|coordinate| coordinate.is_finite()));
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    /// Returns an error if reconstruction fails.
    pub fn to_cartesian(&self) -> Result<Atom, GeometryError> {
        self.to_cartesian_with_frame(&nalgebra::Isometry3::identity())
    }

    /// Resolves the atom in an explicitly supplied rigid frame.
    /// Resolve the entire matrix once for repeated position queries.
    ///
    /// # Errors
    /// Returns an error if reconstruction or the frame is invalid.
    pub fn to_cartesian_with_frame(
        &self,
        frame: &nalgebra::Isometry3<f64>,
    ) -> Result<Atom, GeometryError> {
        let geometry = self.geometry.to_cartesian_with_frame(frame)?;
        Ok(geometry.atoms[self.index].clone())
    }
}

/// The internal coordinates of an atom and their borrowed dependencies.
#[derive(Debug, Clone, Copy)]
pub enum InternalPositionRef<'a> {
    Origin,
    Bond(BondPositionRef<'a>),
    Angle(AnglePositionRef<'a>),
    Dihedral(DihedralPositionRef<'a>),
}

/// A bond distance and its reference atom.
#[derive(Debug, Clone, Copy)]
pub struct BondPositionRef<'a> {
    geometry: &'a ZMatrix,
    bond: usize,
    length: BondLength,
}
/// A bond distance, angle, and their reference atoms.
#[derive(Debug, Clone, Copy)]
pub struct AnglePositionRef<'a> {
    geometry: &'a ZMatrix,
    bond: usize,
    length: BondLength,
    angle_ref: usize,
    angle: BondAngle,
}
/// A bond distance, angle, dihedral, and their reference atoms.
#[derive(Debug, Clone, Copy)]
pub struct DihedralPositionRef<'a> {
    geometry: &'a ZMatrix,
    bond: usize,
    length: BondLength,
    angle_ref: usize,
    angle: BondAngle,
    dihedral_ref: usize,
    dihedral: DihedralAngle,
}

macro_rules! bond_accessors {
    ($type:ident) => {
        impl<'a> $type<'a> {
            #[must_use]
            pub fn bond_reference(&self) -> InternalAtomRef<'a> {
                InternalAtomRef::new(self.geometry, self.bond)
            }
            /// Bond distance in the matrix's coordinate units.
            #[must_use]
            pub fn distance(&self) -> BondLength {
                self.length
            }
        }
    };
}
macro_rules! angle_accessors {
    ($type:ident) => {
        impl<'a> $type<'a> {
            #[must_use]
            pub fn angle_reference(&self) -> InternalAtomRef<'a> {
                InternalAtomRef::new(self.geometry, self.angle_ref)
            }
            /// Bond angle in radians.
            #[must_use]
            pub fn angle(&self) -> BondAngle {
                self.angle
            }
        }
    };
}
bond_accessors!(BondPositionRef);
bond_accessors!(AnglePositionRef);
bond_accessors!(DihedralPositionRef);
angle_accessors!(AnglePositionRef);
angle_accessors!(DihedralPositionRef);
impl<'a> DihedralPositionRef<'a> {
    #[must_use]
    pub fn dihedral_reference(&self) -> InternalAtomRef<'a> {
        InternalAtomRef::new(self.geometry, self.dihedral_ref)
    }
    /// Dihedral angle in radians.
    #[must_use]
    pub fn dihedral(&self) -> DihedralAngle {
        self.dihedral
    }
}

/// Allocation-free iterator over the reference atoms of one internal atom.
#[derive(Debug, Clone)]
pub struct InternalReferences<'a> {
    geometry: &'a ZMatrix,
    indices: [usize; 3],
    next: usize,
    len: usize,
}
impl<'a> Iterator for InternalReferences<'a> {
    type Item = InternalAtomRef<'a>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.next == self.len {
            return None;
        }
        let index = self.indices[self.next];
        self.next += 1;
        Some(InternalAtomRef::new(self.geometry, index))
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        let n = self.len - self.next;
        (n, Some(n))
    }
}
impl ExactSizeIterator for InternalReferences<'_> {}
impl std::iter::FusedIterator for InternalReferences<'_> {}

/// Allocation-free borrowed iterator over Z-matrix atoms.
#[derive(Debug, Clone)]
pub struct InternalAtoms<'a> {
    geometry: &'a ZMatrix,
    indices: std::ops::Range<usize>,
}
impl<'a> InternalAtoms<'a> {
    pub(crate) fn new(geometry: &'a ZMatrix) -> Self {
        Self {
            geometry,
            indices: 0..geometry.atoms().len(),
        }
    }
}
impl<'a> Iterator for InternalAtoms<'a> {
    type Item = InternalAtomRef<'a>;
    fn next(&mut self) -> Option<Self::Item> {
        self.indices
            .next()
            .map(|index| InternalAtomRef::new(self.geometry, index))
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.indices.size_hint()
    }
}
impl ExactSizeIterator for InternalAtoms<'_> {}
impl std::iter::FusedIterator for InternalAtoms<'_> {}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send_sync<T: Send + Sync>() {}

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn borrowed_navigation_and_positions() {
        let z: ZMatrix = "O\nH 1 2\nH 2 1 1 90\nC 2 1 1 90 3 90\n".parse().unwrap();
        let resolved = z.to_cartesian().unwrap();
        assert!(z.get(4).is_none());
        let all: Vec<_> = z.iter().collect();
        assert_eq!(
            all.iter().map(InternalAtomRef::index).collect::<Vec<_>>(),
            vec![0, 1, 2, 3]
        );
        assert_eq!((&z).into_iter().len(), 4);
        for (i, atom) in z.iter().enumerate() {
            assert_eq!(atom.index(), i);
            assert_eq!(atom.references().len(), i.min(3));
            assert!((atom.to_cartesian().unwrap().position - resolved[i].position).norm() < 1e-12);
        }
        let frame = nalgebra::Isometry3::new(
            nalgebra::Vector3::new(1.0, -2.0, 3.0),
            nalgebra::Vector3::new(0.1, 0.2, 0.3),
        );
        let framed = z.to_cartesian_with_frame(&frame).unwrap();
        assert!(
            (all[3].to_cartesian_with_frame(&frame).unwrap().position - framed[3].position).norm()
                < 1e-12
        );
        assert!(matches!(all[0].position(), InternalPositionRef::Origin));
        let InternalPositionRef::Bond(bond) = all[1].position() else {
            panic!("expected bond")
        };
        assert_eq!(bond.bond_reference().index(), 0);
        assert!((bond.distance().value() - 2.0).abs() < 1e-12);
        let InternalPositionRef::Angle(angle) = all[2].position() else {
            panic!("expected angle")
        };
        assert_eq!(
            (
                angle.bond_reference().index(),
                angle.angle_reference().index()
            ),
            (1, 0)
        );
        assert!((angle.angle().radians() - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        let InternalPositionRef::Dihedral(dihedral) = all[3].position() else {
            panic!("expected dihedral")
        };
        assert_eq!(dihedral.bond_reference().index(), 1);
        assert_eq!(dihedral.angle_reference().index(), 0);
        assert_eq!(dihedral.dihedral_reference().index(), 2);
        assert!((dihedral.dihedral().radians() - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        let referenced = z.get(3).unwrap().references().nth(2).unwrap();
        assert_eq!(
            referenced
                .references()
                .map(|a| a.index())
                .collect::<Vec<_>>(),
            vec![1, 0]
        );
        assert_send_sync::<InternalAtomRef<'_>>();
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn invalid_dependency_indices_are_rejected() {
        let bad = vec![
            ZMatrixAtom::First {
                element: Element::H,
            },
            ZMatrixAtom::Second {
                element: Element::H,
                bond: 1,
                length: BondLength::new(1.0).unwrap(),
            },
        ];
        assert!(matches!(
            ZMatrix::new(String::new(), bad),
            Err(GeometryError::InvalidEntry(1))
        ));
    }
}
