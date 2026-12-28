use std::{
    fs,
    io::{self, Read},
};

use clap::{Args, ValueEnum};
use miette::{miette, IntoDiagnostic};
use rustiq_core::molecules::{geometry_frame, Geometry, ZMatrix, ZMatrixAtom};

use super::{center::CenterType, rotation::rotation_args::RotationAxis, TransformArgs};
use crate::cli::commands::{CommandResult, Runnable};

/// Convert between XYZ and a numeric Z-matrix.
#[derive(Debug, Args)]
pub struct ConvertCommand {
    /// Input geometry format.
    #[arg(long, value_enum)]
    from: Format,
    /// Output geometry format.
    #[arg(long, value_enum)]
    to: Format,
    /// Reconstruction Z direction: x, y, z, or a comma-separated vector (default: z).
    #[arg(long, allow_hyphen_values = true)]
    z_axis: Option<RotationAxis>,
    /// Place the selected center at X Y Z in the output coordinate units.
    #[arg(long, num_args = 3, allow_hyphen_values = true, value_names = ["X", "Y", "Z"])]
    center: Option<Vec<f64>>,
    /// Center to position (default: geometry).
    #[arg(long, requires = "center", value_enum)]
    center_type: Option<CenterType>,
    #[command(flatten)]
    paths: TransformArgs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Format {
    Xyz,
    ZMatrix,
}

impl Runnable for ConvertCommand {
    fn run(&self) -> CommandResult {
        let source = if let Some(path) = &self.paths.input {
            fs::read_to_string(path).into_diagnostic()?
        } else {
            let mut source = String::new();
            io::stdin().read_to_string(&mut source).into_diagnostic()?;
            source
        };
        match (self.from, self.to) {
            (Format::ZMatrix, Format::Xyz) => {
                let z = self.z_axis.map_or_else(nalgebra::Vector3::z, |axis| **axis);
                let secondary = if z.x.abs() > 0.9 {
                    nalgebra::Vector3::y()
                } else {
                    nalgebra::Vector3::x()
                };
                let frame =
                    geometry_frame(nalgebra::Point3::origin(), z, secondary).into_diagnostic()?;
                let mut geometry = ZMatrix::from_source(
                    self.paths
                        .input
                        .as_ref()
                        .map_or_else(|| "<stdin>".into(), |p| p.display().to_string()),
                    &source,
                )?
                .into_cartesian_with_frame(&frame)
                .into_diagnostic()?;
                if let Some(center) = &self.center {
                    if !center.iter().all(|v| v.is_finite()) {
                        return Err(miette!("center coordinates must be finite"));
                    }
                    let target = nalgebra::Point3::new(center[0], center[1], center[2]);
                    let current = match self.center_type.as_ref().unwrap_or(&CenterType::Geometry) {
                        CenterType::Geometry => geometry.center(),
                        CenterType::Mass => geometry.mass_center(),
                        CenterType::Charge => geometry.charge_center(),
                    };
                    geometry.translate(nalgebra::Translation3::from(target - current));
                }
                self.paths.write_geometry(geometry)
            }
            (Format::Xyz, Format::ZMatrix) => {
                if self.z_axis.is_some() || self.center.is_some() {
                    return Err(miette!(
                        "--z-axis and --center apply only to Z-matrix to XYZ conversion"
                    ));
                }
                let geometry = Geometry::from_source(
                    self.paths
                        .input
                        .as_ref()
                        .map_or_else(|| "<stdin>".into(), |p| p.display().to_string()),
                    &source,
                )?;
                let output = geometry_to_z_matrix(&geometry)?;
                self.paths.write_output(|writer| write!(writer, "{output}"))
            }
            _ => Err(miette!("input and output formats must differ")),
        }
    }
}

// References are selected deterministically from previous atoms. The core
// reconstruction defines the signed dihedral in the same right-handed basis.
fn geometry_to_z_matrix(geometry: &Geometry) -> miette::Result<ZMatrix> {
    if geometry.atoms.is_empty() {
        return Err(miette!("geometry contains no atoms"));
    }
    let mut atoms = Vec::with_capacity(geometry.atoms.len());
    for (i, atom) in geometry.atoms.iter().enumerate() {
        if !atom.position.coords.iter().all(|v| v.is_finite()) {
            return Err(miette!("non-finite coordinates at atom {}", i + 1));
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
                return Err(miette!(
                    "coincident or invalid bond reference at atom {}",
                    i + 1
                ));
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
                    .ok_or_else(|| miette!("degenerate angle reference at atom {}", i + 1))?;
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
                        .ok_or_else(|| miette!("collinear reference plane at atom {}", i + 1))?;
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
    Ok(ZMatrix::new(String::new(), atoms))
}
