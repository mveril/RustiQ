//! Basis conventions and primitive screening for integral 0.4.3.

use integral::{
    math::{
        am::cart_index,
        norm::cart_unit_factor,
        solid_harmonics::{c2s_matrix, monomial_to_raw_factor},
    },
    ShellKind,
};
use thiserror::Error;

use crate::{
    basis::gaussian::basis::Basis,
    cancellation::{CancellationToken, Cancelled},
    config::validated::PositiveFiniteF64,
};

/// Maximum angular momentum supported by the pinned integral release.
pub(crate) const MAX_L: u8 = 6;
// Pinned integral 0.4.3 OS/HGP cutoff on the effective primitive-pair prefactor.
const ENGINE_PRIMITIVE_CUTOFF: f64 = 1e-32;
// Maximum absolute error per RustiQ AO ERI due to the fixed upstream screen.
const PRIMITIVE_ERI_ERROR_LIMIT: f64 = 1e-18;

#[derive(Debug, Error)]
pub(crate) enum IntegralAdapterError {
    #[error("direct HF requires an estimated {required} bytes for one worker, exceeding the {budget}-byte budget")]
    MemoryBudgetExceeded { required: u128, budget: u64 },
    #[error(transparent)]
    Cancelled(#[from] Cancelled),
    #[error("integral requires one Gaussian contraction per resolved shell (shell {shell})")]
    UnsupportedShell { shell: usize },
    #[error("integral supports angular momenta up to {MAX_L} (shell {shell} has l={l})")]
    UnsupportedAngularMomentum { shell: usize, l: u8 },
    #[error("integral cannot represent the primitive data in shell {shell}")]
    InvalidPrimitives { shell: usize },
    #[error(
        "integral cannot bound the error from integral's fixed primitive-pair cutoff within tolerance for shell pair ({first}, {second})"
    )]
    UnsupportedPrimitiveScreening { first: usize, second: usize },
    #[error("integral would screen a nonzero auxiliary primitive paired with the unit function in shell {shell}")]
    UnsupportedAuxiliaryPrimitiveScreening { shell: usize },
}

/// The upstream AO corresponding to a RustiQ AO and its multiplicative scale.
#[derive(Clone, Copy)]
pub(crate) struct Ao {
    pub(crate) index: usize,
    pub(crate) scale: f64,
}

struct Primitive {
    exponent: f64,
    coefficient: f64,
    envelope_exponent: f64,
    envelope_amplitude: f64,
}

impl Primitive {
    fn new(exponent: f64, coefficient: f64, l: usize, angular_scale: f64) -> Self {
        // Bound each Cartesian monomial by r^l. For l > 0, spend 1/16
        // of the Gaussian exponent to bound the polynomial:
        // max r^l exp(-alpha r^2/16) = (8l/(e alpha))^(l/2)
        // <= (4l/alpha)^(l/2). An s primitive needs no such adjustment.
        let mut envelope_amplitude = (coefficient.abs() * angular_scale).next_up();
        let mut envelope_exponent = exponent;
        if l > 0 {
            let radius = ((4.0 * f64::from(u32::try_from(l).expect("supported angular momentum"))
                / exponent)
                .next_up())
            .sqrt()
            .next_up();
            for _ in 0..l {
                envelope_amplitude = (envelope_amplitude * radius).next_up();
            }
            envelope_exponent = (exponent * (15.0 / 16.0)).next_down().max(0.0);
        }
        Self {
            exponent,
            coefficient,
            envelope_exponent,
            envelope_amplitude,
        }
    }

    fn pair_coulomb_norm(&self, other: &Self, distance2_lower: f64) -> f64 {
        let a = self.envelope_exponent.min(other.envelope_exponent);
        let b = self.envelope_exponent.max(other.envelope_exponent);
        let reduced_exponent = (a / (1.0 + (a / b).next_up()).next_up()).next_down();
        let decay = (reduced_exponent.max(0.0) * distance2_lower).next_down();
        // e^-decay <= 2^-floor(1.375 * decay) since 1.375 ln(2) < 1.
        // Construct the power of two exactly and cap its exponent at the
        // smallest normal value so attenuation can never round to zero.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "value is clamped to 0..=1022 before truncation"
        )]
        let power = (decay * 1.375).next_down().clamp(0.0, 1022.0) as u64;
        let attenuation = f64::from_bits((1023 - power) << 52);

        // The product of the two envelopes is a Gaussian with exponent
        // zeta = a + b. The Coulomb norm of exp(-zeta r^2) is
        // (2 pi^(5/2)/sqrt(2))^(1/2) * zeta^(-5/4) < 6 * zeta^(-5/4).
        let zeta = (a + b).next_down().max(0.0);
        let inverse = (1.0 / zeta).next_up();
        let fourth_root = inverse.sqrt().next_up().sqrt().next_up();
        let amplitude = (attenuation * self.envelope_amplitude).next_up();
        let amplitude = (amplitude * other.envelope_amplitude).next_up();
        let norm = ((amplitude * 6.0).next_up() * inverse).next_up();
        (norm * fourth_root).next_up()
    }
}

