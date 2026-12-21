// basis.rs
#![allow(
    non_snake_case,
    reason = "Symbols follow established matrix and Gaussian integral notation"
)]

#[cfg(test)]
use mendeleev::Element;
use nalgebra::{DMatrix, Point3, Vector3};
use std::f64::consts::PI;

use super::contraction::Contraction;
use super::shell::Shell;
use rayon::prelude::*;
use thiserror::Error;

use crate::basis::basis_file::BasisFile;
use crate::basis::function_type::FunctionType;
use crate::molecules::Geometry;

type AngularExpansion = Vec<Vec<(Vector3<u8>, f64)>>;

#[cfg(test)]
#[path = "harmonics_regression.rs"]
mod harmonics_regression;

const MAX_HARMONIC_ORDER: usize = 2 * super::MAX_SPHERICAL_ANGULAR_MOMENTUM as usize;

#[allow(
    clippy::cast_precision_loss,
    reason = "Orders are bounded by twice the supported angular momentum"
)]
const fn harmonic_factorials() -> [f64; MAX_HARMONIC_ORDER + 1] {
    let mut values = [1.0; MAX_HARMONIC_ORDER + 1];
    let mut n = 1;
    while n <= MAX_HARMONIC_ORDER {
        values[n] = values[n - 1] * n as f64;
        n += 1;
    }
    values
}

#[allow(
    clippy::cast_precision_loss,
    reason = "Orders are bounded by twice the supported angular momentum"
)]
const fn harmonic_moments() -> [f64; MAX_HARMONIC_ORDER + 1] {
    let mut values = [0.0; MAX_HARMONIC_ORDER + 1];
    // sqrt(pi / 2), rounded to the same f64 as the runtime expression.
    values[0] = 1.253_314_137_315_500_1;
    let mut n = 2;
    while n <= MAX_HARMONIC_ORDER {
        values[n] = values[n - 2] * ((n - 1) as f64 / 4.0);
        n += 2;
    }
    values
}

const HARMONIC_FACTORIALS: [f64; MAX_HARMONIC_ORDER + 1] = harmonic_factorials();
const HARMONIC_MOMENTS: [f64; MAX_HARMONIC_ORDER + 1] = harmonic_moments();

/// Structure representing a contracted Cartesian Gaussian basis set.
///
/// A primitive centered at $\mathbf A$ has the form
/// $$
/// \chi_{lmn}(\mathbf r) =
/// N (x-A_x)^l(y-A_y)^m(z-A_z)^n
/// \exp\!\left[-\alpha\lVert\mathbf r-\mathbf A\rVert^2\right],
/// $$
/// and a contracted function is a linear combination of primitives sharing the
/// center and Cartesian angular momentum. Normalization is applied when the
/// basis is constructed.
#[derive(PartialEq, Debug)]
pub struct Basis {
    pub(crate) shells: Vec<Shell>,    // Collection of Gaussian shells
    pub(crate) shell_ids: Vec<usize>, // Shell indices associated with each basis function
    pub(crate) angular_momenta: Vec<Vector3<u8>>, // Angular momenta of the basis functions
    pub(crate) angular_components: Vec<Vec<(Vector3<u8>, f64)>>,
    pub(crate) normalized_components: Vec<Vec<NormalizedComponent>>,
}

/// An error raised before any basis functions are constructed.
#[derive(Debug, Error, PartialEq)]
#[non_exhaustive]
pub enum BasisError {
    #[error(
        "basis data for element Z={atomic_number} contains an ECP ({ecp_electrons} core electrons, {potential_count} potentials), but RustiQ does not support ECPs"
    )]
    UnsupportedEcp {
        atomic_number: u32,
        ecp_electrons: usize,
        potential_count: usize,
    },
    #[error(
        "electron shell {shell_index} for element Z={atomic_number} uses unsupported function type {function_type:?}"
    )]
    UnsupportedFunctionType {
        atomic_number: u32,
        shell_index: usize,
        function_type: FunctionType,
    },
    #[error("electron shell {shell_index} for element Z={atomic_number} has no angular momenta")]
    EmptyAngularMomenta {
        atomic_number: u32,
        shell_index: usize,
    },
    #[error("electron shell {shell_index} for element Z={atomic_number} has no exponents")]
    EmptyExponents {
        atomic_number: u32,
        shell_index: usize,
    },
    #[error(
        "electron shell {shell_index} for element Z={atomic_number} has {angular_momenta} angular momenta but {coefficient_groups} coefficient groups"
    )]
    ContractionCountMismatch {
        atomic_number: u32,
        shell_index: usize,
        angular_momenta: usize,
        coefficient_groups: usize,
    },
    #[error(
        "coefficient group {coefficient_group} in electron shell {shell_index} for element Z={atomic_number} has length {coefficients}, expected {exponents}"
    )]
    PrimitiveCountMismatch {
        atomic_number: u32,
        shell_index: usize,
        coefficient_group: usize,
        exponents: usize,
        coefficients: usize,
    },
    #[error(
        "electron shell {shell_index} for element Z={atomic_number} contains an invalid exponent at index {exponent_index}: {value} (expected a finite positive number)"
    )]
    InvalidExponent {
        atomic_number: u32,
        shell_index: usize,
        exponent_index: usize,
        value: f64,
    },
    #[error(
        "coefficient group {coefficient_group} in electron shell {shell_index} for element Z={atomic_number} contains a non-finite coefficient at index {coefficient_index}: {value}"
    )]
    InvalidCoefficient {
        atomic_number: u32,
        shell_index: usize,
        coefficient_group: usize,
        coefficient_index: usize,
        value: f64,
    },
    #[error(
        "coefficient group {coefficient_group} in electron shell {shell_index} for element Z={atomic_number} is identically zero"
    )]
    ZeroContraction {
        atomic_number: u32,
        shell_index: usize,
        coefficient_group: usize,
    },
    #[error(
        "coefficient group {coefficient_group} in electron shell {shell_index} for element Z={atomic_number} cannot be normalized reliably (zero, non-finite, or ill-conditioned norm)"
    )]
    InvalidContractionNorm {
        atomic_number: u32,
        shell_index: usize,
        coefficient_group: usize,
    },
    #[error(
        "primitive {exponent_index} in coefficient group {coefficient_group}, electron shell {shell_index} for element Z={atomic_number} has an unrepresentable normalized coefficient"
    )]
    InvalidPrimitiveNormalization {
        atomic_number: u32,
        shell_index: usize,
        coefficient_group: usize,
        exponent_index: usize,
    },
    #[error(
        "electron shell {shell_index} for element Z={atomic_number} uses unsupported angular momentum l={angular_momentum} for {function_type:?}"
    )]
    UnsupportedAngularMomentum {
        atomic_number: u32,
        shell_index: usize,
        angular_momentum: u8,
        function_type: FunctionType,
    },
    #[error(
        "basis file has no electron shells for element Z={atomic_number} required by the molecule"
    )]
    MissingElement { atomic_number: u32 },
}

