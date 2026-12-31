use super::{
    z_matrix::normalize_direction, BondAngle, BondLength, DihedralAngle, Geometry, ZMatrix,
    ZMatrixAtom,
};

/// Errors selecting internal coordinate references from Cartesian positions.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CartesianToZMatrixError {
    #[error(transparent)]
    InvalidInternalCoordinates(#[from] super::GeometryError),
    #[error("geometry contains no atoms")]
    Empty,
    #[error("non-finite coordinates at atom {0}")]
    NonFinite(usize),
    #[error("coincident or invalid bond reference at atom {0}")]
    InvalidBond(usize),
    #[error("degenerate angle reference at atom {0}")]
    InvalidAngleReference(usize),
    #[error("collinear reference plane at atom {0}")]
    CollinearReference(usize),
}

impl TryFrom<&Geometry> for ZMatrix {
    type Error = CartesianToZMatrixError;
    fn try_from(value: &Geometry) -> Result<Self, Self::Error> {
        let atoms = internal_entries(value)?;
        Ok(Self::new(value.comment.clone(), atoms)?)
    }
}

impl TryFrom<Geometry> for ZMatrix {
    type Error = CartesianToZMatrixError;

    fn try_from(value: Geometry) -> Result<Self, Self::Error> {
        let atoms = internal_entries(&value)?;
        Ok(Self::new(value.comment, atoms)?)
    }
}

// References are selected deterministically from previous atoms. The core
// reconstruction defines the signed dihedral in the same right-handed basis.
fn internal_entries(geometry: &Geometry) -> Result<Vec<ZMatrixAtom>, CartesianToZMatrixError> {
    if geometry.atoms.is_empty() {
        return Err(CartesianToZMatrixError::Empty);
    }
    let mut atoms = Vec::with_capacity(geometry.atoms.len());
    for (i, atom) in geometry.atoms.iter().enumerate() {
        if !atom.position.coords.iter().all(|v| v.is_finite()) {
            return Err(CartesianToZMatrixError::NonFinite(i + 1));
        }
        if i == 0 {
            atoms.push(ZMatrixAtom::First {
                element: atom.element,
            });
            continue;
        }
        if i > 0 {
            let bond = i - 1;
            let displacement = atom.position - geometry.atoms[bond].position;
            let length =
                BondLength::new(displacement.x.hypot(displacement.y).hypot(displacement.z))
                    .map_err(|_| CartesianToZMatrixError::InvalidBond(i + 1))?;
            if i == 1 {
                atoms.push(ZMatrixAtom::Second {
                    element: atom.element,
                    bond,
                    length,
                });
                continue;
            }
            if i > 1 {
                let (angle_ref, e) = (0..bond)
                    .find_map(|j| {
                        normalize_direction(
                            geometry.atoms[j].position - geometry.atoms[bond].position,
                        )
                        .map(|e| (j, e))
                    })
                    .ok_or(CartesianToZMatrixError::InvalidAngleReference(i + 1))?;
                let d = normalize_direction(displacement)
                    .ok_or(CartesianToZMatrixError::InvalidBond(i + 1))?;
                let angle = BondAngle::from_radians(e.cross(&d).norm().atan2(e.dot(&d)))
                    .map_err(|_| CartesianToZMatrixError::InvalidAngleReference(i + 1))?;
                if i == 2 {
                    atoms.push(ZMatrixAtom::Third {
                        element: atom.element,
                        bond,
                        length,
                        angle_ref,
                        angle,
                    });
                    continue;
                }
                if i > 2 {
                    let (dihedral_ref, n) = (0..i)
                        .filter(|&j| j != bond && j != angle_ref)
                        .find_map(|j| {
                            let v = geometry.atoms[j].position - geometry.atoms[angle_ref].position;
                            e.cross(&normalize_direction(v)?)
                                .try_normalize(1e-12)
                                .map(|n| (j, n))
                        })
                        .ok_or(CartesianToZMatrixError::CollinearReference(i + 1))?;
                    let m = n.cross(&e);
                    let dihedral = DihedralAngle::from_radians(d.dot(&n).atan2(d.dot(&m)))
                        .map_err(|_| CartesianToZMatrixError::CollinearReference(i + 1))?;
                    atoms.push(ZMatrixAtom::General {
                        element: atom.element,
                        bond,
                        length,
                        angle_ref,
                        angle,
                        dihedral_ref,
                        dihedral,
                    });
                }
            }
        }
    }
    Ok(atoms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{molecules::Atom, Element};
    use nalgebra::Point3;

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn empty_cartesian_geometry_keeps_the_conversion_error() {
        let geometry = Geometry::new(String::new(), Vec::new());
        assert!(matches!(
            ZMatrix::try_from(&geometry),
            Err(CartesianToZMatrixError::Empty)
        ));
        assert!(matches!(
            ZMatrix::try_from(geometry),
            Err(CartesianToZMatrixError::Empty)
        ));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn owned_and_borrowed_conversions_preserve_small_geometries() {
        let geometry = Geometry::new(
            "small scale".into(),
            vec![
                Atom::new(Element::O, Point3::origin()),
                Atom::new(Element::H, Point3::new(0.0, 0.0, 1e-20)),
                Atom::new(Element::H, Point3::new(1e-20, 0.0, 1e-20)),
                Atom::new(Element::H, Point3::new(0.0, -1e-20, 1e-20)),
            ],
        );
        let borrowed = ZMatrix::try_from(&geometry).unwrap();
        let owned = ZMatrix::try_from(geometry).unwrap();
        assert_eq!(borrowed.to_string(), owned.to_string());
        let resolved = Geometry::try_from(owned).unwrap();
        assert_eq!(resolved.comment, "small scale");
        assert!((resolved[3].position - Point3::new(0.0, -1e-20, 1e-20)).norm() < 1e-34);
    }
}
