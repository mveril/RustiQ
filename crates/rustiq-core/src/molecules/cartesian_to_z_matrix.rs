use super::{Geometry, ZMatrix, ZMatrixAtom};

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
        geometry_to_z_matrix(value)
    }
}

// References are selected deterministically from previous atoms. The core
// reconstruction defines the signed dihedral in the same right-handed basis.
fn geometry_to_z_matrix(geometry: &Geometry) -> Result<ZMatrix, CartesianToZMatrixError> {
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
            let length = displacement.norm();
            if !length.is_finite() || length <= 1e-12 {
                return Err(CartesianToZMatrixError::InvalidBond(i + 1));
            }
            if i == 1 {
                atoms.push(ZMatrixAtom::Second {
                    element: atom.element,
                    bond,
                    length,
                });
                continue;
            }
            if i > 1 {
                let angle_ref = (0..i)
                    .find(|&j| {
                        j != bond
                            && (geometry.atoms[j].position - geometry.atoms[bond].position).norm()
                                > 1e-12
                    })
                    .ok_or(CartesianToZMatrixError::InvalidAngleReference(i + 1))?;
                let e = (geometry.atoms[angle_ref].position - geometry.atoms[bond].position)
                    .normalize();
                let d = displacement / length;
                let angle = e.cross(&d).norm().atan2(e.dot(&d));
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
                            e.cross(&v).try_normalize(1e-12).map(|n| (j, n))
                        })
                        .ok_or(CartesianToZMatrixError::CollinearReference(i + 1))?;
                    let m = n.cross(&e);
                    let dihedral = d.dot(&n).atan2(d.dot(&m));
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
    Ok(ZMatrix::new(geometry.comment.clone(), atoms)?)
}
