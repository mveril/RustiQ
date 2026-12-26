#![allow(
    dead_code,
    reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
)]

use super::function_type::FunctionType;
use super::utils::{
    deserialize_option_from_empty_string, deserialize_vec_string_to_vec_f64,
    deserialize_vec_vec_string_to_vec_vec_f64,
};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::io::{BufReader, Read};

use super::{BasisId, InvalidBasisId};

/// JSON for describing metadata for a single basis set
#[derive(Debug, Deserialize)]
pub struct BasisFile {
    #[serde(default)]
    pub(crate) auxiliaries: Auxiliaries,

    /// Brief description of the basis set
    pub(crate) description: String,

    /// Data for the elements of the basis set
    pub(crate) elements: HashMap<u32, Element>,

    /// Broad family that the basis set is from
    pub(crate) family: String,

    pub(crate) function_types: HashSet<FunctionType>,

    /// Info about which schema the file follows
    pub(crate) molssi_bse_schema: MolssiBseSchema,

    /// Canonical name for this basis set
    pub(crate) name: String,

    /// Common names/capitalization of the basis set
    pub(crate) names: Vec<String>,

    pub(crate) revision_date: String,

    pub(crate) revision_description: String,

    #[serde(default)]
    pub(crate) role: Role,

    pub(crate) tags: Vec<TagElement>,

    /// Version of the basis set
    pub(crate) version: String,
}

impl BasisFile {
    /// Loads a basis file from its JSON representation.
    ///
    /// # Errors
    ///
    /// Returns an error if reading or deserializing the basis JSON fails.
    pub fn from_reader(reader: impl Read) -> Result<Self, serde_json::Error> {
        serde_json::from_reader(BufReader::new(reader))
    }

    /// Returns the alternative names declared in the basis file.
    #[must_use]
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// Returns the function types declared in the basis file.
    #[must_use]
    pub fn function_types(&self) -> &HashSet<FunctionType> {
        &self.function_types
    }

    /// Returns the atomic numbers for which this file contains basis data.
    pub fn atomic_numbers(&self) -> impl Iterator<Item = u32> + '_ {
        self.elements.keys().copied()
    }

    /// Returns the identifier derived from the canonical JSON `name` field.
    ///
    /// # Errors
    ///
    /// Returns an error if the canonical name is not a valid basis identifier.
    pub fn id(&self) -> Result<BasisId<'_>, InvalidBasisId> {
        BasisId::new(&self.name)
    }

    /// Returns the canonical basis-set name as declared in the JSON document.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// Auxiliary basis sets (fitting, etc) and how their role with this basis
#[derive(Debug, Deserialize, Hash, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AuxiliaryRole {
    Jfit,
    Jkfit,
    Rifit,
    Optri,
    Admmfit,
    Dftxfit,
    Dftjfit,
}

/// Represents either a single string or an array of unique strings
#[derive(Debug, Deserialize)]
#[serde(untagged)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AuxiliaryValue {
    Single(String),
    Multiple(Vec<String>),
}

/// Auxiliaries object with dynamic properties based on predefined role names
#[derive(Debug, Deserialize, Default)]
pub(crate) struct Auxiliaries {
    #[serde(flatten)]
    pub(crate) roles: HashMap<AuxiliaryRole, AuxiliaryValue>,
}

/// Data for a single element or atom in the basis set
#[derive(Debug, Deserialize)]
pub(crate) struct Element {
    #[serde(default)]
    pub(crate) references: Vec<Reference>,
    #[serde(default)]
    pub(crate) electron_shells: Vec<ElectronShell>,
    #[serde(default)]
    pub(crate) ecp_electrons: usize,
    /// Number of electrons replaced by ECP
    #[serde(default)]
    pub(crate) ecp_potentials: Vec<EcpPotential>,
}

/// Data for a single element or atom in the basis set
#[derive(Debug, Deserialize)]
pub(crate) struct Reference {
    /// A description of what this reference pertains to
    pub(crate) reference_description: String,
    /// Citation\/Reference keys pertaining to some basis set data
    pub(crate) reference_keys: Vec<String>,
}

/// Information for a single electronic shell
#[derive(Debug, Deserialize)]
pub(crate) struct ElectronShell {
    pub(crate) function_type: FunctionType,
    #[serde(default)]
    #[serde(deserialize_with = "deserialize_option_from_empty_string")]
    pub(crate) region: Option<ElectronShellRegion>,
    pub(crate) angular_momentum: Vec<u8>,
    #[serde(default)]
    pub(crate) r_exponents: Vec<u32>,
    #[serde(default)]
    #[serde(deserialize_with = "deserialize_vec_string_to_vec_f64")]
    pub(crate) exponents: Vec<f64>,
    #[serde(deserialize_with = "deserialize_vec_vec_string_to_vec_vec_f64")]
    pub(crate) coefficients: Vec<Vec<f64>>,
}

#[derive(Debug, Hash, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ElectronShellRegion {
    Valence,
    Polarization,
    Core,
    Tight,
    Diffuse,
}
/// ECP potential
#[derive(Debug, Deserialize)]
pub(crate) struct EcpPotential {
    pub(crate) ecp_type: EcpFunctionType,
    /// Angular momentum (as an array of integers)
    pub(crate) angular_momentum: Vec<u8>,
    /// Exponents of the r term
    pub(crate) r_exponents: Vec<u32>,
    /// Exponents of the gaussian term
    #[serde(deserialize_with = "deserialize_vec_string_to_vec_f64")]
    pub(crate) gaussian_exponents: Vec<f64>,
    /// General contraction coefficients for this contracted shell
    #[serde(deserialize_with = "deserialize_vec_vec_string_to_vec_vec_f64")]
    pub(crate) coefficients: Vec<Vec<f64>>,
}
#[derive(Debug, Hash, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EcpFunctionType {
    ScalarEcp,
    SpinorbitEcp,
}

