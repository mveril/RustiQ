use super::nuclear_repulsion_error::NuclearRepulsionError;
use super::Units;
use super::{atom::Atom, geometry_parse_error::GeometryParseError, xyz_parser::parse_xyz};
use core::iter::Iterator;
use delegate::delegate;
#[cfg(test)]
use mendeleev::Element;
use nalgebra::{distance, Isometry3, Matrix3, Point3, Rotation3, Translation3, Vector3};
#[cfg(feature = "rayon")]
use rayon::iter::IntoParallelIterator;
use std::ops::{Index, IndexMut, Range};
use std::path::Path;
#[allow(
    dead_code,
    reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
)]
use std::{
    fmt::{self, Display},
    fs::File,
    io::{BufRead, BufReader, Cursor, Write},
    str::FromStr,
};

#[derive(Debug, Clone)]
pub struct Geometry {
    pub comment: String,
    pub atoms: Vec<Atom>,
}

impl Geometry {
    #[must_use]
    pub fn new(comment: String, atoms: Vec<Atom>) -> Self {
        Geometry { comment, atoms }
    }

    /// Parses an XYZ geometry with a source name for diagnostics.
    ///
    /// # Errors
    ///
    /// Returns an error if the source is not a valid XYZ geometry.
    pub fn from_source(
        source_name: impl Into<String>,
        source: &str,
    ) -> Result<Self, GeometryParseError> {
        parse_xyz(source_name, source)
    }

    /// Reads and parses an XYZ geometry.
    ///
    /// # Errors
    ///
    /// Returns an error if reading fails or the input is not a valid XYZ geometry.
    pub fn from_reader(mut reader: impl BufRead) -> Result<Self, GeometryParseError> {
        let mut source = String::new();
        reader.read_to_string(&mut source)?;
        Self::from_source("<geometry>", &source)
    }

    /// Reads and parses an XYZ geometry from an open file.
    ///
    /// # Errors
    ///
    /// Returns an error if reading fails or the file is not a valid XYZ geometry.
    pub fn from_file(file: File) -> Result<Self, GeometryParseError> {
        Self::from_reader(BufReader::new(file))
    }

    /// Loads an XYZ geometry from a filesystem path.
    ///
    /// # Errors
    ///
    /// Returns an error if reading fails or the file is not a valid XYZ geometry.
    pub fn from_path(path: &Path) -> Result<Self, GeometryParseError> {
        let source = std::fs::read_to_string(path)?;
        Self::from_source(path.display().to_string(), &source)
    }

