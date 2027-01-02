use mendeleev::Element;
use std::{num::NonZero, ops::Deref};

use thiserror::Error;

use super::{geometry::Geometry, units::Units};

pub struct Molecule {
    geometry: Geometry,
    unit: Units,
    charge: i32,
    multiplicity: NonZero<u8>,
    electrons: usize,
}

#[derive(Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum MoleculeError {
    #[error("molecule geometry must contain at least one atom")]
    EmptyGeometry,
    #[error("total nuclear charge is outside the supported integer range")]
    NuclearChargeOutOfRange,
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

/// Sum the nuclear charges of known elements within the supported integer range.
///
/// # Errors
///
/// Returns an error if the sum overflows the molecular charge representation.
pub fn checked_nuclear_charge(
    elements: impl IntoIterator<Item = Element>,
) -> Result<i32, MoleculeError> {
    elements.into_iter().try_fold(0_i32, |total, element| {
        let atomic_number = i32::try_from(element.atomic_number())
            .map_err(|_| MoleculeError::NuclearChargeOutOfRange)?;
        total
            .checked_add(atomic_number)
            .ok_or(MoleculeError::NuclearChargeOutOfRange)
    })
}

/// Check the electron count for a known total nuclear charge and molecular charge.
///
/// # Errors
///
/// Returns an error for a nonpositive count or subtraction overflow.
pub fn electron_count(nuclear_charge: i32, charge: i32) -> Result<usize, MoleculeError> {
    let electrons =
        nuclear_charge
            .checked_sub(charge)
            .ok_or(MoleculeError::ElectronCountOutOfRange {
                nuclear_charge,
                charge,
            })?;
    if electrons <= 0 {
        return Err(MoleculeError::InvalidElectronCount {
            nuclear_charge,
            charge,
            electrons,
        });
    }
    usize::try_from(electrons).map_err(|_| MoleculeError::ElectronCountOutOfRange {
        nuclear_charge,
        charge,
    })
}

/// Check the spin multiplicity against a positive electron count.
///
/// # Errors
///
/// Returns an error when the requested spin multiplicity is incompatible.
pub fn validate_spin_multiplicity(
    electrons: usize,
    multiplicity: NonZero<u8>,
) -> Result<(), MoleculeError> {
    let unpaired = usize::from(multiplicity.get() - 1);
    if unpaired > electrons || !(electrons - unpaired).is_multiple_of(2) {
        return Err(MoleculeError::IncompatibleMultiplicity {
            electrons,
            multiplicity: multiplicity.get(),
        });
    }
    Ok(())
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
    /// Returns an error for an empty geometry, an unsupported nuclear charge,
    /// a nonpositive electron count, or incompatible spin multiplicity.
    pub fn try_new(
        geometry: Geometry,
        unit: Units,
        charge: i32,
        multiplicity: NonZero<u8>,
    ) -> Result<Self, MoleculeError> {
        if geometry.atoms.is_empty() {
            return Err(MoleculeError::EmptyGeometry);
        }
        let nuclear_charge =
            checked_nuclear_charge(geometry.atoms.iter().map(|atom| atom.element))?;
        let electrons = electron_count(nuclear_charge, charge)?;
        validate_spin_multiplicity(electrons, multiplicity)?;
        Ok(Self {
            geometry,
            unit,
            charge,
            multiplicity,
            electrons,
        })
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
        self.geometry.convert_units(self.unit, unit);
        self.unit = unit;
    }

    /// Returns the electron count of the validated molecule.
    #[must_use]
    pub const fn total_electrons(&self) -> usize {
        self.electrons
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
    fn shared_electronic_state_checks_are_independent_of_coordinates() {
        let nuclear_charge = checked_nuclear_charge([Element::H, Element::O]).unwrap();
        assert_eq!(nuclear_charge, 9);
        let electrons = electron_count(nuclear_charge, 0).unwrap();
        assert_eq!(electrons, 9);
        assert_eq!(
            validate_spin_multiplicity(electrons, NonZeroU8::new(2).unwrap()),
            Ok(())
        );
        assert!(matches!(
            validate_spin_multiplicity(electrons, NonZeroU8::MIN),
            Err(MoleculeError::IncompatibleMultiplicity { .. })
        ));
        assert!(matches!(
            electron_count(2, 2),
            Err(MoleculeError::InvalidElectronCount { .. })
        ));
        assert!(matches!(
            electron_count(2, i32::MIN),
            Err(MoleculeError::ElectronCountOutOfRange { .. })
        ));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn unit_conversion_preserves_validated_electronic_state() {
        let mut molecule = Molecule::try_new(
            Geometry::new("OH".to_owned(), atoms(&["O", "H"])),
            Units::Angstrom,
            0,
            NonZeroU8::new(2).unwrap(),
        )
        .unwrap();
        assert_eq!(molecule.total_electrons(), 9);
        molecule.convert_to(Units::Bohr);
        assert_eq!(molecule.total_electrons(), 9);
        assert_eq!(molecule.multiplicity().get(), 2);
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