#[derive(Clone, PartialEq, Debug)]
pub struct NormalizedComponent {
    pub angular_momentum: Vector3<u8>,
    pub primitives: Vec<NormalizedPrimitive>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct NormalizedPrimitive {
    pub exponent: f64,
    pub coefficient: f64,
}

impl Basis {
    /// Rebuilds the resolved AO basis stored in portable calculation context.
    /// Its normalized primitive coefficients are copied verbatim. Resolved AO
    /// snapshots retain effective components, not the original shell grouping;
    /// integral evaluation only needs the centers alongside those components.
    pub(crate) fn from_calculation_context(
        context: &crate::persistence::CalculationContext,
    ) -> Self {
        let mut shells = Vec::new();
        let mut shell_ids = Vec::new();
        let mut angular_momenta = Vec::new();
        let mut angular_components = Vec::new();
        let mut normalized_components = Vec::new();

        for ao in context.basis() {
            let mut components = ao.components();
            let first = components
                .next()
                .expect("validated portable AO has at least one component");
            let shell_id = shells.len();
            let center = ao.center();
            shells.push(Shell {
                alpha: nalgebra::DVector::zeros(0),
                contr: Vec::new(),
                origin: Point3::new(center[0], center[1], center[2]),
                max_ln_coeff: nalgebra::DVector::zeros(0),
            });
            shell_ids.push(shell_id);
            let first_angular_momentum = first.angular_momentum();
            angular_momenta.push(Vector3::new(
                first_angular_momentum[0],
                first_angular_momentum[1],
                first_angular_momentum[2],
            ));
            let component_count = 1 + components.len();
            let mut ao_angular_components = Vec::with_capacity(component_count);
            let mut ao_normalized_components = Vec::with_capacity(component_count);
            for component in std::iter::once(first).chain(components) {
                let angular_momentum = component.angular_momentum();
                let angular_momentum = Vector3::new(
                    angular_momentum[0],
                    angular_momentum[1],
                    angular_momentum[2],
                );
                ao_angular_components.push((angular_momentum, 1.0));
                ao_normalized_components.push(NormalizedComponent {
                    angular_momentum,
                    primitives: component
                        .primitives()
                        .map(|(exponent, coefficient)| NormalizedPrimitive {
                            exponent,
                            coefficient,
                        })
                        .collect(),
                });
            }
            angular_components.push(ao_angular_components);
            normalized_components.push(ao_normalized_components);
        }

        Self {
            shells,
            shell_ids,
            angular_momenta,
            angular_components,
            normalized_components,
        }
    }

    pub(crate) fn new(shells: Vec<Shell>) -> Self {
        Self::new_with_expansions(shells, &mut std::array::from_fn(|_| None))
    }

    fn new_with_expansions(shells: Vec<Shell>, expansions: &mut ExpansionCache) -> Self {
        let mut shell_ids = Vec::new();
        let mut angular_momenta = Vec::new();
        let mut angular_components = Vec::new();
        // Shells of the same kind share the angular expansion, independently
        // of their centers, exponents, and contraction coefficients.

        for (shell_index, shell) in shells.iter().enumerate() {
            for contraction in &shell.contr {
                let l = contraction.l;

                let components = angular_expansion(l, contraction.pure, expansions);
                for components in components {
                    shell_ids.push(shell_index);
                    angular_momenta.push(components[0].0);
                    angular_components.push(components);
                }
            }
        }

        let normalized_components =
            build_normalized_components(&shells, &shell_ids, &angular_components);

        Self {
            shells,
            shell_ids,
            angular_momenta,
            angular_components,
            normalized_components,
        }
    }

    /// Validates and loads a basis, without constructing anything on invalid input.
    ///
    /// # Errors
    ///
    /// Returns an error if element data is missing, shell data is invalid, or a basis
    /// representation is unsupported.
    pub fn try_load(basis_file: &BasisFile, mol: &Geometry) -> Result<Self, BasisError> {
        Self::validate(basis_file, mol)?;
        let mut shells = Vec::new();
        let mut expansions: ExpansionCache = std::array::from_fn(|_| None);
        for atom in &mol.atoms {
            let element = &atom.element;
            let position = atom.position;

            if let Some(electron_shells) = basis_file
                .elements
                .get(&element.atomic_number())
                .map(|e| &e.electron_shells)
            {
                for (shell_index, shell) in electron_shells.iter().enumerate() {
                    let alpha = &shell.exponents;
                    let coeffs_list = &shell.coefficients;
                    let angular_momenta = &shell.angular_momentum;

                    let repeated_angular_momentum = if angular_momenta.len() == 1 {
                        Some(&angular_momenta[0])
                    } else if angular_momenta.len() == coeffs_list.len() {
                        None
                    } else {
                        // Guaranteed unreachable by validate().
                        unreachable!("validated contraction dimensions");
                    };

                    for (coefficient_group, coeffs_group) in coeffs_list.iter().enumerate() {
                        let l = repeated_angular_momentum
                            .unwrap_or_else(|| &angular_momenta[coefficient_group]);
                        // coeffs_group is a Vec<f64> (a coefficient group)
                        let contraction = Contraction::new(
                            *l,
                            shell.function_type == FunctionType::GtoSpherical,
                            coeffs_group.clone(), // Use the full coefficient group here
                        );

                        // Add the shell
                        let shell = Shell::try_new(alpha.clone(), vec![contraction], position)
                            .map_err(|_| BasisError::InvalidContractionNorm {
                                atomic_number: element.atomic_number(),
                                shell_index,
                                coefficient_group,
                            })?;
                        validate_normalized_primitives(
                            &shell,
                            element.atomic_number(),
                            shell_index,
                            coefficient_group,
                            &mut expansions,
                        )?;
                        shells.push(shell);
                    }
                }
            }
        }
        Ok(Self::new_with_expansions(shells, &mut expansions))
    }