pub(crate) struct AdaptedBasis {
    pub(crate) basis: integral::Basis,
    pub(crate) aos: Vec<Ao>,
    pub(crate) primitive_error: f64,
}

pub(crate) fn adapt_basis(
    basis: &Basis,
    shell_cutoff: Option<PositiveFiniteF64>,
    token: CancellationToken<'_>,
) -> Result<AdaptedBasis, IntegralAdapterError> {
    adapt_basis_impl(basis, shell_cutoff, false, token)
}

/// Auxiliary shells occur only paired with the unit shell in DF integrals.
pub(crate) fn adapt_auxiliary_basis(
    basis: &Basis,
    token: CancellationToken<'_>,
) -> Result<AdaptedBasis, IntegralAdapterError> {
    adapt_basis_impl(basis, None, true, token)
}

fn adapt_basis_impl(
    basis: &Basis,
    shell_cutoff: Option<PositiveFiniteF64>,
    auxiliary: bool,
    token: CancellationToken<'_>,
) -> Result<AdaptedBasis, IntegralAdapterError> {
    let mut shells = Vec::with_capacity(basis.shells.len());
    let mut effective_coefficients = Vec::with_capacity(basis.shells.len());
    let mut aos = Vec::with_capacity(basis.nbasis());
    for (shell, source) in basis.shells.iter().enumerate() {
        token.check()?;
        // Basis::try_load splits general and combined sp shells into
        // separate contractions. A portable AO snapshot has no such shells.
        let [contraction] = source.contr.as_slice() else {
            return Err(IntegralAdapterError::UnsupportedShell { shell });
        };
        if contraction.l > MAX_L {
            return Err(IntegralAdapterError::UnsupportedAngularMomentum {
                shell,
                l: contraction.l,
            });
        }

        // RustiQ stores coefficients of normalized primitives, including
        // the overall contraction normalization. integral applies its own
        // primitive norms and uses the supplied contraction coefficients as-is.
        // RustiQ treats pure s/p as Cartesian and enumerates its p AOs z,y,x.
        let spherical = contraction.pure && contraction.l >= 2;
        let l = usize::from(contraction.l);
        let kind = if spherical {
            ShellKind::Spherical
        } else {
            ShellKind::Cartesian
        };
        let converted = integral::Shell::with_kind(
            l,
            source.origin.into(),
            source.alpha.as_slice().to_vec(),
            contraction.coeff.as_slice().to_vec(),
            kind,
        )
        .map_err(|_| IntegralAdapterError::InvalidPrimitives { shell })?;

        let mut effective_coeffs = Vec::with_capacity(converted.n_prim());
        for p in 0..converted.n_prim() {
            let effective = converted.primitive_coeff(p);
            if !effective.is_finite() || (effective == 0.0 && converted.coefficients()[p] != 0.0) {
                return Err(IntegralAdapterError::InvalidPrimitives { shell });
            }
            // DF pairs each auxiliary primitive with an unnormalized unit
            // primitive at the same center, so its pair prefactor is |c|.
            // Reject any omission rather than applying a four-center bound
            // for auxiliary-auxiliary products that DF never evaluates.
            if auxiliary && effective != 0.0 && effective.abs() < ENGINE_PRIMITIVE_CUTOFF {
                return Err(IntegralAdapterError::UnsupportedAuxiliaryPrimitiveScreening { shell });
            }
            effective_coeffs.push(effective);
        }
        let start = aos.len();
        for local in 0..converted.n_func() {
            let (index, scale) = if spherical {
                // Both use m=-l,...,+l, with sine for negative m, cosine
                // for positive m, no Condon–Shortley phase and unit norms.
                (local, 1.0)
            } else {
                let powers = basis.angular_momenta[start + local].map(usize::from);
                let [x, y, z] = powers.into();
                // integral uses the x^l primitive norm for all Cartesian
                // components, while RustiQ normalizes each component.
                (cart_index([x, y, z]), cart_unit_factor(x, y, z))
            };
            aos.push(Ao {
                index: start + index,
                scale,
            });
        }
        shells.push(converted);
        effective_coefficients.push(effective_coeffs);
    }

    let primitive_error = if auxiliary {
        0.0
    } else {
        primitive_screening_error(&shells, &effective_coefficients, &aos, shell_cutoff, token)?
    };
    Ok(AdaptedBasis {
        basis: integral::Basis::new(shells),
        aos,
        primitive_error,
    })
}

