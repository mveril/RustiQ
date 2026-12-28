use super::{basis_file::Role, BasisFile, BasisId, InvalidBasisId};
use miette::Diagnostic;
use thiserror::Error;

/// An auxiliary basis whose identifier and declared use have been checked.
///
/// The builder checks that the file can be used for the particular molecule
/// and integral backend. The currently supported fitting mode is Coulomb and
/// exchange (JK).
#[derive(Debug, Clone)]
pub struct DensityFittingBasis<'a> {
    file: &'a BasisFile,
    id: BasisId<'a>,
}

impl<'a> DensityFittingBasis<'a> {
    /// Infer the fitting mode from the role declared in the file.
    ///
    /// # Errors
    ///
    /// Returns an error if no fitting mode can be inferred, the declared
    /// role is unsupported, or the canonical identifier is invalid.
    pub fn from_file(file: &'a BasisFile) -> Result<Self, DensityFittingBasisError> {
        if matches!(file.role, Role::Orbital | Role::Unspecified) {
            return Err(DensityFittingBasisError::MissingRole {
                basis: file.name().to_owned(),
            });
        }
        Self::for_jk(file)
    }

    /// Explicitly select a basis for Coulomb and exchange fitting.
    ///
    /// This also accepts a file declared orbital or without a role, so custom
    /// fitting bases need not claim a catalog role. Explicitly incompatible
    /// fitting roles are not accepted.
    ///
    /// # Errors
    ///
    /// Returns an error if the declared role is incompatible with JK or the
    /// canonical identifier is invalid.
    pub fn for_jk(file: &'a BasisFile) -> Result<Self, DensityFittingBasisError> {
        if !matches!(file.role, Role::Jkfit | Role::Orbital | Role::Unspecified) {
            return Err(DensityFittingBasisError::IncompatibleRole {
                basis: file.name().to_owned(),
                role: file.role.as_str(),
            });
        }
        Ok(Self {
            file,
            id: BasisId::new(file.name().trim())?,
        })
    }

    /// The validated identifier derived from the canonical name in the file.
    #[must_use]
    pub fn id(&self) -> &BasisId<'a> {
        &self.id
    }

    #[must_use]
    pub(crate) fn file(&self) -> &'a BasisFile {
        self.file
    }
}

/// A file could not be selected as an auxiliary basis for density fitting.
#[derive(Debug, Error, Diagnostic)]
#[non_exhaustive]
pub enum DensityFittingBasisError {
    #[error("cannot infer a density fitting mode from the role of basis '{basis}'")]
    #[diagnostic(
        code(rustiq::basis::density_fitting_role_missing),
        help("select JK explicitly for a custom auxiliary basis")
    )]
    MissingRole { basis: String },
    #[error(
        "basis '{basis}' declares role '{role}', which is incompatible with JK density fitting"
    )]
    #[diagnostic(code(rustiq::basis::density_fitting_role_incompatible))]
    IncompatibleRole { basis: String, role: &'static str },
    #[error(transparent)]
    #[diagnostic(code(rustiq::basis::density_fitting_identifier))]
    InvalidIdentifier(#[from] InvalidBasisId),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn basis_with_role(role: Option<&str>) -> BasisFile {
        let mut json: serde_json::Value =
            serde_json::from_slice(include_bytes!("../../tests/data/sto-3g.json")).unwrap();
        if let Some(role) = role {
            json["role"] = role.into();
        } else {
            json.as_object_mut().unwrap().remove("role");
        }
        let json = serde_json::to_vec(&json).unwrap();
        BasisFile::from_reader(json.as_slice()).unwrap()
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn infers_jk_and_uses_the_canonical_identifier() {
        let file = basis_with_role(Some("jkfit"));
        let auxiliary = DensityFittingBasis::from_file(&file).unwrap();
        assert_eq!(auxiliary.id().as_str(), "sto-3g");
        assert!(std::ptr::eq(auxiliary.file(), &raw const file));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn custom_basis_requires_explicit_jk_when_role_does_not_identify_a_fit() {
        for role in [Some("orbital"), None] {
            let file = basis_with_role(role);
            assert!(matches!(
                DensityFittingBasis::from_file(&file),
                Err(DensityFittingBasisError::MissingRole { .. })
            ));
            assert!(DensityFittingBasis::for_jk(&file).is_ok());
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn rejects_declared_incompatible_roles_even_when_jk_is_explicit() {
        for role in ["jfit", "rifit", "dftxfit"] {
            let file = basis_with_role(Some(role));
            for result in [
                DensityFittingBasis::from_file(&file),
                DensityFittingBasis::for_jk(&file),
            ] {
                assert!(matches!(
                    result,
                    Err(DensityFittingBasisError::IncompatibleRole { role: declared, .. })
                        if declared == role
                ));
            }
        }
    }
}
