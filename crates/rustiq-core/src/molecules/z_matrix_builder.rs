use std::marker::PhantomData;

use super::{GeometryError, ZMatrix, ZMatrixAtom};
use crate::Element;

/// The builder has an origin atom and can accept a second atom.
#[derive(Debug, Clone, Copy)]
pub struct OriginPlaced;
/// The builder has two atoms and can accept a third atom.
#[derive(Debug, Clone, Copy)]
pub struct BondPlaced;
/// The builder has at least three atoms and can accept general entries.
#[derive(Debug, Clone, Copy)]
pub struct AnglePlaced;

/// A general atom defined by three earlier references and internal coordinates.
/// References are in bond, angle, dihedral order; angles are in radians.
#[derive(Debug, Clone, Copy)]
pub struct ZMatrixEntry {
    element: Element,
    references: [usize; 3],
    length: f64,
    angle: f64,
    dihedral: f64,
}

impl ZMatrixEntry {
    #[must_use]
    pub fn new(
        element: Element,
        references: [usize; 3],
        length: f64,
        angle: f64,
        dihedral: f64,
    ) -> Self {
        Self {
            element,
            references,
            length,
            angle,
            dihedral,
        }
    }
}

impl From<ZMatrixEntry> for ZMatrixAtom {
    fn from(entry: ZMatrixEntry) -> Self {
        let [bond, angle_ref, dihedral_ref] = entry.references;
        Self::General {
            element: entry.element,
            bond,
            length: entry.length,
            angle_ref,
            angle: entry.angle,
            dihedral_ref,
            dihedral: entry.dihedral,
        }
    }
}

/// Fluent, ordered construction of a Z-matrix.
///
/// References are zero-based, lengths use the caller's coordinate unit, and
/// angles are in radians. A one- or two-atom matrix can also be built without
/// inventing extra atoms. Reference validation occurs in [`Self::build`];
/// numerical and geometric degeneracy is checked when resolving Cartesian
/// coordinates.
///
/// ```
/// use rustiq_core::{Element, molecules::ZMatrixBuilder};
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let matrix = ZMatrixBuilder::new(Element::O)
///     .second(Element::H, 1.8)
///     .third(Element::H, 0, 1.8, 1, 104.5_f64.to_radians())
///     .build()?;
/// assert_eq!(matrix.iter().count(), 3);
/// # Ok(())
/// # }
/// ```
///
/// ```compile_fail
/// use rustiq_core::{Element, molecules::{ZMatrixBuilder, ZMatrixEntry}};
/// // A dihedral entry cannot be added before the second and third atoms.
/// let _ = ZMatrixBuilder::new(Element::O).other(ZMatrixEntry::new(Element::H, [0, 1, 2], 1.0, 1.0, 0.0));
/// ```
#[derive(Debug, Clone)]
pub struct ZMatrixBuilder<State = OriginPlaced> {
    comment: String,
    atoms: Vec<ZMatrixAtom>,
    state: PhantomData<State>,
}

impl ZMatrixBuilder<OriginPlaced> {
    /// Starts with the atom at the canonical origin.
    #[must_use]
    pub fn new(element: Element) -> Self {
        Self {
            comment: String::new(),
            atoms: vec![ZMatrixAtom::First { element }],
            state: PhantomData,
        }
    }

    /// Adds the second atom at the given distance from the origin atom.
    #[must_use]
    pub fn second(mut self, element: Element, length: f64) -> ZMatrixBuilder<BondPlaced> {
        self.atoms.push(ZMatrixAtom::Second {
            element,
            bond: 0,
            length,
        });
        self.transition()
    }
}

impl ZMatrixBuilder<BondPlaced> {
    /// Adds the third atom using earlier bond and angle references.
    #[must_use]
    pub fn third(
        mut self,
        element: Element,
        bond: usize,
        length: f64,
        angle_ref: usize,
        angle: f64,
    ) -> ZMatrixBuilder<AnglePlaced> {
        self.atoms.push(ZMatrixAtom::Third {
            element,
            bond,
            length,
            angle_ref,
            angle,
        });
        self.transition()
    }
}

impl ZMatrixBuilder<AnglePlaced> {
    /// Adds one general atom with bond, angle, and dihedral references.
    #[must_use]
    pub fn other(mut self, entry: ZMatrixEntry) -> Self {
        self.atoms.push(entry.into());
        self
    }

    /// Adds general atoms in iterator order. References are validated at build.
    #[must_use]
    pub fn others(mut self, entries: impl IntoIterator<Item = ZMatrixEntry>) -> Self {
        self.atoms
            .extend(entries.into_iter().map(ZMatrixAtom::from));
        self
    }
}

impl<State> ZMatrixBuilder<State> {
    /// Sets the geometry comment without modifying its atoms.
    #[must_use]
    pub fn with_comment(mut self, comment: impl Into<String>) -> Self {
        self.comment = comment.into();
        self
    }

    /// Finishes and validates the ordered atom references.
    ///
    /// # Errors
    /// Returns an error for repeated, out-of-range, or forward references.
    pub fn build(self) -> Result<ZMatrix, GeometryError> {
        ZMatrix::new(self.comment, self.atoms)
    }

    fn transition<Next>(self) -> ZMatrixBuilder<Next> {
        ZMatrixBuilder {
            comment: self.comment,
            atoms: self.atoms,
            state: PhantomData,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn builds_at_each_stage_and_navigates_dependencies() {
        let one = ZMatrixBuilder::new(Element::He).build().unwrap();
        assert_eq!(one.iter().count(), 1);
        let two = ZMatrixBuilder::new(Element::H)
            .second(Element::H, 1.4)
            .build()
            .unwrap();
        assert_eq!(two.iter().count(), 2);
        let matrix = ZMatrixBuilder::new(Element::O)
            .with_comment("example")
            .second(Element::H, 2.0)
            .third(Element::H, 1, 1.0, 0, std::f64::consts::FRAC_PI_2)
            .other(ZMatrixEntry::new(
                Element::C,
                [1, 0, 2],
                1.0,
                std::f64::consts::FRAC_PI_2,
                std::f64::consts::FRAC_PI_2,
            ))
            .others([
                ZMatrixEntry::new(Element::H, [3, 1, 2], 1.0, 1.0, 0.3),
                ZMatrixEntry::new(Element::He, [4, 3, 2], 1.0, 1.0, 0.4),
            ])
            .build()
            .unwrap();
        assert_eq!(matrix.iter().count(), 6);
        assert_eq!(
            matrix
                .get(3)
                .unwrap()
                .references()
                .map(|a| a.index())
                .collect::<Vec<_>>(),
            vec![1, 0, 2]
        );
        assert_eq!(
            matrix
                .get(5)
                .unwrap()
                .references()
                .map(|a| a.index())
                .collect::<Vec<_>>(),
            vec![4, 3, 2]
        );
        assert_eq!(matrix.to_cartesian().unwrap().comment, "example");
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn errors_are_preserved() {
        let result = ZMatrixBuilder::new(Element::O)
            .second(Element::H, 1.0)
            .third(Element::H, 1, 1.0, 1, 1.0)
            .build();
        assert!(matches!(result, Err(GeometryError::InvalidEntry(2))));
        let result = ZMatrixBuilder::new(Element::H)
            .second(Element::H, f64::NAN)
            .build()
            .unwrap();
        assert!(matches!(
            result.to_cartesian(),
            Err(GeometryError::InvalidCoordinate(1))
        ));
    }
}