pub(crate) fn primitive_screening_error(
    shells: &[integral::Shell],
    effective_coefficients: &[Vec<f64>],
    mut aos: &[Ao],
    shell_cutoff: Option<PositiveFiniteF64>,
    token: CancellationToken<'_>,
) -> Result<f64, IntegralAdapterError> {
    let primitives = shells
        .iter()
        .zip(effective_coefficients)
        .map(|(shell, coeffs)| {
            let (shell_aos, rest) = aos.split_at(shell.n_func());
            aos = rest;
            let angular_scale = match shell.kind() {
                ShellKind::Cartesian => shell_aos.iter().map(|ao| ao.scale).fold(1.0, f64::max),
                ShellKind::Spherical => {
                    let raw_factor = monomial_to_raw_factor(shell.l());
                    c2s_matrix(shell.l())
                        .chunks_exact(shell.n_cart())
                        .map(|row| {
                            row.iter()
                                .fold(0.0, |sum, &c| (sum + (raw_factor * c).abs()).next_up())
                        })
                        .fold(1.0, f64::max)
                }
            };
            shell
                .exponents()
                .iter()
                .zip(coeffs)
                .filter(|&(_, &coeff)| coeff != 0.0)
                .map(|(&exponent, &coeff)| {
                    Primitive::new(exponent, coeff, shell.l(), angular_scale)
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();

    let mut max_full: f64 = 0.0;
    let mut max_omitted = 0.0;
    let mut largest_omission = (0, 0);
    for (first, shell) in primitives.iter().enumerate() {
        for (second, partner) in primitives[..=first].iter().enumerate() {
            token.check()?;
            let delta = std::array::from_fn::<_, 3, _>(|axis| {
                shells[first].center()[axis] - shells[second].center()[axis]
            });
            let [x, y, z] = delta;
            let distance2 = x * x + y * y + z * z;
            let distance2_lower = delta.iter().fold(0.0, |sum, d| {
                let d = d.abs().next_down().max(0.0);
                (sum + (d * d).next_down().max(0.0)).next_down().max(0.0)
            });
            let (mut full, mut omitted) = (0.0, 0.0);
            for a in shell {
                for b in partner {
                    // Match integral 0.4.3's build_pairs operation order.
                    // Rys can keep the same pairs, including for Schwarz
                    // bounds, so account for any subset of these omissions.
                    let zeta = a.exponent + b.exponent;
                    let kappa = (-(a.exponent * b.exponent / zeta) * distance2).exp();
                    let prefactor = kappa * (a.coefficient * b.coefficient).abs();
                    if !prefactor.is_finite() {
                        return Err(IntegralAdapterError::UnsupportedPrimitiveScreening {
                            first,
                            second,
                        });
                    }
                    let norm = a.pair_coulomb_norm(b, distance2_lower);
                    let norm = if norm.is_finite() {
                        norm
                    } else {
                        f64::INFINITY
                    };
                    full = (full + norm).next_up();
                    if prefactor < ENGINE_PRIMITIVE_CUTOFF {
                        omitted = (omitted + norm).next_up();
                    }
                }
            }
            max_full = max_full.max(full);
            if omitted > max_omitted {
                max_omitted = omitted;
                largest_omission = (first, second);
            }
        }
    }
    if max_omitted == 0.0 {
        return Ok(0.0);
    }
    // Triangle inequality within each AO pair and Schwarz between
    // pairs: |(AB|CD) - (kept AB|kept CD)| <= D_AB B_CD + B_AB D_CD,
    // where D bounds the omitted pair norm and B bounds all pair terms.
    // The same allowance covers underestimation by screened Schwarz bounds.
    let error = (2.0 * (max_omitted * max_full).next_up()).next_up();
    let limit = shell_cutoff.map_or(PRIMITIVE_ERI_ERROR_LIMIT, |cutoff| {
        cutoff.into_inner().min(PRIMITIVE_ERI_ERROR_LIMIT)
    });
    if !error.is_finite() || error > limit {
        let (first, second) = largest_omission;
        return Err(IntegralAdapterError::UnsupportedPrimitiveScreening { first, second });
    }
    Ok(error)
}

pub(crate) const MAX_WORKERS: usize = 14;

// Admission estimate for the pinned engine. The caller-owned matrix
// buffers have exact sizes. Upstream scratch and allocation overhead
// are covered by conservative allowances rather than allocator quotas.
pub(crate) fn admitted_workers(basis: &Basis, budget: u64) -> Result<usize, IntegralAdapterError> {
    let n = basis.nbasis() as u128;
    let shells = basis.shells.len() as u128;
    let primitives = basis
        .shells
        .iter()
        .map(|shell| shell.alpha.len() as u128)
        .sum::<u128>();
    let matrix = n.saturating_pow(2).saturating_mul(8);
    let shared = matrix
        .saturating_mul(32)
        .saturating_add(shells.saturating_pow(2).saturating_mul(256))
        .saturating_add(primitives.saturating_pow(2).saturating_mul(128))
        .saturating_add(shells.saturating_mul(8192))
        .saturating_add(64 << 20);
    let worker = matrix
        .saturating_mul(4)
        .saturating_add(shells.saturating_pow(2).saturating_mul(256))
        .saturating_add(128 << 20);
    let required = shared.saturating_add(worker);
    if required > u128::from(budget) {
        return Err(IntegralAdapterError::MemoryBudgetExceeded { required, budget });
    }
    let max_workers = rayon::current_num_threads().min(MAX_WORKERS);
    Ok(((u128::from(budget) - shared) / worker).min(max_workers as u128) as usize)
}
