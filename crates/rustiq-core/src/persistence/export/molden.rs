use std::io::{self, BufWriter, Write};

use mendeleev::Element;

use super::ExportError;
use crate::basis::gaussian::basis::generate_angular_components;
use crate::persistence::{
    CalculationContext, ConvergedHf, HfOrbitalChannel, HfOrbitals, ResolvedAo,
};

pub(super) struct MoldenBasis {
    atoms: Vec<(u32, [f64; 3])>,
    shells: Vec<Vec<Shell>>,
    ao_order: Vec<usize>,
    spherical_d: bool,
}

struct Shell {
    label: char,
    primitives: Vec<(f64, f64)>,
}

impl MoldenBasis {
    pub(super) fn from_context(
        context: &CalculationContext,
        allow_spherical_h: bool,
    ) -> Result<Self, ExportError> {
        let atoms: Vec<_> = context.atoms().collect();
        let mut aos = context.basis().enumerate().peekable();
        let mut shells = Vec::with_capacity(atoms.len());
        let mut ao_order = Vec::with_capacity(aos.len());
        let mut spherical_d = None;
        for (index, &(_, position)) in atoms.iter().enumerate() {
            let mut atom_shells = Vec::new();
            while let Some(&(offset, ao)) = aos.peek() {
                if !same_center(ao.center(), position) {
                    break;
                }
                let angular = ao
                    .components()
                    .next()
                    .ok_or_else(|| {
                        ExportError::UnsupportedBasis(format!(
                            "AO {} has no Cartesian components",
                            offset + 1
                        ))
                    })?
                    .angular_momentum();
                let l: u32 = angular.into_iter().map(u32::from).sum();
                // In a real spherical d shell, RustiQ's first AO is xy (m = -2).
                // In a Cartesian d shell, the first AO is zz.
                let spherical =
                    (l == 2 && angular == [1, 1, 0]) || (l >= 3 && ao.components().len() > 1);
                if l == 5 && spherical && !allow_spherical_h {
                    return Err(ExportError::UnsupportedBasis(
                        "spherical h requires the molden-extended export format".into(),
                    ));
                }
                // Some readers accept spherical h as an extension to Molden.
                let cartesian = if l == 5 && spherical {
                    &[][..]
                } else {
                    cartesian_components(l).ok_or_else(|| {
                        ExportError::UnsupportedBasis(
                            "only spherical h is supported above g".into(),
                        )
                    })?
                };
                let count = if spherical {
                    (2 * l + 1) as usize
                } else {
                    cartesian.len()
                };
                let rows = aos.by_ref().take(count).collect::<Vec<_>>();
                let shell =
                    Shell::from_rows(&rows, position, l, spherical, cartesian, &mut ao_order)
                        .ok_or_else(|| {
                            ExportError::UnsupportedBasis(format!(
                                "AOs starting at row {} do not form a Molden shell",
                                offset + 1
                            ))
                        })?;
                if l >= 2 && *spherical_d.get_or_insert(spherical) != spherical {
                    return Err(ExportError::UnsupportedBasis(
                        "mixed Cartesian and spherical representations for d and higher shells"
                            .into(),
                    ));
                }
                atom_shells.push(shell);
            }
            if atom_shells.is_empty() {
                return Err(ExportError::UnsupportedBasis(format!(
                    "could not associate basis shells with atom {}",
                    index + 1
                )));
            }
            shells.push(atom_shells);
        }
        if aos.next().is_some() {
            return Err(ExportError::UnsupportedBasis(
                "the stored basis contains AOs outside the ordered atomic shells".into(),
            ));
        }
        Ok(Self {
            atoms,
            shells,
            ao_order,
            spherical_d: spherical_d.unwrap_or(false),
        })
    }