    #[allow(
        clippy::wrong_self_convention,
        reason = "The existing consuming writer API is preserved for compatibility"
    )]
    /// Writes the geometry in XYZ format.
    ///
    /// # Errors
    ///
    /// Returns an error if writing the XYZ geometry fails.
    pub fn to_writer(self, mut writer: impl Write) -> std::io::Result<()> {
        write!(writer, "{self}")?;
        Ok(())
    }

    /// Converts the coordinates between explicitly supplied length units.
    ///
    /// The geometry itself does not store a unit; the caller owns that context.
    pub fn convert_units(&mut self, from: Units, to: Units) {
        if from == to {
            return;
        }
        for atom in &mut self.atoms {
            atom.position = super::convert_length::convert_length(atom.position, from, to);
        }
    }

    /// Computes nuclear repulsion in Hartree for coordinates in Bohr.
    ///
    /// # Errors
    ///
    /// Returns an error if two atoms occupy the same position.
    pub fn nucl_repulsion(&self) -> Result<f64, NuclearRepulsionError> {
        self.atoms
            .iter()
            .enumerate()
            .flat_map(|(i, atom_i)| {
                self.atoms[i + 1..]
                    .iter()
                    .map(move |atom_j| [atom_i, atom_j])
            })
            .try_fold(0.0, |energy, [atom_i, atom_j]| {
                let r_ij = distance(&atom_i.position, &atom_j.position);
                if r_ij == 0.0 {
                    return Err(NuclearRepulsionError::CoincidentAtoms);
                }
                let z_i = f64::from(atom_i.element.atomic_number());
                let z_j = f64::from(atom_j.element.atomic_number());
                Ok(energy + z_i * z_j / r_ij)
            })
    }

    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        reason = "The allocated atom count is represented in f64 to compute the coordinate average"
    )]
    /// Returns the geometric center, or the origin for an empty geometry.
    ///
    /// Empty geometries are not valid molecules; the origin is retained here as
    /// a defensive convention for geometry-only transformations.
    pub fn center(&self) -> Point3<f64> {
        if self.atoms.is_empty() {
            return Point3::origin();
        }
        (self
            .atoms
            .iter()
            .map(|a| a.position.coords)
            .sum::<Vector3<f64>>()
            / self.atoms.len() as f64)
            .into()
    }

    /// Computes the center of mass using the element atomic masses.
    /// An empty geometry returns the origin as a defensive convention; it is
    /// rejected by [`crate::molecules::Molecule::try_new`].
    #[must_use]
    pub fn mass_center(&self) -> Point3<f64> {
        if self.atoms.is_empty() {
            return Point3::origin();
        }
        let total_mass: f64 = self
            .atoms
            .iter()
            .map(|atom| f64::from(atom.element.atomic_weight()))
            .sum();
        (self
            .atoms
            .iter()
            .map(|atom| atom.position.coords * f64::from(atom.element.atomic_weight()))
            .sum::<Vector3<f64>>()
            / total_mass)
            .into()
    }

    #[must_use]
    /// Returns the nuclear-charge-weighted center, or the origin for an empty
    /// geometry. Empty geometries are not valid molecules.
    pub fn charge_center(&self) -> Point3<f64> {
        if self.atoms.is_empty() {
            return Point3::origin();
        }
        (self
            .atoms
            .iter()
            .map(|a| a.position.coords * f64::from(a.element.atomic_number()))
            .sum::<Vector3<f64>>()
            / self
                .atoms
                .iter()
                .map(|a| f64::from(a.element.atomic_number()))
                .sum::<f64>())
        .into()
    }

    pub fn translate(&mut self, translation: Translation3<f64>) {
        for atom in &mut self.atoms {
            atom.position = translation * atom.position;
        }
    }

    pub fn rotate(&mut self, rotation: Rotation3<f64>) {
        for atom in &mut self.atoms {
            atom.position = rotation * atom.position;
        }
    }

    pub fn transform(&mut self, transformation: &Isometry3<f64>) {
        for atom in &mut self.atoms {
            atom.position = transformation * atom.position;
        }
    }

    pub fn centering(&mut self) {
        let center = self.center();
        let translation = Translation3::from(-center.coords);
        self.translate(translation);
    }

    /// Translates the geometry so that its center of mass is at the origin.
    pub fn mass_centering(&mut self) {
        let mass_center = self.mass_center();
        let translation = Translation3::from(-mass_center.coords);
        self.translate(translation);
    }

    pub fn charge_centering(&mut self) {
        let charge_center = self.charge_center();
        let translation = Translation3::from(-charge_center.coords);
        self.translate(translation);
    }

    /// Computes the inertia tensor about the current coordinate origin.
    #[must_use]
    pub fn inertia_tensor(&self) -> Matrix3<f64> {
        self.atoms.iter().fold(Matrix3::zeros(), |tensor, atom| {
            let mass = f64::from(atom.element.atomic_weight());
            let r = atom.position.coords;
            let atom_tensor = mass * (r.dot(&r) * Matrix3::identity() - r * r.transpose());

            tensor + atom_tensor
        })
    }

    /// Centers the geometry by mass and rotates it onto its principal axes.
    pub fn orient_along_principal_axes(&mut self) {
        self.mass_centering();

        let eigen = self.inertia_tensor().symmetric_eigen();
        let axes: nalgebra::Matrix<
            f64,
            nalgebra::Const<3>,
            nalgebra::Const<3>,
            nalgebra::ArrayStorage<f64, 3, 3>,
        > = ensure_direct_basis(eigen.eigenvectors);
        let rotation = Rotation3::from_matrix_unchecked(axes.transpose());

        self.rotate(rotation);
    }
}

fn ensure_direct_basis(mut axes: Matrix3<f64>) -> Matrix3<f64> {
    if axes.determinant() < 0.0 {
        axes.column_mut(2).neg_mut();
    }
    axes
}

impl FromStr for Geometry {
    type Err = GeometryParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let cursor = Cursor::new(s);
        Self::from_reader(cursor)
    }
}