    #[allow(
        clippy::too_many_lines,
        reason = "Keep the complete shell validation and its typed diagnostics together"
    )]
    fn validate(basis_file: &BasisFile, mol: &Geometry) -> Result<(), BasisError> {
        // File-wide function types also describe elements absent from the molecule.
        // Validate the actual shells of the requested elements below.
        for atom in &mol.atoms {
            let atomic_number = atom.element.atomic_number();
            let Some(element) = basis_file.elements.get(&atomic_number) else {
                return Err(BasisError::MissingElement { atomic_number });
            };
            if element.electron_shells.is_empty() {
                return Err(BasisError::MissingElement { atomic_number });
            }
            if element.ecp_electrons != 0 || !element.ecp_potentials.is_empty() {
                return Err(BasisError::UnsupportedEcp {
                    atomic_number,
                    ecp_electrons: element.ecp_electrons,
                    potential_count: element.ecp_potentials.len(),
                });
            }
            for (shell_index, shell) in element.electron_shells.iter().enumerate() {
                if !matches!(
                    shell.function_type,
                    FunctionType::Gto | FunctionType::GtoCartesian | FunctionType::GtoSpherical
                ) {
                    return Err(BasisError::UnsupportedFunctionType {
                        atomic_number,
                        shell_index,
                        function_type: shell.function_type,
                    });
                }
                if shell.angular_momentum.is_empty() {
                    return Err(BasisError::EmptyAngularMomenta {
                        atomic_number,
                        shell_index,
                    });
                }
                if shell.exponents.is_empty() {
                    return Err(BasisError::EmptyExponents {
                        atomic_number,
                        shell_index,
                    });
                }
                let counts_match = shell.angular_momentum.len() == shell.coefficients.len()
                    || (shell.angular_momentum.len() == 1 && !shell.coefficients.is_empty());
                if !counts_match {
                    return Err(BasisError::ContractionCountMismatch {
                        atomic_number,
                        shell_index,
                        angular_momenta: shell.angular_momentum.len(),
                        coefficient_groups: shell.coefficients.len(),
                    });
                }
                for (exponent_index, &value) in shell.exponents.iter().enumerate() {
                    if !value.is_finite() || value <= 0.0 {
                        return Err(BasisError::InvalidExponent {
                            atomic_number,
                            shell_index,
                            exponent_index,
                            value,
                        });
                    }
                }
                for (coefficient_group, coefficients) in shell.coefficients.iter().enumerate() {
                    if coefficients.len() != shell.exponents.len() {
                        return Err(BasisError::PrimitiveCountMismatch {
                            atomic_number,
                            shell_index,
                            coefficient_group,
                            exponents: shell.exponents.len(),
                            coefficients: coefficients.len(),
                        });
                    }
                    for (coefficient_index, &value) in coefficients.iter().enumerate() {
                        if !value.is_finite() {
                            return Err(BasisError::InvalidCoefficient {
                                atomic_number,
                                shell_index,
                                coefficient_group,
                                coefficient_index,
                                value,
                            });
                        }
                    }
                    if coefficients.iter().all(|&value| value == 0.0) {
                        return Err(BasisError::ZeroContraction {
                            atomic_number,
                            shell_index,
                            coefficient_group,
                        });
                    }
                }
                for &angular_momentum in &shell.angular_momentum {
                    let supported = if shell.function_type == FunctionType::GtoSpherical {
                        angular_momentum <= super::MAX_SPHERICAL_ANGULAR_MOMENTUM
                    } else {
                        angular_momentum <= super::MAX_CARTESIAN_ANGULAR_MOMENTUM
                    };
                    if !supported {
                        return Err(BasisError::UnsupportedAngularMomentum {
                            atomic_number,
                            shell_index,
                            angular_momentum,
                            function_type: shell.function_type,
                        });
                    }
                }
            }
        }
        Ok(())
    }

    #[must_use]
    pub fn overlap_ints(&self) -> DMatrix<f64> {
        match self.overlap_ints_cancellable_checked(&crate::cancellation::NeverCancellationToken) {
            Ok(value) => value,
            Err(never) => match never {},
        }
    }

    pub(crate) fn overlap_ints_cancellable(
        &self,
        token: crate::cancellation::CancellationToken<'_>,
    ) -> Result<DMatrix<f64>, crate::cancellation::Cancelled> {
        match token.kind() {
            crate::cancellation::CancellationKind::Never(never) => self
                .overlap_ints_cancellable_checked(&never)
                .map_err(Into::into),
            crate::cancellation::CancellationKind::Cancellable(token) => {
                self.overlap_ints_cancellable_checked(token)
            }
        }
    }

    pub(crate) fn overlap_ints_cancellable_checked<T: crate::cancellation::CancellationCheck>(
        &self,
        token: &T,
    ) -> Result<DMatrix<f64>, T::Error> {
        token.check()?;
        let n = self.angular_momenta.len();
        let mut result = DMatrix::<f64>::zeros(n, n);

        let values = (0..n * n)
            .into_par_iter()
            .filter_map(|index| {
                let i = index / n;
                let j = index % n;
                (j <= i).then_some((i, j))
            })
            .map(|(i, j)| {
                token.check()?;
                let shell_i = &self.shells[self.shell_ids[i]];
                let origin_i = shell_i.origin;
                let shell_j = &self.shells[self.shell_ids[j]];
                let origin_j = shell_j.origin;

                let mut s_ij = 0.0;

                for component_i in &self.normalized_components[i] {
                    for component_j in &self.normalized_components[j] {
                        for primitive_i in &component_i.primitives {
                            for primitive_j in &component_j.primitives {
                                let s_xyz = primitive_overlap(
                                    &component_i.angular_momentum,
                                    &component_j.angular_momentum,
                                    &origin_i,
                                    &origin_j,
                                    primitive_i.exponent,
                                    primitive_j.exponent,
                                );

                                s_ij += primitive_i.coefficient * primitive_j.coefficient * s_xyz;
                            }
                        }
                    }
                }

                Ok((i, j, s_ij))
            })
            .collect::<Result<Vec<_>, T::Error>>()?;

        for (i, j, s_ij) in values {
            result[(i, j)] = s_ij;
            if i != j {
                result[(j, i)] = s_ij;
            }
        }

        Ok(result)
    }

    #[must_use]
    pub fn kinetic_ints(&self) -> DMatrix<f64> {
        match self.kinetic_ints_cancellable_checked(&crate::cancellation::NeverCancellationToken) {
            Ok(value) => value,
            Err(never) => match never {},
        }
    }

    pub(crate) fn kinetic_ints_cancellable(
        &self,
        token: crate::cancellation::CancellationToken<'_>,
    ) -> Result<DMatrix<f64>, crate::cancellation::Cancelled> {
        match token.kind() {
            crate::cancellation::CancellationKind::Never(never) => self
                .kinetic_ints_cancellable_checked(&never)
                .map_err(Into::into),
            crate::cancellation::CancellationKind::Cancellable(token) => {
                self.kinetic_ints_cancellable_checked(token)
            }
        }
    }

    pub(crate) fn kinetic_ints_cancellable_checked<T: crate::cancellation::CancellationCheck>(
        &self,
        token: &T,
    ) -> Result<DMatrix<f64>, T::Error> {
        token.check()?;
        let n: usize = self.angular_momenta.len();
        let mut result = DMatrix::<f64>::zeros(n, n);

        let values = (0..n * n)
            .into_par_iter()
            .filter_map(|index| {
                let i = index / n;
                let j = index % n;
                (j <= i).then_some((i, j))
            })
            .map(|(i, j)| {
                token.check()?;
                let shell_i = &self.shells[self.shell_ids[i]];
                let origin_i = shell_i.origin;
                let shell_j = &self.shells[self.shell_ids[j]];
                let origin_j = shell_j.origin;

                let mut t_ij = 0.0;

                for component_i in &self.normalized_components[i] {
                    for component_j in &self.normalized_components[j] {
                        for primitive_i in &component_i.primitives {
                            for primitive_j in &component_j.primitives {
                                let t_xyz = primitive_kinetic(
                                    &component_i.angular_momentum,
                                    &component_j.angular_momentum,
                                    &origin_i,
                                    &origin_j,
                                    primitive_i.exponent,
                                    primitive_j.exponent,
                                );

                                t_ij += primitive_i.coefficient * primitive_j.coefficient * t_xyz;
                            }
                        }
                    }
                }

                Ok((i, j, t_ij))
            })
            .collect::<Result<Vec<_>, T::Error>>()?;

        for (i, j, t_ij) in values {
            result[(i, j)] = t_ij;
            if i != j {
                result[(j, i)] = t_ij;
            }
        }

        Ok(result)
    }

    /// Returns the total number of basis functions.
    #[must_use]
    pub fn nbasis(&self) -> usize {
        self.angular_momenta.len()
    }
}

type ExpansionCache =
    [Option<AngularExpansion>; super::MAX_SPHERICAL_ANGULAR_MOMENTUM as usize + 1];

fn angular_expansion(l: u8, pure: bool, cache: &mut ExpansionCache) -> AngularExpansion {
    if pure && l >= 3 && usize::from(l) < cache.len() {
        cache[usize::from(l)]
            .get_or_insert_with(|| generate_angular_components(l, true))
            .clone()
    } else {
        generate_angular_components(l, pure)
    }
}

fn validate_normalized_primitives(
    shell: &Shell,
    atomic_number: u32,
    shell_index: usize,
    coefficient_group: usize,
    expansions: &mut ExpansionCache,
) -> Result<(), BasisError> {
    for contraction in &shell.contr {
        for components in angular_expansion(contraction.l, contraction.pure, expansions) {
            for (angular, factor) in components {
                for (exponent_index, (&exponent, &coefficient)) in
                    shell.alpha.iter().zip(contraction.coeff.iter()).enumerate()
                {
                    let norm = gaussian_norm_const(
                        exponent,
                        u32::from(angular.x),
                        u32::from(angular.y),
                        u32::from(angular.z),
                    );
                    let effective = factor * coefficient * norm;
                    if !norm.is_finite()
                        || norm <= 0.0
                        || !effective.is_finite()
                        || (coefficient != 0.0 && effective == 0.0)
                    {
                        return Err(BasisError::InvalidPrimitiveNormalization {
                            atomic_number,
                            shell_index,
                            coefficient_group,
                            exponent_index,
                        });
                    }
                }
            }
        }
    }
    Ok(())
}

