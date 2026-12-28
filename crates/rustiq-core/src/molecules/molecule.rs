#[cfg(test)]
use mendeleev::Element;
use std::{num::NonZero, ops::Deref};

use thiserror::Error;

use super::{convert_length::convert_length, geometry::Geometry, units::Units};

pub struct Molecule {
    geometry: Geometry,
    unit: Units,
    charge: i32,
    multiplicity: NonZero<u8>,
}

#[derive(Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum MoleculeError {
    #[error("molecule geometry must contain at least one atom")]
    EmptyGeometry,
    #[error("electron count is outside the supported integer range: nuclear charge = {nuclear_charge}, molecular charge = {charge}")]
    ElectronCountOutOfRange { nuclear_charge: i32, charge: i32 },
    #[error(
        "invalid molecular electron count: nuclear charge = {nuclear_charge}, molecular charge = {charge}, total electrons = {electrons}"
    )]
    InvalidElectronCount {
        nuclear_charge: i32,
        charge: i32,
        electrons: i32,
    },
    #[error(
        "invalid electron configuration: total electrons = {electrons}, multiplicity = {multiplicity}"
    )]
    IncompatibleMultiplicity { electrons: usize, multiplicity: u8 },
}

impl Deref for Molecule {
    type Target = Geometry;

    fn deref(&self) -> &Self::Target {
        &self.geometry
    }
}

impl Molecule {
    /// Creates a molecule with a validated charge and spin multiplicity.
    ///
    /// # Errors
    ///
    /// Returns an error if the charge yields a nonpositive electron count or the multiplicity is
    /// incompatible.
    ///
    /// # Panics
    ///
    /// Panics if the total nuclear charge cannot be represented as an `i32`.
    pub fn try_new(
        geometry: Geometry,
        unit: Units,
        charge: i32,
        multiplicity: NonZero<u8>,
    ) -> Result<Self, MoleculeError> {
        if geometry.atoms.is_empty() {
            return Err(MoleculeError::EmptyGeometry);
        }
        let molecule = Self {
            geometry,
            unit,
            charge,
            multiplicity,
        };
        molecule.validate_electron_configuration()?;
        Ok(molecule)
    }