impl Display for Geometry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let width = f.width().unwrap_or(12);
        let precision = f.precision().unwrap_or(6);
        writeln!(f, "{}", self.atoms.len())?;
        writeln!(f, "{}", self.comment)?;
        for atom in &self.atoms {
            writeln!(
                f,
                "{:<2} {:>width$.precision$} {:>width$.precision$} {:>width$.precision$}",
                atom.element.symbol(),
                atom.position.x,
                atom.position.y,
                atom.position.z,
                width = width,
                precision = precision
            )?;
        }
        Ok(())
    }
}

impl IntoIterator for Geometry {
    type Item = Atom;
    type IntoIter = std::vec::IntoIter<Self::Item>;

    delegate! {
        to self.atoms {
            fn into_iter(self) -> Self::IntoIter;
        }
    }
}

#[allow(
    clippy::into_iter_without_iter,
    reason = "The public atoms collection already provides iter; preserve the existing geometry API"
)]
impl<'a> IntoIterator for &'a Geometry {
    type Item = &'a Atom;
    type IntoIter = std::slice::Iter<'a, Atom>;

    fn into_iter(self) -> Self::IntoIter {
        self.atoms.iter()
    }
}

#[cfg(feature = "rayon")]
impl IntoParallelIterator for Geometry {
    type Item = Atom;
    type Iter = rayon::vec::IntoIter<Atom>;

    delegate! {
        to self.atoms {
            fn into_par_iter(self) -> Self::Iter;
        }
    }
}

impl Index<usize> for Geometry {
    type Output = Atom;

    delegate! {
        to self.atoms {
            fn index(&self, index: usize) -> &Self::Output;
        }
    }
}

impl IndexMut<usize> for Geometry {
    delegate! {
        to self.atoms {
            fn index_mut(&mut self, index: usize) -> &mut Self::Output;
        }
    }
}

impl Index<Range<usize>> for Geometry {
    type Output = [Atom];

    delegate! {
        to self.atoms {
            fn index(&self, index: Range<usize>) -> &Self::Output;
        }
    }
}

impl IndexMut<Range<usize>> for Geometry {
    delegate! {
        to self.atoms {
            fn index_mut(&mut self, index: Range<usize>) -> &mut Self::Output;
        }
    }
}

impl Extend<Atom> for Geometry {
    delegate! {
        to self.atoms {
            fn extend<T: IntoIterator<Item = Atom>>(&mut self, iter: T);
        }
    }
}

impl AsRef<Vec<Atom>> for Geometry {
    delegate! {
        to self.atoms {
            fn as_ref(&self) -> &Vec<Atom>;
        }
    }
}

impl AsMut<Vec<Atom>> for Geometry {
    delegate! {
        to self.atoms {
            fn as_mut(&mut self) -> &mut Vec<Atom>;
        }
    }
}

impl AsRef<[Atom]> for Geometry {
    delegate! {
        to self.atoms {
            fn as_ref(&self) -> &[Atom];
        }
    }
}

impl AsMut<[Atom]> for Geometry {
    delegate! {
        to self.atoms {
            fn as_mut(&mut self) -> &mut [Atom];
        }
    }
}

#[cfg(test)]
mod tests {
    use nalgebra::{point, Isometry3, Matrix3, Rotation3, Translation3, Vector3};
    use std::f64::consts::FRAC_PI_2;

    use super::*;

    #[cfg(feature = "rayon")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn parallel_iteration_preserves_atom_order() {
        use rayon::iter::ParallelIterator;