fn build_normalized_components(
    shells: &[Shell],
    shell_ids: &[usize],
    angular_components: &[Vec<(Vector3<u8>, f64)>],
) -> Vec<Vec<NormalizedComponent>> {
    shell_ids
        .iter()
        .zip(angular_components.iter())
        .map(|(&shell_id, components)| {
            let shell = &shells[shell_id];
            components
                .iter()
                .map(|&(angular_momentum, component_factor)| {
                    let primitives = shell
                        .contr
                        .iter()
                        .flat_map(|contraction| {
                            shell.alpha.iter().zip(contraction.coeff.iter()).map(
                                move |(&exponent, &coefficient)| {
                                    let norm = gaussian_norm_const(
                                        exponent,
                                        u32::from(angular_momentum.x),
                                        u32::from(angular_momentum.y),
                                        u32::from(angular_momentum.z),
                                    );
                                    NormalizedPrimitive {
                                        exponent,
                                        coefficient: component_factor * coefficient * norm,
                                    }
                                },
                            )
                        })
                        .collect();
                    NormalizedComponent {
                        angular_momentum,
                        primitives,
                    }
                })
                .collect()
        })
        .collect()
}

/// Generates the angular momentum combinations for a given l.
fn generate_angular_momentum_combinations_vector(l: u8) -> Vec<Vector3<u8>> {
    let mut combinations = Vec::new();
    for lx in 0..=l {
        for ly in 0..=(l - lx) {
            let lz = l - lx - ly;
            combinations.push(Vector3::new(lx, ly, lz));
        }
    }
    combinations
}

// Expand real regular solid harmonics into normalized Cartesian Gaussians.
// Negative m selects the imaginary part; positive m selects the real part.
fn generate_angular_components(l: u8, pure: bool) -> Vec<Vec<(Vector3<u8>, f64)>> {
    fn factorial(n: u8) -> f64 {
        HARMONIC_FACTORIALS[usize::from(n)]
    }
    fn moment(n: u8) -> f64 {
        HARMONIC_MOMENTS[usize::from(n)]
    }
    if !pure || l <= 1 {
        return generate_angular_momentum_combinations_vector(l)
            .into_iter()
            .map(|angular_momentum| vec![(angular_momentum, 1.0)])
            .collect();
    }
    // Preserve the exact component order and coefficients of persisted d AOs.
    if l == 2 {
        return vec![
            vec![(Vector3::new(1, 1, 0), 1.0)],
            vec![(Vector3::new(0, 1, 1), 1.0)],
            vec![
                (Vector3::new(2, 0, 0), -0.5),
                (Vector3::new(0, 2, 0), -0.5),
                (Vector3::new(0, 0, 2), 1.0),
            ],
            vec![(Vector3::new(1, 0, 1), 1.0)],
            vec![
                (Vector3::new(2, 0, 0), 3.0_f64.sqrt() / 2.0),
                (Vector3::new(0, 2, 0), -3.0_f64.sqrt() / 2.0),
            ],
        ];
    }
    let mut result = Vec::new();
    for signed_m in -i16::from(l)..=i16::from(l) {
        let m = u8::try_from(signed_m.unsigned_abs()).expect("magnetic quantum number fits in u8");
        let mut polynomial = std::collections::BTreeMap::<(u8, u8, u8), f64>::new();
        // Associated Legendre expansion times (x + i y)^m. Overall
        // phase and scale cancel during normalization; omit Condon–Shortley.
        for k in 0..=(l - m) / 2 {
            let prefactor = (-1.0_f64).powi(i32::from(k)) * factorial(2 * l - 2 * k)
                / (factorial(k) * factorial(l - k) * factorial(l - m - 2 * k));
            for y in 0..=m {
                if (signed_m < 0 && y % 2 == 0) || (signed_m >= 0 && y % 2 == 1) {
                    continue;
                }
                let phase = (-1.0_f64).powi(i32::from(y / 2));
                let binomial = factorial(m) / (factorial(y) * factorial(m - y));
                for a in 0..=k {
                    for b in 0..=k - a {
                        let c = k - a - b;
                        let coefficient = prefactor * phase * binomial * factorial(k)
                            / (factorial(a) * factorial(b) * factorial(c));
                        *polynomial
                            .entry((m - y + 2 * a, y + 2 * b, l - m - 2 * k + 2 * c))
                            .or_default() += coefficient;
                    }
                }
            }
        }
        let mut norm = 0.0;
        for (&(x, y, z), &a) in &polynomial {
            for (&(xx, yy, zz), &b) in &polynomial {
                norm += a * b * moment(x + xx) * moment(y + yy) * moment(z + zz);
            }
        }
        let norm = norm.sqrt();
        result.push(
            polynomial
                .into_iter()
                .filter(|(_, c)| *c != 0.0)
                .map(|((x, y, z), c)| {
                    (
                        Vector3::new(x, y, z),
                        c / norm
                            / gaussian_norm_const(1.0, u32::from(x), u32::from(y), u32::from(z)),
                    )
                })
                .collect(),
        );
    }
    result
}

pub fn gaussian_norm_const(alpha: f64, l: u32, m: u32, n: u32) -> f64 {
    if l == 0 && m == 0 && n == 0 {
        let scaled_exponent = 2.0 * alpha / PI;
        if scaled_exponent.is_finite() && scaled_exponent > 0.0 {
            return scaled_exponent.powf(0.75);
        }
    }

    let log_double_factorial = |power: u32| {
        (1..=power)
            .map(|index| (2.0 * f64::from(index) - 1.0).ln())
            .sum::<f64>()
    };
    let total_angular_momentum = f64::from(l) + f64::from(m) + f64::from(n);
    let log_alpha = alpha.ln();
    let log_norm = 0.75 * (log_alpha + (2.0 / PI).ln())
        + 0.5 * total_angular_momentum * (log_alpha + 4.0_f64.ln())
        - 0.5 * (log_double_factorial(l) + log_double_factorial(m) + log_double_factorial(n));

    log_norm.exp()
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "Use the same borrowed angular-momentum interface throughout the primitive integral helpers"
)]
pub(crate) fn primitive_overlap(
    l_i: &Vector3<u8>,
    l_j: &Vector3<u8>,
    origin_i: &Point3<f64>,
    origin_j: &Point3<f64>,
    exp_i: f64,
    exp_j: f64,
) -> f64 {
    let p = exp_i + exp_j;
    let displacement = origin_i - origin_j;
    (PI / p).powf(1.5)
        * hermite_coeff(l_i.x, l_j.x, 0, displacement.x, exp_i, exp_j)
        * hermite_coeff(l_i.y, l_j.y, 0, displacement.y, exp_i, exp_j)
        * hermite_coeff(l_i.z, l_j.z, 0, displacement.z, exp_i, exp_j)
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "Use the same borrowed angular-momentum interface throughout the primitive integral helpers"
)]
pub(crate) fn primitive_kinetic(
    l_i: &Vector3<u8>,
    l_j: &Vector3<u8>,
    origin_i: &Point3<f64>,
    origin_j: &Point3<f64>,
    exp_i: f64,
    exp_j: f64,
) -> f64 {
    let l_b = [i32::from(l_j.x), i32::from(l_j.y), i32::from(l_j.z)];
    let s = |dx: i32, dy: i32, dz: i32| {
        let shifted = Vector3::new(
            u8::try_from((l_b[0] + dx).max(0))
                .expect("validated angular momentum plus a kinetic shift fits in u8"),
            u8::try_from((l_b[1] + dy).max(0))
                .expect("validated angular momentum plus a kinetic shift fits in u8"),
            u8::try_from((l_b[2] + dz).max(0))
                .expect("validated angular momentum plus a kinetic shift fits in u8"),
        );
        primitive_overlap(l_i, &shifted, origin_i, origin_j, exp_i, exp_j)
    };

    let mut result = exp_j * (2.0 * f64::from(l_b[0] + l_b[1] + l_b[2]) + 3.0) * s(0, 0, 0);
    result -= 2.0 * exp_j.powi(2) * (s(2, 0, 0) + s(0, 2, 0) + s(0, 0, 2));

    if l_b[0] >= 2 {
        result -= 0.5 * f64::from(l_b[0] * (l_b[0] - 1)) * s(-2, 0, 0);
    }
    if l_b[1] >= 2 {
        result -= 0.5 * f64::from(l_b[1] * (l_b[1] - 1)) * s(0, -2, 0);
    }
    if l_b[2] >= 2 {
        result -= 0.5 * f64::from(l_b[2] * (l_b[2] - 1)) * s(0, 0, -2);
    }
    result
}