    pub(super) fn write(&self, hf: &ConvergedHf, output: impl Write) -> io::Result<()> {
        let mut output = BufWriter::new(output);
        writeln!(output, "[Molden Format]\n[Atoms] AU")?;
        for (index, &(number, [x, y, z])) in self.atoms.iter().enumerate() {
            let element = Element::list()
                .get(number.saturating_sub(1) as usize)
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "invalid atomic number")
                })?;
            writeln!(
                output,
                "{} {} {number} {x:.16e} {y:.16e} {z:.16e}",
                element.symbol(),
                index + 1
            )?;
        }

        writeln!(output, "[GTO]")?;
        for (index, atom_shells) in self.shells.iter().enumerate() {
            writeln!(output, "{} 0", index + 1)?;
            for shell in atom_shells {
                writeln!(output, " {} {} 1.00", shell.label, shell.primitives.len())?;
                for &(exponent, coefficient) in &shell.primitives {
                    writeln!(output, "  {exponent:.16e} {coefficient:.16e}")?;
                }
            }
            writeln!(output)?;
        }
        if self.spherical_d {
            writeln!(output, "[5D]\n[7F]\n[9G]")?;
        }
        writeln!(output, "[MO]")?;
        match hf.orbitals() {
            HfOrbitals::Rhf(rhf) => {
                self.write_channel(&rhf.shared, "Alpha", rhf.shared.occupied(), &mut output)?;
            }
            HfOrbitals::Rohf(rohf) => {
                self.write_channel(&rohf.shared, "Alpha", rohf.beta_occupied, &mut output)?;
            }
            HfOrbitals::Uhf(uhf) => {
                self.write_channel(uhf.channels.alpha(), "Alpha", 0, &mut output)?;
                self.write_channel(uhf.channels.beta(), "Beta", 0, &mut output)?;
            }
        }
        output.flush()
    }

    fn write_channel(
        &self,
        channel: &HfOrbitalChannel,
        spin: &str,
        doubly_occupied: u64,
        mut output: impl Write,
    ) -> io::Result<()> {
        let columns = channel.coefficients().chunks_exact(self.ao_order.len());
        for (index, (&energy, coefficients)) in channel.energies().iter().zip(columns).enumerate() {
            let occupation = if (index as u64) < channel.occupied() {
                1 + u8::from((index as u64) < doubly_occupied)
            } else {
                0
            };
            writeln!(
                output,
                " Sym= A\n Ene= {energy:.16e}\n Spin= {spin}\n Occup= {occupation}"
            )?;
            for (row, &source) in self.ao_order.iter().enumerate() {
                writeln!(output, " {} {:.16e}", row + 1, coefficients[source])?;
            }
        }
        Ok(())
    }
}

type Angular = [u8; 3];
type Component = (Angular, f64);