        let geometry = Geometry::from_source("oh.xyz", "2\nOH\nO 0 0 0\n1 0 0 1\n").unwrap();
        let elements: Vec<_> = geometry.into_par_iter().map(|atom| atom.element).collect();
        assert_eq!(elements, [Element::O, Element::H]);
    }

    fn assert_point_close(actual: Point3<f64>, expected: Point3<f64>) {
        assert!(
            (actual - expected).norm() < 1e-10,
            "expected {expected:?}, found {actual:?}"
        );
    }

    fn assert_matrix_close(actual: Matrix3<f64>, expected: Matrix3<f64>) {
        assert!(
            (actual - expected).norm() < 1e-10,
            "expected {expected:?}, found {actual:?}"
        );
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn geometry_unit_conversion_does_not_require_a_molecular_state() {
        let mut geometry = Geometry::new(
            "atomic hydrogen".to_owned(),
            vec![Atom::new(Element::H, point![1.0, 0.0, 0.0])],
        );
        geometry.convert_units(Units::Bohr, Units::Angstrom);
        assert_eq!(
            geometry.atoms[0].position.x.to_bits(),
            0x3fe0_ef05_0bd3_bd7a
        );
        geometry.convert_units(Units::Angstrom, Units::Bohr);
        assert_eq!(geometry.atoms[0].position.x.to_bits(), 1.0_f64.to_bits());
        assert_eq!(geometry.atoms[0].element, Element::H);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_geometry_parsing_keeps_coordinates_unchanged() {
        let xyz_data = "\
2
Hydrogen molecule (centered)
H  0.000000  0.000000  -0.370000
H  0.000000  0.000000   0.370000
";

        let cursor = Cursor::new(xyz_data);
        let geometry = Geometry::from_reader(cursor).expect("Failed to parse Geometry");

        assert_eq!(geometry.atoms.len(), 2);

        let expected_position1 = point![0.0, 0.0, -0.370_000];
        let expected_position2 = point![0.0, 0.0, 0.370_000];

        let atom1 = &geometry.atoms[0];
        let atom2 = &geometry.atoms[1];

        assert_eq!(atom1.element.symbol(), "H");
        assert_eq!(atom2.element.symbol(), "H");

        assert!((atom1.position.x - expected_position1.x).abs() < 1e-6);
        assert!((atom1.position.y - expected_position1.y).abs() < 1e-6);
        assert!((atom1.position.z - expected_position1.z).abs() < 1e-6);

        assert!((atom2.position.x - expected_position2.x).abs() < 1e-6);
        assert!((atom2.position.y - expected_position2.y).abs() < 1e-6);
        assert!((atom2.position.z - expected_position2.z).abs() < 1e-6);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_geometry_display() {
        let point_angstrom = point!(0.0, 0.0, -0.370_000);
        let atom1 = Atom::new(Element::H, point_angstrom);
        let atom2 = Atom::new(Element::H, Point3::new(0.0, 0.0, -point_angstrom.z));
        let geometry = Geometry::new(
            "Hydrogen molecule (centered)".to_string(),
            vec![atom1, atom2],
        );

        let expected_output = format!(
            "2\nHydrogen molecule (centered)\nH  {:>12.6} {:>12.6} {:>12.6}\nH  {:>12.6} {:>12.6} {:>12.6}\n",
            point_angstrom.x,
            point_angstrom.y,
            point_angstrom.z,
            point_angstrom.x,
            point_angstrom.y,
            -point_angstrom.z,
        );

        let output = format!("{geometry}");
        assert_eq!(output, expected_output);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_translate_geometry() {
        let mut geometry = Geometry::new(
            "Translate".to_string(),
            vec![
                Atom::new(Element::H, point![0.0, 0.0, 0.0]),
                Atom::new(Element::He, point![1.0, 2.0, 3.0]),
            ],
        );

        geometry.translate(Translation3::new(1.0, -2.0, 0.5));

        assert_point_close(geometry.atoms[0].position, point![1.0, -2.0, 0.5]);
        assert_point_close(geometry.atoms[1].position, point![2.0, 0.0, 3.5]);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_rotate_geometry() {
        let mut geometry = Geometry::new(
            "Rotate".to_string(),
            vec![Atom::new(Element::H, point![1.0, 0.0, 0.0])],
        );

        geometry.rotate(Rotation3::from_axis_angle(&Vector3::z_axis(), FRAC_PI_2));

        assert_point_close(geometry.atoms[0].position, point![0.0, 1.0, 0.0]);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_transform_geometry_with_isometry() {
        let mut geometry = Geometry::new(
            "Transform".to_string(),
            vec![Atom::new(Element::H, point![1.0, 0.0, 0.0])],
        );
        let rotation = Rotation3::from_axis_angle(&Vector3::z_axis(), FRAC_PI_2);
        let translation = Translation3::new(0.0, 1.0, 0.0);
        let isometry = Isometry3::from_parts(translation, rotation.into());

        geometry.transform(&isometry);

        assert_point_close(geometry.atoms[0].position, point![0.0, 2.0, 0.0]);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_centering_moves_geometric_center_to_origin() {
        let mut geometry = Geometry::new(
            "Center".to_string(),
            vec![
                Atom::new(Element::H, point![0.0, 0.0, 0.0]),
                Atom::new(Element::He, point![2.0, 0.0, 0.0]),
            ],
        );

        geometry.centering();

        assert_point_close(geometry.center(), Point3::origin());
        assert_point_close(geometry.atoms[0].position, point![-1.0, 0.0, 0.0]);
        assert_point_close(geometry.atoms[1].position, point![1.0, 0.0, 0.0]);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn empty_geometry_centers_use_defensive_origin() {
        let geometry = Geometry::new("empty".to_string(), Vec::new());

        assert_eq!(geometry.center(), Point3::origin());
        assert_eq!(geometry.mass_center(), Point3::origin());
        assert_eq!(geometry.charge_center(), Point3::origin());
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_mass_centering_moves_mass_center_to_origin() {
        let mut geometry = Geometry::new(
            "Mass center".to_string(),
            vec![
                Atom::new(Element::H, point![0.0, 0.0, 0.0]),
                Atom::new(Element::He, point![2.0, 0.0, 0.0]),
            ],
        );

        geometry.mass_centering();

        assert_point_close(geometry.mass_center(), Point3::origin());
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_charge_centering_moves_charge_center_to_origin() {
        let mut geometry = Geometry::new(
            "Charge center".to_string(),
            vec![
                Atom::new(Element::H, point![0.0, 0.0, 0.0]),
                Atom::new(Element::He, point![2.0, 0.0, 0.0]),
            ],
        );

        geometry.charge_centering();

        assert_point_close(geometry.charge_center(), Point3::origin());
        assert_point_close(geometry.atoms[0].position, point![-4.0 / 3.0, 0.0, 0.0]);
        assert_point_close(geometry.atoms[1].position, point![2.0 / 3.0, 0.0, 0.0]);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_inertia_tensor_uses_mass_weighted_outer_products() {
        let geometry = Geometry::new(
            "Inertia tensor".to_string(),
            vec![
                Atom::new(Element::H, point![1.0, 2.0, 3.0]),
                Atom::new(Element::H, point![-2.0, 0.5, 1.0]),
            ],
        );
        let mass = f64::from(Element::H.atomic_weight());
        let expected = mass
            * Matrix3::new(
                13.0 + 1.25,
                -2.0 + 1.0,
                -3.0 + 2.0,
                -2.0 + 1.0,
                10.0 + 5.0,
                -6.0 - 0.5,
                -3.0 + 2.0,
                -6.0 - 0.5,
                5.0 + 4.25,
            );

        assert_matrix_close(geometry.inertia_tensor(), expected);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_orient_along_principal_axes_centers_mass_and_diagonalizes_inertia() {
        let mut geometry = Geometry::new(
            "Orient".to_string(),
            vec![
                Atom::new(Element::O, point![1.0, 2.0, 0.5]),
                Atom::new(Element::H, point![2.2, 2.4, 1.7]),
                Atom::new(Element::H, point![0.4, 3.1, 1.2]),
            ],
        );

        geometry.orient_along_principal_axes();

        assert_point_close(geometry.mass_center(), Point3::origin());
        let tensor = geometry.inertia_tensor();
        assert!(tensor[(0, 1)].abs() < 1e-10);
        assert!(tensor[(0, 2)].abs() < 1e-10);
        assert!(tensor[(1, 2)].abs() < 1e-10);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_orient_along_principal_axes_preserves_pairwise_distances() {
        let mut geometry = Geometry::new(
            "Orient distances".to_string(),
            vec![
                Atom::new(Element::C, point![1.0, -0.4, 0.2]),
                Atom::new(Element::O, point![0.2, 1.3, -0.6]),
                Atom::new(Element::H, point![-0.8, 0.1, 1.5]),
                Atom::new(Element::H, point![1.9, 0.6, 1.1]),
            ],
        );
        let original_distances = pairwise_distances(&geometry);

        geometry.orient_along_principal_axes();

        let oriented_distances = pairwise_distances(&geometry);
        assert_eq!(oriented_distances.len(), original_distances.len());
        for (actual, expected) in oriented_distances.into_iter().zip(original_distances) {
            assert!((actual - expected).abs() < 1e-10);
        }
    }

    fn pairwise_distances(geometry: &Geometry) -> Vec<f64> {
        geometry
            .atoms
            .iter()
            .enumerate()
            .flat_map(|(i, atom_i)| {
                geometry.atoms[i + 1..]
                    .iter()
                    .map(move |atom_j| distance(&atom_i.position, &atom_j.position))
            })
            .collect()
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_nucl_repulsion_h2() {
        // Create a simple geometry for the H2 molecule
        let atom1 = Atom::new(Element::H, point![0.0, 0.0, 0.0]);
        let atom2 = Atom::new(Element::H, point![0.0, 0.0, 1.40]);

        let geometry = Geometry::new("Hydrogen molecule (H2)".to_string(), vec![atom1, atom2]);

        // Calculate nucleus-nucleus repulsion for H2
        let e_nuc_nuc = geometry.nucl_repulsion().unwrap();

        // Expected value for H2 at this distance
        // The distance in Bohr is ~1.40 Bohr (0.74 Angstrom)
        let expected_e_nuc_nuc = 1.0 / 1.40; // Z_H * Z_H / R_HH

        // Check that the calculated energy is close to the expected value
        assert!(
            (e_nuc_nuc - expected_e_nuc_nuc).abs() < 1e-6,
            "Incorrect nuclear repulsion energy for H2: expected {expected_e_nuc_nuc} found {e_nuc_nuc}"
        );
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn nuclear_repulsion_rejects_coincident_atoms() {
        let geometry = Geometry::new(
            "Coincident atoms".to_string(),
            vec![
                Atom::new(Element::H, point![0.0, 0.0, 0.0]),
                Atom::new(Element::He, point![0.0, 0.0, 0.0]),
            ],
        );

        assert!(matches!(
            geometry.nucl_repulsion(),
            Err(NuclearRepulsionError::CoincidentAtoms)
        ));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_nucl_repulsion_h3() {
        // Create a geometry for a hypothetical linear H3 system
        let atom1 = Atom::new(Element::H, point![0.0, 0.0, -1.0]);
        let atom2 = Atom::new(Element::H, point![0.0, 0.0, 0.0]);
        let atom3 = Atom::new(Element::H, point![0.0, 0.0, 1.0]);

        let geometry = Geometry::new(
            "Hydrogen molecule (H3)".to_string(),
            vec![atom1, atom2, atom3],
        );

        // Calculate nucleus-nucleus repulsion for H3
        let e_nuc_nuc = geometry.nucl_repulsion().unwrap();

        // The distances are all 1 Bohr here
        let expected_e_nuc_nuc = (1.0 / 1.0) + (1.0 / 2.0) + (1.0 / 1.0);

        // Check that the calculated energy is close to the expected value
        assert!(
            (e_nuc_nuc - expected_e_nuc_nuc).abs() < 1e-6,
            "Incorrect nuclear repulsion energy for H3: expected {expected_e_nuc_nuc} found {e_nuc_nuc}"
        );
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_nucl_repulsion_he_h2() {
        // Create a geometry for a system with one He atom and H2
        let helium = Atom::new(Element::He, point![0.0, 0.0, -2.0]);
        let atom_h1 = Atom::new(Element::H, point![0.0, 0.0, 0.0]);
        let atom_h2 = Atom::new(Element::H, point![0.0, 0.0, 1.0]);

        let geometry = Geometry::new(
            "Helium and Hydrogen molecule".to_string(),
            vec![helium, atom_h1, atom_h2],
        );

        // Calculate nucleus-nucleus repulsion
        let e_nuc_nuc = geometry.nucl_repulsion().unwrap();

        // The distances are He-H1 = 2 Bohr, He-H2 = 3 Bohr, H1-H2 = 1 Bohr
        let expected_e_nuc_nuc = (2.0 * 1.0 / 2.0) + (2.0 * 1.0 / 3.0) + (1.0 * 1.0 / 1.0);

        // Check that the calculated energy is close to the expected value
        assert!(
            (e_nuc_nuc - expected_e_nuc_nuc).abs() < 1e-6,
            "Incorrect nuclear repulsion energy for He-H2: expected {expected_e_nuc_nuc} found {e_nuc_nuc}"
        );
    }
}