pub(crate) fn gaussian_product_center(
    exp_i: f64,
    origin_i: &Point3<f64>,
    exp_j: f64,
    origin_j: &Point3<f64>,
) -> Point3<f64> {
    Point3::from((exp_i * origin_i.coords + exp_j * origin_j.coords) / (exp_i + exp_j))
}

pub(crate) struct HermiteTerm {
    pub(crate) orders: Vector3<u8>,
    pub(crate) coefficient: f64,
}

pub(crate) fn hermite_terms(e: &[Vec<f64>; 3]) -> Vec<HermiteTerm> {
    let [e_x, e_y, e_z] = e;
    let mut terms = Vec::with_capacity(e_x.len() * e_y.len() * e_z.len());
    for (t, &x) in e_x.iter().enumerate() {
        for (u, &y) in e_y.iter().enumerate() {
            for (v, &z) in e_z.iter().enumerate() {
                terms.push(HermiteTerm {
                    orders: Vector3::new(
                        u8::try_from(t).expect("validated Hermite order fits in u8"),
                        u8::try_from(u).expect("validated Hermite order fits in u8"),
                        u8::try_from(v).expect("validated Hermite order fits in u8"),
                    ),
                    coefficient: x * y * z,
                });
            }
        }
    }
    terms
}

#[allow(
    clippy::many_single_char_names,
    reason = "Indices and exponents follow the standard notation for this integral or contraction"
)]
pub(crate) fn hermite_coeff(i: u8, j: u8, t: u8, qx: f64, a: f64, b: f64) -> f64 {
    if t > i + j {
        return 0.0;
    }
    if i == 0 && j == 0 && t == 0 {
        let p = a + b;
        let reduced_exp = a * b / p;
        return (-reduced_exp * qx.powi(2)).exp();
    }
    if i == 0 && j == 0 {
        return 0.0;
    }

    let p = a + b;
    let reduced_exp = a * b / p;
    if i > 0 {
        let lower_i = i - 1;
        let left = if t > 0 {
            hermite_coeff(lower_i, j, t - 1, qx, a, b) / (2.0 * p)
        } else {
            0.0
        };
        let middle = -(reduced_exp * qx / a) * hermite_coeff(lower_i, j, t, qx, a, b);
        let right = (f64::from(t) + 1.0) * hermite_coeff(lower_i, j, t + 1, qx, a, b);
        left + middle + right
    } else {
        let lower_j = j - 1;
        let left = if t > 0 {
            hermite_coeff(i, lower_j, t - 1, qx, a, b) / (2.0 * p)
        } else {
            0.0
        };
        let middle = (reduced_exp * qx / b) * hermite_coeff(i, lower_j, t, qx, a, b);
        let right = (f64::from(t) + 1.0) * hermite_coeff(i, lower_j, t + 1, qx, a, b);
        left + middle + right
    }
}

pub(crate) fn coulomb_auxiliary(orders: Vector3<u8>, n: u8, p: f64, pc: &Vector3<f64>) -> f64 {
    coulomb_auxiliary_at(orders.x, orders.y, orders.z, n, p, pc)
}

