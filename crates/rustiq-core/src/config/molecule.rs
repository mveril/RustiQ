use std::num::NonZeroU8;

use miette::{Diagnostic, SourceSpan};
use thiserror::Error;

#[cfg(feature = "input")]
use rustiq_input::config::{ConversionError, MoleculeConfig as InputMoleculeConfig};

use super::Located;
use crate::molecules::{Geometry, Molecule, MoleculeError, Units};

/// Error while applying molecular configuration to a geometry.
///
/// The optional spans identify values in an input frontend, without retaining
/// its source text or depending on calculation orchestration.
#[derive(Debug, Error, Diagnostic)]
#[error("{error}")]
#[diagnostic(code(rustiq::calculation::molecule))]
pub struct MoleculeConfigError {
    #[source]
    pub error: MoleculeError,
    #[label("molecular charge")]
    pub charge_span: Option<SourceSpan>,
    #[label("spin multiplicity")]
    pub multiplicity_span: Option<SourceSpan>,
}

/// Molecular state and coordinate units, independent of geometry file paths.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct MoleculeConfig {
    pub units: Units,
    pub charge: Located<i32>,
    pub multiplicity: Located<NonZeroU8>,
}

impl Default for MoleculeConfig {
    fn default() -> Self {
        Self {
            units: Units::Bohr,
            charge: 0.into(),
            multiplicity: NonZeroU8::MIN.into(),
        }
    }
}

impl MoleculeConfig {
    /// Convert the scientific molecular settings using an application-supplied geometry path.
    ///
    /// Available with the `input` feature. The returned record contains the
    /// configured units, charge and spin multiplicity, together with the
    /// supplied path. The path is not opened, resolved or relocated, and
    /// optional source spans are not retained.
    ///
    /// Use the record to update an editable runfile configuration. This
    /// operation does not validate the molecular state against a geometry
    /// or validate the complete runfile.
    ///
    /// ```
    /// use rustiq_core::{
    ///     config::MoleculeConfig,
    ///     input::config::CalculationConfig,
    ///     molecules::Units,
    /// };
    /// use std::path::PathBuf;
    ///
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut config = MoleculeConfig::default();
    /// config.units = Units::Angstrom;
    /// let mut draft = CalculationConfig::new("sto-3g")?.into_editable();
    /// draft.molecule = config.to_input(PathBuf::from("molecule.xyz"))?;
    /// let validated = draft.validate()?;
    /// assert_eq!(validated.molecule.geometry.path(), Some(std::path::Path::new("molecule.xyz")));
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns an error if the path is empty or cannot be represented in a runfile.
    #[cfg(feature = "input")]
    pub fn to_input(
        &self,
        geometry: std::path::PathBuf,
    ) -> Result<InputMoleculeConfig, ConversionError> {
        use rustiq_input::config::validate_geometry_path;

        let invalid = |message: String| ConversionError::InvalidValue {
            field: "molecule.geometry",
            message,
        };
        let path = geometry
            .to_str()
            .ok_or_else(|| invalid("expected a UTF-8 path".into()))?;
        validate_geometry_path(path).map_err(|error| invalid(error.to_string()))?;
        Ok(InputMoleculeConfig {
            geometry: rustiq_input::config::GeometryInput::Path(geometry),
            units: self.units.into(),
            charge: self.charge.value,
            multiplicity: self.multiplicity.value,
        })
    }

    /// Builds and validates a molecule from its geometry and configuration.
    ///
    /// # Errors
    ///
    /// Returns an error if the charge yields a nonpositive electron count or the multiplicity is
    /// incompatible.
    pub fn build(&self, geometry: Geometry) -> Result<Molecule, MoleculeConfigError> {
        Molecule::try_new(
            geometry,
            self.units,
            self.charge.value,
            self.multiplicity.value,
        )
        .map_err(|error| MoleculeConfigError {
            charge_span: self.charge.span,
            multiplicity_span: matches!(error, MoleculeError::IncompatibleMultiplicity { .. })
                .then_some(self.multiplicity.span)
                .flatten(),
            error,
        })
    }
}