/// Info about which schema the file follows
#[derive(Debug, Deserialize)]
pub(crate) struct MolssiBseSchema {
    /// What type of BSE JSON file this is
    pub(crate) schema_type: SchemaType,

    /// Version of the BSE complete basis set schema being used
    pub(crate) schema_version: String,
}

/// What type of BSE JSON file this is
#[derive(Debug, Hash, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SchemaType {
    Complete,
}

/// Role that this basis plays in a calculation
#[derive(Debug, Default, Hash, PartialEq, PartialOrd, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Role {
    #[default]
    Unspecified,

    Admmfit,

    Dftjfit,

    Dftxfit,

    Guess,

    Jfit,

    Jkfit,

    Optri,

    Orbital,

    Rifit,
}

impl Role {
    pub(crate) const fn as_str(&self) -> &'static str {
        match self {
            Self::Unspecified => "unspecified",
            Self::Admmfit => "admmfit",
            Self::Dftjfit => "dftjfit",
            Self::Dftxfit => "dftxfit",
            Self::Guess => "guess",
            Self::Jfit => "jfit",
            Self::Jkfit => "jkfit",
            Self::Optri => "optri",
            Self::Orbital => "orbital",
            Self::Rifit => "rifit",
        }
    }
}

/// Feature tags (for internal use/marking)
#[derive(Debug, Hash, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TagElement {
    Deprecated,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Cursor};

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn mixed_basis_preserves_nested_ecp_coefficients() {
        let basis =
            BasisFile::from_reader(include_bytes!("../../tests/data/mixed-ecp.json").as_slice())
                .unwrap();
        assert!(basis.elements.contains_key(&1));
        let rubidium = &basis.elements[&37];
        assert_eq!(rubidium.ecp_electrons, 28);
        assert_eq!(rubidium.ecp_potentials.len(), 1);
        let potential = &rubidium.ecp_potentials[0];
        assert_eq!(potential.gaussian_exponents, vec![1.25, 0.5]);
        assert_eq!(
            potential.coefficients,
            vec![vec![-3.5, 2.25], vec![0.125, -0.75]]
        );
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn mixed_basis_rejects_malformed_ecp_coefficients() {
        let fixture = include_str!("../../tests/data/mixed-ecp.json");
        for invalid in ["[[\"not-a-number\"]]", "[\"1.0\"]", "[[1.0]]"] {
            let json = fixture.replace("[[\"-3.5\", \"2.25\"], [\"0.125\", \"-0.75\"]]", invalid);
            assert_ne!(json, fixture);
            assert!(
                BasisFile::from_reader(json.as_bytes()).is_err(),
                "accepted {invalid}"
            );
        }
    }

    struct CountingReader<'a> {
        data: Cursor<&'a [u8]>,
        calls: usize,
    }

    impl Read for CountingReader<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.calls += 1;
            self.data.read(buffer)
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn basis_json_uses_bulk_reads_and_preserves_shell_data() {
        let data = include_bytes!("../../tests/data/sto-3g.json");
        let mut reader = CountingReader {
            data: Cursor::new(data.as_slice()),
            calls: 0,
        };
        let basis = BasisFile::from_reader(&mut reader).unwrap();
        assert_eq!(basis.name(), "STO-3G");
        let hydrogen = basis.elements.get(&1).unwrap();
        assert_eq!(hydrogen.electron_shells.len(), 1);
        assert_eq!(hydrogen.electron_shells[0].exponents.len(), 3);
        assert!(
            reader.calls <= data.len().div_ceil(1024) + 1,
            "{} underlying reads for {} bytes",
            reader.calls,
            data.len()
        );
    }

    struct ReaderFn<F>(F);

    impl<F: FnMut(&mut [u8]) -> io::Result<usize>> Read for ReaderFn<F> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            (self.0)(buffer)
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn basis_json_accepts_short_reads() {
        let data = include_bytes!("../../tests/data/sto-3g.json");
        let mut remaining = data.as_slice();
        let reader = ReaderFn(move |buffer: &mut [u8]| {
            let length = buffer.len().min(7);
            remaining.read(&mut buffer[..length])
        });
        assert_eq!(BasisFile::from_reader(reader).unwrap().name(), "STO-3G");
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn basis_json_preserves_reader_errors() {
        let reader = ReaderFn(|_: &mut [u8]| {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "read denied",
            ))
        });
        let error = BasisFile::from_reader(reader).unwrap_err();
        assert!(error.is_io());
        assert_eq!(error.io_error_kind(), Some(io::ErrorKind::PermissionDenied));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn basis_json_rejects_truncated_documents_and_trailing_content() {
        let data = include_bytes!("../../tests/data/sto-3g.json");
        assert!(BasisFile::from_reader(&data[..data.len() / 2])
            .unwrap_err()
            .is_eof());
        let mut trailing = data.to_vec();
        trailing.extend_from_slice(b" {} ");
        assert!(BasisFile::from_reader(trailing.as_slice())
            .unwrap_err()
            .is_syntax());
    }
}