#[allow(
    clippy::many_single_char_names,
    reason = "Indices and exponents follow the standard notation for this integral or contraction"
)]
fn coulomb_auxiliary_at(t: u8, u: u8, v: u8, n: u8, p: f64, pc: &Vector3<f64>) -> f64 {
    if t == 0 && u == 0 && v == 0 {
        return (-2.0 * p).powi(i32::from(n))
            * crate::math_utils::boys_function(u64::from(n), p * pc.norm_squared());
    }
    if t > 0 {
        let lower = if t >= 2 {
            (f64::from(t) - 1.0) * coulomb_auxiliary_at(t - 2, u, v, n + 1, p, pc)
        } else {
            0.0
        };
        return lower + pc.x * coulomb_auxiliary_at(t - 1, u, v, n + 1, p, pc);
    }
    if u > 0 {
        let lower = if u >= 2 {
            (f64::from(u) - 1.0) * coulomb_auxiliary_at(t, u - 2, v, n + 1, p, pc)
        } else {
            0.0
        };
        return lower + pc.y * coulomb_auxiliary_at(t, u - 1, v, n + 1, p, pc);
    }
    let lower = if v >= 2 {
        (f64::from(v) - 1.0) * coulomb_auxiliary_at(t, u, v - 2, n + 1, p, pc)
    } else {
        0.0
    };
    lower + pc.z * coulomb_auxiliary_at(t, u, v - 1, n + 1, p, pc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::basis::basis_file::{Auxiliaries, BasisFile, MolssiBseSchema, Role, SchemaType};
    use crate::{molecules::Atom, test_utils};
    use approx::assert_abs_diff_eq;
    use nalgebra::*;
    use proptest::prelude::*;
    use std::collections::{HashMap, HashSet};

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    #[allow(
        clippy::cast_precision_loss,
        reason = "Orders are bounded by twice the supported angular momentum"
    )]
    fn harmonic_tables_match_runtime_recurrences_bit_for_bit() {
        for n in 0..=MAX_HARMONIC_ORDER {
            let factorial: f64 = (1..=n).map(|k| k as f64).product();
            assert_eq!(HARMONIC_FACTORIALS[n].to_bits(), factorial.to_bits());
            let mut moment = (PI / 2.0).sqrt();
            if n % 2 == 1 {
                moment = 0.0;
            } else {
                for k in 1..=n / 2 {
                    moment *= (2 * k - 1) as f64 / 4.0;
                }
            }
            assert_eq!(HARMONIC_MOMENTS[n].to_bits(), moment.to_bits());
        }
    }

    fn analytic_diagonal_overlap(components: &[NormalizedComponent]) -> f64 {
        analytic_overlap(components, components)
    }

    fn analytic_overlap(left: &[NormalizedComponent], right: &[NormalizedComponent]) -> f64 {
        let mut overlap = 0.0;
        for component_i in left {
            for component_j in right {
                for primitive_i in &component_i.primitives {
                    for primitive_j in &component_j.primitives {
                        let exponent_sum = primitive_i.exponent + primitive_j.exponent;
                        let moment = |power: u32| {
                            if power & 1 != 0 {
                                return 0.0;
                            }
                            let half_power = power / 2;
                            let double_factorial = (1..=half_power)
                                .map(|index| f64::from(2 * index - 1))
                                .product::<f64>();
                            PI.sqrt() * double_factorial
                                / (2.0_f64.powf(f64::from(half_power))
                                    * exponent_sum.powf(f64::from(half_power) + 0.5))
                        };
                        let x = u32::from(component_i.angular_momentum.x)
                            + u32::from(component_j.angular_momentum.x);
                        let y = u32::from(component_i.angular_momentum.y)
                            + u32::from(component_j.angular_momentum.y);
                        let z = u32::from(component_i.angular_momentum.z)
                            + u32::from(component_j.angular_momentum.z);
                        overlap += primitive_i.coefficient
                            * primitive_j.coefficient
                            * moment(x)
                            * moment(y)
                            * moment(z);
                    }
                }
            }
        }
        overlap
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        #[cfg_attr(
            target_family = "wasm",
            ignore = "Property runner portability not yet qualified (#336)"
        )]
        #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
        fn generated_contractions_have_unit_overlap(
            l in 0u8..=15,
            spherical in any::<bool>(),
            exponents in (0.2f64..0.8, 1.0f64..2.0, 3.0f64..6.0),
            coefficients in (0.8f64..1.2, -0.4f64..0.4, -0.4f64..0.4),
        ) {
            // Separated exponents and a dominant coefficient keep this property
            // away from numerical degeneracy, which has explicit rejection tests.
            let basis = Basis::new(vec![Shell::new(
                vec![exponents.0, exponents.1, exponents.2],
                vec![Contraction::new(
                    l, spherical && l <= 10,
                    vec![coefficients.0, coefficients.1, coefficients.2],
                )],
                Point3::origin(),
            )]);
            for components in &basis.normalized_components {
                let overlap = analytic_diagonal_overlap(components);
                prop_assert!((overlap - 1.0).abs() < 2e-12, "l={l}, overlap={overlap}");
            }
            if l <= 2 {
                let overlap = basis.overlap_ints();
                for i in 0..basis.nbasis() {
                    prop_assert!((overlap[(i, i)] - 1.0).abs() < 2e-12);
                }
            }
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_basis_new() {
        let alpha = vec![0.5];
        let contr = vec![Contraction::new(0, false, vec![1.0])];
        let origin = Point3::origin();
        let shell = Shell::new(alpha, contr, origin);
        let basis = Basis::new(vec![shell]);

        assert_eq!(basis.shells.len(), 1);
        assert_eq!(basis.shell_ids.len(), 1); // Il y a une seule fonction de base
        assert_eq!(basis.angular_momenta.len(), 1);
        assert_eq!(basis.angular_momenta[0], Vector3::zeros());
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn cartesian_orbital_types_are_normalized() {
        for l in 0..=15 {
            let shell = Shell::new(
                vec![1.0],
                vec![Contraction::new(l, false, vec![1.0])],
                Point3::origin(),
            );

            let basis = Basis::new(vec![shell]);

            for i in 0..basis.nbasis() {
                assert_abs_diff_eq!(
                    analytic_diagonal_overlap(&basis.normalized_components[i]),
                    1.0,
                    epsilon = 1e-12
                );
            }
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn spherical_d_components_preserve_legacy_order_and_coefficients() {
        let expected = vec![
            vec![(Vector3::new(1, 1, 0), 1.0)],
            vec![(Vector3::new(0, 1, 1), 1.0)],
            vec![
                (Vector3::new(2, 0, 0), -0.5),
                (Vector3::new(0, 2, 0), -0.5),
                (Vector3::new(0, 0, 2), 1.0),
            ],
            vec![(Vector3::new(1, 0, 1), 1.0)],
            vec![
                (Vector3::new(2, 0, 0), 3.0_f64.sqrt() / 2.0),
                (Vector3::new(0, 2, 0), -3.0_f64.sqrt() / 2.0),
            ],
        ];
        assert_eq!(generate_angular_components(2, true), expected);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn repeated_spherical_shells_reuse_identical_angular_expansions() {
        for l in 3..=super::super::MAX_SPHERICAL_ANGULAR_MOMENTUM {
            let shell = Shell::new(
                vec![1.0],
                vec![Contraction::new(l, true, vec![1.0])],
                Point3::origin(),
            );
            let basis = Basis::new(vec![shell.clone(), shell]);
            let expected = generate_angular_components(l, true);
            assert_eq!(&basis.angular_components[..expected.len()], expected);
            assert_eq!(&basis.angular_components[expected.len()..], expected);
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn spherical_expansions_do_not_depend_on_shell_order_or_radial_data() {
        let make_shell = |l, exponents, coefficients, center| {
            Shell::new(
                exponents,
                vec![Contraction::new(l, true, coefficients)],
                center,
            )
        };
        let first = make_shell(3, vec![0.4, 1.1], vec![0.7, 0.3], Point3::origin());
        let second = make_shell(
            3,
            vec![0.2, 1.7],
            vec![-0.2, 0.8],
            Point3::new(1.0, -2.0, 3.0),
        );
        let other = make_shell(4, vec![0.8], vec![1.0], Point3::origin());
        let forward = Basis::new(vec![first.clone(), other.clone(), second.clone()]);
        let reverse = Basis::new(vec![second, other, first]);
        assert_eq!(forward.angular_components, reverse.angular_components);
        assert_eq!(
            &forward.normalized_components[..7],
            &reverse.normalized_components[16..]
        );
        assert_eq!(
            &forward.normalized_components[16..],
            &reverse.normalized_components[..7]
        );
    }

    #[cfg_attr(target_family = "wasm", ignore = "Parallel integral path not yet qualified (#336)")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn legacy_spherical_d_eri_identity_is_preserved() {
        let geometry = Geometry::from_source("he.xyz", "1\nHelium\nHe 0 0 0\n").unwrap();
        let shell = Shell::new(
            vec![0.4, 1.1],
            vec![Contraction::new(2, true, vec![0.7, 0.3])],
            Point3::origin(),
        );
        let current = Basis::new(vec![shell.clone()]);
        let root = 3.0_f64.sqrt() / 2.0;
        let legacy_components = vec![
            vec![(Vector3::new(1, 1, 0), 1.0)],
            vec![(Vector3::new(0, 1, 1), 1.0)],
            vec![
                (Vector3::new(2, 0, 0), -0.5),
                (Vector3::new(0, 2, 0), -0.5),
                (Vector3::new(0, 0, 2), 1.0),
            ],
            vec![(Vector3::new(1, 0, 1), 1.0)],
            vec![
                (Vector3::new(2, 0, 0), root),
                (Vector3::new(0, 2, 0), -root),
            ],
        ];
        let shell_ids = vec![0; legacy_components.len()];
        let shells = vec![shell];
        let legacy = Basis {
            normalized_components: build_normalized_components(
                &shells,
                &shell_ids,
                &legacy_components,
            ),
            angular_momenta: legacy_components
                .iter()
                .map(|components| components[0].0)
                .collect(),
            angular_components: legacy_components,
            shell_ids,
            shells,
        };
        assert_eq!(current.normalized_components, legacy.normalized_components);
        assert_eq!(
            crate::persistence::ao_eri_identity(&geometry, &current, None),
            crate::persistence::ao_eri_identity(&geometry, &legacy, None),
        );
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn spherical_solid_harmonics_have_zero_laplacian() {
        use std::collections::BTreeMap;
        for l in 0..=super::super::MAX_SPHERICAL_ANGULAR_MOMENTUM {
            for components in generate_angular_components(l, true) {
                let mut laplacian = BTreeMap::<(u8, u8, u8), f64>::new();
                let mut scale = 0.0_f64;
                for (angular, weight) in components {
                    let polynomial = weight
                        * gaussian_norm_const(
                            1.0,
                            u32::from(angular.x),
                            u32::from(angular.y),
                            u32::from(angular.z),
                        );
                    for axis in 0..3 {
                        let power = angular[axis];
                        if power >= 2 {
                            let mut reduced = angular;
                            reduced[axis] -= 2;
                            let term = polynomial * f64::from(power) * f64::from(power - 1);
                            scale = scale.max(term.abs());
                            *laplacian
                                .entry((reduced.x, reduced.y, reduced.z))
                                .or_default() += term;
                        }
                    }
                }
                for residual in laplacian.values() {
                    assert!(
                        residual.abs() <= 1e-12 * scale.max(1.0),
                        "l={l}: {residual}"
                    );
                }
            }
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn spherical_contractions_are_orthonormal_through_l10() {
        for l in 0..=super::super::MAX_SPHERICAL_ANGULAR_MOMENTUM {
            for scale in [0.2, 1.0, 5.0] {
                let shell = Shell::new(
                    vec![0.35 * scale, 1.4 * scale, 3.2 * scale],
                    vec![Contraction::new(l, true, vec![0.6, -0.25, 0.8])],
                    Point3::origin(),
                );
                let basis = Basis::new(vec![shell]);
                assert_eq!(basis.nbasis(), 2 * usize::from(l) + 1);
                for components in &basis.angular_components {
                    for (angular, coefficient) in components {
                        assert_eq!(angular.x + angular.y + angular.z, l);
                        assert!(coefficient.is_finite());
                    }
                }
                for i in 0..basis.nbasis() {
                    for j in 0..basis.nbasis() {
                        let overlap = analytic_overlap(
                            &basis.normalized_components[i],
                            &basis.normalized_components[j],
                        );
                        let expected = if i == j { 1.0 } else { 0.0 };
                        assert_abs_diff_eq!(overlap, expected, epsilon = 1e-10);
                    }
                }
            }
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn spherical_orbital_types_are_normalized() {
        for l in 0..=10 {
            let shell = Shell::new(
                vec![1.0],
                vec![Contraction::new(l, true, vec![1.0])],
                Point3::origin(),
            );

            let basis = Basis::new(vec![shell]);

            for i in 0..basis.nbasis() {
                assert_abs_diff_eq!(
                    analytic_diagonal_overlap(&basis.normalized_components[i]),
                    1.0,
                    epsilon = 1e-12
                );
            }
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn contracted_orbitals_with_nonzero_angular_momentum_are_normalized() {
        for (l, pure) in [(0, false), (1, false), (2, false), (2, true)] {
            let shell = Shell::new(
                vec![0.35, 1.4, 3.2],
                vec![Contraction::new(l, pure, vec![0.6, -0.25, 0.8])],
                Point3::origin(),
            );
            let basis = Basis::new(vec![shell]);
            let overlap = basis.overlap_ints();

            for i in 0..basis.nbasis() {
                assert_abs_diff_eq!(overlap[(i, i)], 1.0, epsilon = 1e-12);
                assert_abs_diff_eq!(
                    analytic_diagonal_overlap(&basis.normalized_components[i]),
                    1.0,
                    epsilon = 1e-12
                );
            }
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn signed_cartesian_contractions_are_normalized_through_l15() {
        for l in 0..=15 {
            let basis = Basis::new(vec![Shell::new(
                vec![0.35, 1.4, 3.2],
                vec![Contraction::new(l, false, vec![0.6, -0.25, 0.8])],
                Point3::origin(),
            )]);
            for components in &basis.normalized_components {
                assert_abs_diff_eq!(analytic_diagonal_overlap(components), 1.0, epsilon = 1e-12);
            }
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn single_primitives_have_unit_integral_overlap() {
        for l in 0..=10 {
            let shell = Shell::new(
                vec![0.73],
                vec![Contraction::new(l, false, vec![1.0])],
                Point3::origin(),
            );
            let basis = Basis::new(vec![shell]);
            let overlap = basis.overlap_ints();
            for i in 0..basis.nbasis() {
                assert_abs_diff_eq!(overlap[(i, i)], 1.0, epsilon = 1e-12);
                assert_abs_diff_eq!(
                    analytic_diagonal_overlap(&basis.normalized_components[i]),
                    1.0,
                    epsilon = 1e-12
                );
            }
        }
    }

    #[cfg_attr(target_family = "wasm", ignore = "Requires native basis fixtures (#334)")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn try_load_rejects_degenerate_contraction_with_context() {
        let mut basis_file = test_utils::load_minimal_basis_file();
        let shell = &mut basis_file.elements.get_mut(&1).unwrap().electron_shells[0];
        shell.exponents = vec![0.7, 0.7];
        shell.coefficients = vec![vec![1.0, -1.0]];

        assert_eq!(
            Basis::try_load(&basis_file, &hydrogen_geometry()),
            Err(BasisError::InvalidContractionNorm {
                atomic_number: 1,
                shell_index: 0,
                coefficient_group: 0,
            })
        );
    }

    #[cfg_attr(target_family = "wasm", ignore = "Requires native basis fixtures (#334)")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn try_load_rejects_unrepresentable_primitive_normalization() {
        let mut basis_file = test_utils::load_minimal_basis_file();
        let shell = &mut basis_file.elements.get_mut(&1).unwrap().electron_shells[0];
        shell.exponents = vec![1.0e300];
        shell.angular_momentum = vec![15];
        shell.coefficients = vec![vec![1.0]];
        assert_eq!(
            Basis::try_load(&basis_file, &hydrogen_geometry()),
            Err(BasisError::InvalidPrimitiveNormalization {
                atomic_number: 1,
                shell_index: 0,
                coefficient_group: 0,
                exponent_index: 0,
            })
        );
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn s_primitive_normalization_avoids_intermediate_overflow() {
        let norm = gaussian_norm_const(5.0e307, 0, 0, 0);

        assert!(norm.is_finite());
        assert_abs_diff_eq!(norm, 4.237_772_081_237_576e230, epsilon = 1e218);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_overlap_1d_simple() {
        let la = 0;
        let lb = 0;
        let gamma = 1.0;

        let computed = hermite_coeff(la, lb, 0, 0.0, 0.5, 0.5) * (PI / gamma).sqrt();

        // The overlap integral should be (pi / gamma)^0.5
        let expected = (PI / gamma).sqrt();
        assert!(
            (computed - expected).abs() < 1e-6,
            "Simple overlap_1d: expected {expected}, got {computed}"
        );
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_kinetic_1d_simple() {
        let exp_a = 0.5;
        let exp_b = 0.5;

        let computed = primitive_kinetic(
            &Vector3::zeros(),
            &Vector3::zeros(),
            &Point3::origin(),
            &Point3::origin(),
            exp_a,
            exp_b,
        );
        let expected = 0.75 * PI.powf(1.5);

        assert!(
            (computed - expected).abs() < 1e-6,
            "Simple kinetic_1d: expected {expected}, got {computed}"
        );
    }

    #[cfg_attr(target_family = "wasm", ignore = "Requires native basis fixtures (#334)")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_basis_hydrogen_minimal() {
        let basis_file = test_utils::load_minimal_basis_file();
        let element = Element::list()[0];
        let atom = Atom {
            element,
            position: Point3::origin(),
        };
        let geom = Geometry {
            comment: "Hydrogen Atom".to_string(),
            atoms: vec![atom],
        };

        let basis = Basis::try_load(&basis_file, &geom).unwrap();

        // Check overlap and kinetic integrals
        let overlap = basis.overlap_ints();
        let kinetic = basis.kinetic_ints();

        assert!(overlap[(0, 0)] > 0.0, "Overlap(0,0) devrait être positif");
        assert!(kinetic[(0, 0)] > 0.0, "Kinetic(0,0) devrait être positif");
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_load_hydrogen_shell_with_multiple_same_angular_momentum_contractions() {
        let basis_file = BasisFile {
            auxiliaries: Auxiliaries::default(),
            description: "test".to_string(),
            elements: HashMap::from([(
                1,
                crate::basis::basis_file::Element {
                    references: Vec::new(),
                    electron_shells: vec![crate::basis::basis_file::ElectronShell {
                        function_type: FunctionType::Gto,
                        region: None,
                        angular_momentum: vec![0],
                        r_exponents: Vec::new(),
                        exponents: vec![13.01, 1.962, 0.4446, 0.122],
                        coefficients: vec![
                            vec![0.019_685, 0.137_977, 0.478_148, 0.50124],
                            vec![0.0, 0.0, 0.0, 1.0],
                        ],
                    }],
                    ecp_electrons: 0,
                    ecp_potentials: Vec::new(),
                },
            )]),
            family: "test".to_string(),
            function_types: HashSet::from([FunctionType::Gto]),
            molssi_bse_schema: MolssiBseSchema {
                schema_type: SchemaType::Complete,
                schema_version: "0.1".to_string(),
            },
            name: "test".to_string(),
            names: Vec::new(),
            revision_date: "test".to_string(),
            revision_description: "test".to_string(),
            role: Role::Orbital,
            tags: Vec::new(),
            version: "test".to_string(),
        };
        let element = Element::list()[0];
        let atom = Atom {
            element,
            position: Point3::origin(),
        };
        let geom = Geometry {
            comment: "Hydrogen Atom".to_string(),
            atoms: vec![atom],
        };

        let basis = Basis::try_load(&basis_file, &geom).unwrap();

        assert_eq!(basis.shells.len(), 2);
        assert_eq!(basis.nbasis(), 2);
        assert_eq!(basis.angular_momenta, vec![Vector3::zeros(); 2]);
    }

    fn hydrogen_geometry() -> Geometry {
        Geometry {
            comment: "Hydrogen Atom".to_string(),
            atoms: vec![Atom {
                element: Element::list()[0],
                position: Point3::origin(),
            }],
        }
    }

    #[cfg_attr(target_family = "wasm", ignore = "Requires native basis fixtures (#334)")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn try_load_rejects_ecp_data() {
        let mut basis_file = test_utils::load_minimal_basis_file();
        basis_file.elements.get_mut(&1).unwrap().ecp_electrons = 2;

        assert!(matches!(
            Basis::try_load(&basis_file, &hydrogen_geometry()),
            Err(BasisError::UnsupportedEcp {
                atomic_number: 1,
                ..
            })
        ));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn mixed_basis_only_rejects_elements_that_use_ecps() {
        let basis_file =
            BasisFile::from_reader(include_bytes!("../../../tests/data/mixed-ecp.json").as_slice())
                .unwrap();
        let basis = Basis::try_load(&basis_file, &hydrogen_geometry()).unwrap();
        assert_eq!(basis.nbasis(), 1);

        let geometry = Geometry {
            comment: "Rubidium atom".to_string(),
            atoms: vec![Atom {
                element: Element::list()[36],
                position: Point3::origin(),
            }],
        };
        assert_eq!(
            Basis::try_load(&basis_file, &geometry),
            Err(BasisError::UnsupportedEcp {
                atomic_number: 37,
                ecp_electrons: 28,
                potential_count: 1,
            })
        );
    }

    #[cfg_attr(target_family = "wasm", ignore = "Requires native basis fixtures (#334)")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn try_load_rejects_unsupported_function_type() {
        let mut basis_file = test_utils::load_minimal_basis_file();
        basis_file.function_types = HashSet::from([FunctionType::Sto]);
        basis_file.elements.get_mut(&1).unwrap().electron_shells[0].function_type =
            FunctionType::Sto;

        assert_eq!(
            Basis::try_load(&basis_file, &hydrogen_geometry()),
            Err(BasisError::UnsupportedFunctionType {
                atomic_number: 1,
                shell_index: 0,
                function_type: FunctionType::Sto,
            })
        );
    }

    #[cfg_attr(target_family = "wasm", ignore = "Requires native basis fixtures (#334)")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn try_load_rejects_unsupported_spherical_angular_momentum() {
        let mut basis_file = test_utils::load_minimal_basis_file();
        let shell = &mut basis_file.elements.get_mut(&1).unwrap().electron_shells[0];
        shell.function_type = FunctionType::GtoSpherical;
        shell.angular_momentum = vec![11];

        assert!(matches!(
            Basis::try_load(&basis_file, &hydrogen_geometry()),
            Err(BasisError::UnsupportedAngularMomentum {
                atomic_number: 1,
                angular_momentum: 11,
                ..
            })
        ));
    }

    #[cfg_attr(target_family = "wasm", ignore = "Requires native basis fixtures (#334)")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn try_load_ignores_unsupported_shells_for_unused_elements() {
        let mut basis_file = test_utils::load_minimal_basis_file();
        let mut other_basis_file = test_utils::load_minimal_basis_file();
        let mut unused_element = other_basis_file.elements.remove(&1).unwrap();
        unused_element.electron_shells[0].function_type = FunctionType::GtoSpherical;
        unused_element.electron_shells[0].angular_momentum = vec![11];
        basis_file.elements.insert(29, unused_element);

        assert!(Basis::try_load(&basis_file, &hydrogen_geometry()).is_ok());
    }

    #[cfg_attr(target_family = "wasm", ignore = "Requires native basis fixtures (#334)")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn try_load_ignores_function_types_declared_for_unused_elements() {
        let mut basis_file = test_utils::load_minimal_basis_file();
        let mut unused_element = test_utils::load_minimal_basis_file()
            .elements
            .remove(&1)
            .unwrap();
        unused_element.electron_shells[0].function_type = FunctionType::Sto;
        basis_file.elements.insert(29, unused_element);
        basis_file.function_types.insert(FunctionType::Sto);

        assert!(Basis::try_load(&basis_file, &hydrogen_geometry()).is_ok());
    }

    #[cfg_attr(target_family = "wasm", ignore = "Requires native basis fixtures (#334)")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn try_load_rejects_primitive_count_mismatch() {
        let mut basis_file = test_utils::load_minimal_basis_file();
        basis_file.elements.get_mut(&1).unwrap().electron_shells[0].coefficients[0].pop();

        assert!(matches!(
            Basis::try_load(&basis_file, &hydrogen_geometry()),
            Err(BasisError::PrimitiveCountMismatch {
                atomic_number: 1,
                ..
            })
        ));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_spherical_d_shell_uses_five_transformed_functions() {
        let shell = Shell::new(
            vec![0.8],
            vec![Contraction::new(2, true, vec![1.0])],
            Point3::origin(),
        );

        let basis = Basis::new(vec![shell]);

        assert_eq!(basis.nbasis(), 5);
        let expected = [
            vec![(Vector3::new(1, 1, 0), 1.0)],
            vec![(Vector3::new(0, 1, 1), 1.0)],
            vec![
                (Vector3::new(2, 0, 0), -0.5),
                (Vector3::new(0, 2, 0), -0.5),
                (Vector3::new(0, 0, 2), 1.0),
            ],
            vec![(Vector3::new(1, 0, 1), 1.0)],
            vec![
                (Vector3::new(2, 0, 0), 3.0_f64.sqrt() / 2.0),
                (Vector3::new(0, 2, 0), -3.0_f64.sqrt() / 2.0),
            ],
        ];
        for (actual, expected) in basis.angular_components.iter().zip(expected) {
            assert_eq!(actual.len(), expected.len());
            for (powers, coefficient) in expected {
                let actual = actual.iter().find(|(p, _)| *p == powers).unwrap().1;
                assert_abs_diff_eq!(actual, coefficient, epsilon = 1e-14);
            }
        }
    }

    #[cfg_attr(target_family = "wasm", ignore = "Parallel integral path not yet qualified (#336)")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_overlap_matrix_symmetry() {
        let alpha = vec![0.5];
        let contr = vec![Contraction::new(0, false, vec![1.0])];
        let origin = point!(0.0, 0.0, 0.0);
        let shell = Shell::new(alpha, contr, origin);
        let basis = Basis::new(vec![shell.clone(), shell]);

        let overlap_matrix = basis.overlap_ints();
        let n = overlap_matrix.nrows();

        for i in 0..n {
            for j in 0..n {
                assert!(
                    (overlap_matrix[(i, j)] - overlap_matrix[(j, i)]).abs() < 1e-12,
                    "La matrice n'est pas symétrique : S[{},{}] = {}, mais S[{},{}] = {}",
                    i,
                    j,
                    overlap_matrix[(i, j)],
                    j,
                    i,
                    overlap_matrix[(j, i)]
                );
            }
        }
    }
}