impl Shell {
    fn from_rows(
        rows: &[(usize, ResolvedAo<'_>)],
        position: [f64; 3],
        l: u32,
        spherical: bool,
        cartesian: &[Angular],
        ao_order: &mut Vec<usize>,
    ) -> Option<Self> {
        // Molden's real d functions are ordered m = 0, +1, -1, +2, -2.
        // Factors here multiply individually normalized Cartesian primitives.
        let root = 3.0_f64.sqrt() / 2.0;
        let spherical_d: &[&[Component]] = &[
            &[([2, 0, 0], -0.5), ([0, 2, 0], -0.5), ([0, 0, 2], 1.0)],
            &[([1, 0, 1], 1.0)],
            &[([0, 1, 1], 1.0)],
            &[([2, 0, 0], root), ([0, 2, 0], -root)],
            &[([1, 1, 0], 1.0)],
        ];
        let cartesian: Vec<[Component; 1]> = cartesian.iter().map(|&ang| [(ang, 1.0)]).collect();
        let higher_spherical = if spherical && l > 2 {
            let generated = generate_angular_components(u8::try_from(l).ok()?, true);
            let center = l as usize;
            let order =
                std::iter::once(center).chain((1..=center).flat_map(|m| [center + m, center - m]));
            order
                .map(|index| {
                    generated[index]
                        .iter()
                        .map(|(angular, factor)| ([angular.x, angular.y, angular.z], *factor))
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let patterns: Vec<&[Component]> = if spherical && l == 2 {
            spherical_d.to_vec()
        } else if spherical {
            higher_spherical.iter().map(Vec::as_slice).collect()
        } else {
            cartesian.iter().map(<[Component; 1]>::as_slice).collect()
        };
        if rows.len() != patterns.len()
            || rows
                .iter()
                .any(|(_, ao)| !same_center(ao.center(), position))
        {
            return None;
        }

        let mut primitives = None;
        for pattern in patterns {
            let (row, ao) = rows.iter().find(|(_, ao)| {
                ao.components().len() == pattern.len()
                    && ao
                        .components()
                        .zip(pattern)
                        .all(|(component, &(angular, _))| component.angular_momentum() == angular)
            })?;
            // The first Molden AO contains a component with unit factor.
            let radial = match &mut primitives {
                Some(radial) => radial,
                None => primitives.insert(
                    ao.components()
                        .last()?
                        .normalized_primitives()
                        .map(|(exponent, coefficient)| {
                            (exponent, coefficient / pattern[pattern.len() - 1].1)
                        })
                        .collect::<Vec<_>>(),
                ),
            };
            if !ao
                .components()
                .zip(pattern)
                .all(|(component, &(_, factor))| {
                    let actual = component.normalized_primitives();
                    actual.len() == radial.len()
                        && actual.zip(radial.iter()).all(
                            |((exponent, coefficient), &(expected_exponent, expected))| {
                                let expected = expected * factor;
                                exponent.to_bits() == expected_exponent.to_bits()
                                    && coefficient.is_finite()
                                    && (coefficient - expected).abs()
                                        <= 1e-12 * coefficient.abs().max(expected.abs())
                            },
                        )
                })
            {
                return None;
            }
            ao_order.push(*row);
        }
        Some(Self {
            label: *['s', 'p', 'd', 'f', 'g', 'h'].get(l as usize)?,
            primitives: primitives?,
        })
    }
}

fn same_center(a: [f64; 3], b: [f64; 3]) -> bool {
    // Positions are copied from the atoms when the basis is constructed.
    a.map(f64::to_bits) == b.map(f64::to_bits)
}

fn cartesian_components(l: u32) -> Option<&'static [Angular]> {
    // Molden coefficient order for normalized Cartesian primitives.
    Some(match l {
        0 => &[[0, 0, 0]],
        1 => &[[1, 0, 0], [0, 1, 0], [0, 0, 1]],
        2 => &[
            [2, 0, 0],
            [0, 2, 0],
            [0, 0, 2],
            [1, 1, 0],
            [1, 0, 1],
            [0, 1, 1],
        ],
        3 => &[
            [3, 0, 0],
            [0, 3, 0],
            [0, 0, 3],
            [1, 2, 0],
            [2, 1, 0],
            [2, 0, 1],
            [1, 0, 2],
            [0, 1, 2],
            [0, 2, 1],
            [1, 1, 1],
        ],
        4 => &[
            [4, 0, 0],
            [0, 4, 0],
            [0, 0, 4],
            [3, 1, 0],
            [3, 0, 1],
            [1, 3, 0],
            [0, 3, 1],
            [1, 0, 3],
            [0, 1, 3],
            [2, 2, 0],
            [2, 0, 2],
            [0, 2, 2],
            [2, 1, 1],
            [1, 2, 1],
            [1, 1, 2],
        ],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        basis::BasisFile, calculation::CalculationBuilder, molecules::Geometry,
        persistence::RustiQData,
    };
    use serde_json::json;

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn accepts_spherical_f_g_and_h_shells() {
        let source = include_bytes!("../../../tests/data/sto-3g.json");
        for l in [3_u8, 4, 5] {
            let mut basis: serde_json::Value = serde_json::from_slice(source).unwrap();
            basis["elements"]["1"]["electron_shells"] = json!([{
                "function_type": "gto_spherical", "region": "",
                "angular_momentum": [l], "exponents": ["0.7"],
                "coefficients": [["1.0"]]
            }]);
            let basis: BasisFile = serde_json::from_value(basis).unwrap();
            let geometry = Geometry::from_source("h2.xyz", "2\nH2\nH 0 0 0\nH 0 0 1.4\n").unwrap();
            let prepared = CalculationBuilder::new(&geometry, &basis)
                .prepare()
                .unwrap();
            let data = RustiQData::from_calculation(&prepared).unwrap();
            if l == 5 {
                assert!(matches!(
                    MoldenBasis::from_context(data.calculation().unwrap(), false),
                    Err(ExportError::UnsupportedBasis(message)) if message.contains("molden-extended")
                ));
            } else {
                assert!(MoldenBasis::from_context(data.calculation().unwrap(), false).is_ok());
            }
            let exported = MoldenBasis::from_context(data.calculation().unwrap(), true).unwrap();
            let center = usize::from(l);
            let expected: Vec<_> = std::iter::once(center)
                .chain((1..=center).flat_map(|m| [center + m, center - m]))
                .collect();
            assert_eq!(&exported.ao_order[..expected.len()], expected);
            assert_eq!(
                exported.shells[0][0].label,
                ['s', 'p', 'd', 'f', 'g', 'h'][center]
            );
            if l == 5 {
                // PySCF 2.14 GTOval_sph, one normalized h primitive, alpha=0.7,
                // at (0.28, -0.35, 0.93) bohr, in m=-5..5 order.
                let reference = [
                    0.001_363_366_368_994_631_7,
                    0.003_937_095_506_804_234,
                    -0.015_296_196_212_969_897,
                    -0.078_805_370_273_756_31,
                    -0.073_686_384_096_233_17,
                    -0.004_626_058_581_246_65,
                    0.058_949_107_276_986_54,
                    -0.017_731_208_311_595_158,
                    -0.031_390_454_837_051_246,
                    -0.008_306_177_881_716_163,
                    -0.000_322_262_064_881_213_7,
                ];
                let aos: Vec<_> = data.calculation().unwrap().basis().collect();
                let point = [0.28_f64, -0.35, 0.93];
                let radius_squared: f64 = point.iter().map(|x| x * x).sum();
                for &row in &exported.ao_order[..expected.len()] {
                    let value: f64 = aos[row]
                        .components()
                        .map(|component| {
                            let angular = component.angular_momentum();
                            let polynomial: f64 = point
                                .iter()
                                .zip(angular)
                                .map(|(x, n)| x.powi(i32::from(n)))
                                .product();
                            component
                                .primitives()
                                .map(|(exponent, coefficient)| {
                                    polynomial * coefficient * (-exponent * radius_squared).exp()
                                })
                                .sum::<f64>()
                        })
                        .sum();
                    assert!(
                        (value - reference[row]).abs() < 1e-12,
                        "row {row}: {value} vs {}",
                        reference[row]
                    );
                }
            }
        }
    }
    #[test]
    fn rejects_cartesian_h_and_higher_shells() {
        let source = include_bytes!("../../../tests/data/sto-3g.json");
        for (l, function_type) in [(5, "gto_cartesian"), (6, "gto_spherical")] {
            let mut basis: serde_json::Value = serde_json::from_slice(source).unwrap();
            basis["elements"]["1"]["electron_shells"] = json!([{
                "function_type": function_type, "region": "",
                "angular_momentum": [l], "exponents": ["0.7"],
                "coefficients": [["1.0"]]
            }]);
            let basis: BasisFile = serde_json::from_value(basis).unwrap();
            let geometry = Geometry::from_source("h2.xyz", "2\nH2\nH 0 0 0\nH 0 0 1.4\n").unwrap();
            let prepared = CalculationBuilder::new(&geometry, &basis)
                .prepare()
                .unwrap();
            let data = RustiQData::from_calculation(&prepared).unwrap();
            assert!(
                matches!(MoldenBasis::from_context(data.calculation().unwrap(), true),
                Err(ExportError::UnsupportedBasis(message)) if message == "only spherical h is supported above g")
            );
        }
    }
}
