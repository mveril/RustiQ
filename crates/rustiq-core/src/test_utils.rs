use nalgebra::DMatrix;

use crate::{
    basis::{Basis, BasisFile},
    molecules::{Geometry, Molecule, Units},
    scf::hf::{density_guess::one_electron::OneElectron, rhf::RhfCalculation},
};

pub(crate) fn load_minimal_basis_file() -> BasisFile {
    BasisFile::from_reader(&include_bytes!("../tests/data/sto-3g.json")[..]).unwrap()
}

pub(crate) fn load_sample_geometry(path: &str) -> Geometry {
    // These numerical tests need the fixture contents, not a filesystem.
    let xyz = match path {
        "samples/h2/molecule.xyz" => include_str!("../tests/data/samples/h2/molecule.xyz"),
        "samples/h2o/h2o.xyz" => include_str!("../tests/data/samples/h2o/h2o.xyz"),
        "samples/oh/oh.xyz" => include_str!("../tests/data/samples/oh/oh.xyz"),
        _ => panic!("unknown geometry fixture: {path}"),
    };
    Geometry::from_source(path, xyz).unwrap()
}

pub(crate) fn load_sample_geometry_in_bohr(path: &str) -> Geometry {
    let mut molecule = Molecule::new_unchecked(
        load_sample_geometry(path),
        Units::Angstrom,
        0,
        std::num::NonZeroU8::MIN,
    );
    molecule.convert_to(Units::Bohr);
    molecule.geometry().clone()
}

pub(crate) fn load_sto3g_basis(geometry: &Geometry) -> Basis {
    let basis_file = load_minimal_basis_file();
    Basis::try_load(&basis_file, geometry).unwrap()
}

/// A normalized, charge-asymmetric determinant that exhibits SCF charge sloshing.
/// In the symmetric orthonormal AO basis, the occupied orbital is (cos .3, sin .3).
pub(crate) fn stretched_h2_rotated_orbitals() -> (Molecule, Basis, DMatrix<f64>) {
    let mut geometry = load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
    geometry.atoms[0].position.z = -3.0;
    geometry.atoms[1].position.z = 3.0;
    let basis = load_sto3g_basis(&geometry);
    let molecule = Molecule::try_new(geometry, Units::Bohr, 0, std::num::NonZeroU8::MIN).unwrap();
    let eig = basis.overlap_ints().symmetric_eigen();
    let inverse_sqrt = &eig.eigenvectors
        * DMatrix::from_diagonal(&eig.eigenvalues.map(|value| value.sqrt().recip()))
        * eig.eigenvectors.transpose();
    let (sin, cos) = 0.3_f64.sin_cos();
    let rotation = DMatrix::from_row_slice(2, 2, &[cos, -sin, sin, cos]);
    (molecule, basis, inverse_sqrt * rotation)
}

/// Optional test bridge to live `PySCF` checks; no production export API.
pub(crate) fn write_damping_reference(name: &str, value: &serde_json::Value) {
    if let Some(directory) = std::env::var_os("RUSTIQ_DAMPING_OUTPUT") {
        std::fs::write(
            std::path::Path::new(&directory).join(format!("{name}.json")),
            serde_json::to_vec(value).unwrap(),
        )
        .unwrap();
    }
}

pub(crate) fn new_one_electron_scf<'a>(
    molecule: &'a Molecule,
    basis: &'a Basis,
    max_iterations: usize,
    convergence_threshold: f64,
) -> RhfCalculation<'a> {
    RhfCalculation::new(
        molecule,
        basis,
        max_iterations,
        convergence_threshold,
        1e-8,
        OneElectron::default(),
    )
    .unwrap()
}

#[allow(
    clippy::struct_field_names,
    reason = "Energy suffixes distinguish the scientific quantities in reference comparisons"
)]
pub(crate) struct ScfReferenceResult {
    pub(crate) electronic_energy: f64,
    pub(crate) nuclear_repulsion_energy: f64,
    pub(crate) total_energy: f64,
}

pub(crate) fn run_sto3g_scf_for_sample(path: &str) -> ScfReferenceResult {
    let molecule = Molecule::try_new(
        load_sample_geometry_in_bohr(path),
        Units::Bohr,
        0,
        std::num::NonZeroU8::MIN,
    )
    .unwrap();
    let geometry = molecule.geometry().clone();
    let basis = load_sto3g_basis(&geometry);
    let mut scf = new_one_electron_scf(&molecule, &basis, 100, 1e-8);

    let crate::scf::hf::result::ScfOutcome::Converged(result) = scf.run().unwrap() else {
        panic!("reference SCF must converge");
    };

    ScfReferenceResult {
        electronic_energy: result.electronic_energy,
        nuclear_repulsion_energy: result.nuclear_repulsion_energy,
        total_energy: result.total_energy,
    }
}