    /// Builds a molecule without validating its electron configuration.
    ///
    /// This is restricted to the crate for tests and transitional internal code.
    #[allow(
        dead_code,
        reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
    )]
    pub(crate) fn new_unchecked(
        geometry: Geometry,
        unit: Units,
        charge: i32,
        multiplicity: NonZero<u8>,
    ) -> Self {
        Self {
            geometry,
            unit,
            charge,
            multiplicity,
        }
    }

    fn validate_electron_configuration(&self) -> Result<(), MoleculeError> {
        let nuclear_charge = self.nuclear_charge();
        let electrons = nuclear_charge.checked_sub(self.charge).ok_or(
            MoleculeError::ElectronCountOutOfRange {
                nuclear_charge,
                charge: self.charge,
            },
        )?;
        if electrons <= 0 {
            return Err(MoleculeError::InvalidElectronCount {
                nuclear_charge,
                charge: self.charge,
                electrons,
            });
        }
        let unpaired_electrons = i32::from(self.unpaired_electrons());
        if unpaired_electrons > electrons || (electrons - unpaired_electrons) % 2 != 0 {
            return Err(MoleculeError::IncompatibleMultiplicity {
                electrons: usize::try_from(electrons)
                    .expect("electron count was checked to be positive"),
                multiplicity: self.multiplicity.get(),
            });
        }
        Ok(())
    }

    #[must_use]
    pub fn geometry(&self) -> &Geometry {
        &self.geometry
    }

    #[must_use]
    pub fn unit(&self) -> Units {
        self.unit
    }

    #[must_use]
    pub fn charge(&self) -> i32 {
        self.charge
    }

    #[must_use]
    pub fn multiplicity(&self) -> NonZero<u8> {
        self.multiplicity
    }

    pub fn convert_to(&mut self, unit: Units) {
        if self.unit == unit {
            return;
        }

        for atom in &mut self.geometry.atoms {
            atom.position = convert_length(atom.position, self.unit, unit);
        }
        self.unit = unit;
    }

    fn nuclear_charge(&self) -> i32 {
        i32::try_from(
            self.atoms
                .iter()
                .map(|a| a.element.atomic_number())
                .sum::<u32>(),
        )
        .expect("total nuclear charge fits in the molecular charge representation")
    }

    #[must_use]
    /// Returns the electron count of the validated molecule.
    ///
    /// # Panics
    ///
    /// Panics if an internally unchecked molecule has a negative electron count
    /// or a total nuclear charge that cannot be represented as an `i32`.
    pub fn total_electrons(&self) -> usize {
        usize::try_from(self.nuclear_charge() - self.charge)
            .expect("validated electron configuration has a positive electron count")
    }

    #[must_use]
    pub fn unpaired_electrons(&self) -> u8 {
        self.multiplicity.get() - 1
    }

    #[must_use]
    pub fn occupied_orbitals(&self) -> usize {
        ((self.total_electrons() - self.unpaired_electrons() as usize) / 2)
            + self.unpaired_electrons() as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::molecules::{Atom, Geometry};
    use nalgebra::point;
    use std::num::NonZeroU8;

    #[allow(
        clippy::cast_precision_loss,
        reason = "Fixture dimensions and quadrature orders are small enough to be represented exactly in f64"
    )]
    fn atoms(symbols: &[&str]) -> Vec<Atom> {
        symbols
            .iter()
            .enumerate()
            .map(|(index, symbol)| {
                let element = Element::iter()
                    .find(|element| element.symbol() == *symbol)
                    .unwrap();
                Atom::new(element, point![0.0, 0.0, index as f64])
            })
            .collect()
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn total_electrons_supports_large_neutral_molecules() {
        let mut symbols = Vec::new();
        symbols.extend(std::iter::repeat_n("C", 27));
        symbols.extend(std::iter::repeat_n("H", 46));
        symbols.push("O");

        let molecule = Molecule::try_new(
            Geometry::new("cholesterol".to_string(), atoms(&symbols)),
            Units::Bohr,
            0,
            NonZeroU8::new(1).unwrap(),
        )
        .unwrap();

        assert_eq!(molecule.total_electrons(), 216);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn try_new_rejects_non_positive_electron_count() {
        let Err(error) = Molecule::try_new(
            Geometry::new("overcharged hydrogen".to_string(), atoms(&["H"])),
            Units::Bohr,
            2,
            NonZeroU8::new(1).unwrap(),
        ) else {
            panic!("expected invalid molecular charge")
        };

        assert_eq!(
            error,
            MoleculeError::InvalidElectronCount {
                nuclear_charge: 1,
                charge: 2,
                electrons: -1
            }
        );
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn try_new_rejects_empty_geometry() {
        let result = Molecule::try_new(
            Geometry::new("empty".to_string(), Vec::new()),
            Units::Bohr,
            0,
            NonZeroU8::new(1).unwrap(),
        );

        assert!(matches!(result, Err(MoleculeError::EmptyGeometry)));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn try_new_rejects_electron_count_subtraction_overflow() {
        let result = Molecule::try_new(
            Geometry::new("hydrogen".to_string(), atoms(&["H"])),
            Units::Bohr,
            i32::MIN,
            NonZeroU8::new(1).unwrap(),
        );

        assert!(matches!(
            result,
            Err(MoleculeError::ElectronCountOutOfRange {
                nuclear_charge: 1,
                charge: i32::MIN,
            })
        ));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn try_new_rejects_incompatible_multiplicity() {
        let result = Molecule::try_new(
            Geometry::new("triplet hydrogen".to_string(), atoms(&["H"])),
            Units::Bohr,
            0,
            NonZeroU8::new(3).unwrap(),
        );

        assert!(matches!(
            result,
            Err(MoleculeError::IncompatibleMultiplicity {
                electrons: 1,
                multiplicity: 3,
            })
        ));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn try_new_rejects_multiplicity_with_wrong_parity() {
        let result = Molecule::try_new(
            Geometry::new("doublet H2".to_string(), atoms(&["H", "H"])),
            Units::Bohr,
            0,
            NonZeroU8::new(2).unwrap(),
        );

        assert!(matches!(
            result,
            Err(MoleculeError::IncompatibleMultiplicity {
                electrons: 2,
                multiplicity: 2,
            })
        ));
    }
}
