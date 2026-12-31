//! Molecular inputs, coordinate units, and geometry diagnostics.

pub(crate) mod atom;
pub(crate) mod cartesian_to_z_matrix;
pub(crate) mod convert_length;
pub(crate) mod element_parser;
pub(crate) mod geometry;
pub(crate) mod geometry_parse_error;
pub(crate) mod internal_atom_ref;
mod internal_coordinates;
pub(crate) mod molecular_geometry;
pub(crate) mod molecule;
pub(crate) mod nuclear_repulsion_error;
pub(crate) mod positioned_z_matrix;
pub(crate) mod units;
pub(crate) mod xyz_parser;
pub(crate) mod z_matrix;
pub(crate) mod z_matrix_builder;
pub(crate) mod z_matrix_parse;

pub use convert_length::{BOHR_RADIUS_CODATA_REVISION, BOHR_RADIUS_CODATA_URL};

pub use atom::Atom;
pub use cartesian_to_z_matrix::CartesianToZMatrixError;
pub use geometry::Geometry;
pub use geometry_parse_error::{GeometryAtomLineDiagnostic, GeometryParseError};
pub use internal_atom_ref::{
    AnglePositionRef, BondPositionRef, DihedralPositionRef, InternalAtomRef, InternalAtoms,
    InternalPositionRef, InternalReferences,
};
pub use internal_coordinates::{BondAngle, BondLength, DihedralAngle, InternalCoordinateError};
pub use molecular_geometry::MolecularGeometry;
pub use molecule::{Molecule, MoleculeError};
pub use nuclear_repulsion_error::NuclearRepulsionError;
pub use positioned_z_matrix::PositionedZMatrix;
pub use units::Units;
pub use z_matrix::{geometry_frame, GeometryError, ZMatrix, ZMatrixAtom};
pub use z_matrix_builder::{AnglePlaced, BondPlaced, OriginPlaced, ZMatrixBuilder, ZMatrixEntry};
pub use z_matrix_parse::{ZMatrixParseError, ZMatrixParseErrorKind, ZMatrixReadError};
