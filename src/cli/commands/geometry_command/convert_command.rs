use std::{
    fs,
    io::{self, Read},
};

use clap::{Args, ValueEnum};
use miette::{miette, IntoDiagnostic};
use rustiq_core::molecules::{geometry_frame, Geometry, ZMatrix};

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
                let output = ZMatrix::try_from(&geometry).into_diagnostic()?;
                self.paths.write_output(|writer| write!(writer, "{output}"))
            }
            _ => Err(miette!("input and output formats must differ")),
        }
    }
}
