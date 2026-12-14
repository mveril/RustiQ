//! Experimental shell-direct J/K adapter for integral 0.4.3.
//!
//! The optional direct cutoff screens whole shell quartets using a
//! density-independent Schwarz bound. It can retain AO integrals that the
//! stored backend would discard with its individual AO-pair bounds.

use integral::{
    math::{
        am::cart_index,
        norm::cart_unit_factor,
        solid_harmonics::{c2s_matrix, monomial_to_raw_factor},
    },
    DirectBuffers, DirectContractor, DirectWorkspace, ShellKind,
};
use nalgebra::DMatrix;
use rayon::prelude::*;
use thiserror::Error;

use super::{numerical_error::NumericalError, spin::SpinMatrices};
use crate::{
    basis::gaussian::basis::Basis,
    cancellation::{CancellationToken, Cancelled},
    config::validated::PositiveFiniteF64,
};

/// Maximum angular momentum supported by the pinned integral release.
pub(crate) const MAX_L: u8 = 6;
// Bound the quadratic per-worker J/K storage independently of pool size.
const MAX_WORKERS: usize = 14;
// Pinned integral 0.4.3 OS/HGP cutoff on the effective primitive-pair prefactor.
const ENGINE_PRIMITIVE_CUTOFF: f64 = 1e-32;
// Maximum absolute error per RustiQ AO ERI due to the fixed upstream screen.
const PRIMITIVE_ERI_ERROR_LIMIT: f64 = 1e-18;

#[derive(Debug, Error)]
pub(crate) enum DirectSetupError {
    #[error("direct HF requires an estimated {required} bytes for one worker, exceeding the {budget}-byte budget")]
    MemoryBudgetExceeded { required: u128, budget: u64 },
    #[error(transparent)]
    Cancelled(#[from] Cancelled),
    #[error("experimental direct HF requires one Gaussian contraction per resolved shell (shell {shell})")]
    UnsupportedShell { shell: usize },
    #[error(
        "experimental direct HF supports angular momenta up to {MAX_L} (shell {shell} has l={l})"
    )]
    UnsupportedAngularMomentum { shell: usize, l: u8 },
    #[error("experimental direct HF cannot represent the primitive data in shell {shell}")]
    InvalidPrimitives { shell: usize },
    #[error(
        "experimental direct HF cannot bound the error from integral's fixed primitive-pair cutoff within tolerance for shell pair ({first}, {second})"
    )]
    UnsupportedPrimitiveScreening { first: usize, second: usize },
}

/// The upstream AO corresponding to a RustiQ AO and its multiplicative scale.
#[derive(Clone, Copy)]
pub(crate) struct Ao {
    pub(crate) index: usize,
    pub(crate) scale: f64,
}

struct ShellScreening {
    unit_weights: Vec<f64>,
    engine_cutoff: f64,
}

impl ShellScreening {
    fn new(
        shell_count: usize,
        aos: &[Ao],
        cutoff: Option<PositiveFiniteF64>,
        primitive_error: f64,
    ) -> Self {
        let engine_cutoff = cutoff.map_or(0.0, |cutoff| {
            let max_scale = aos.iter().fold(1.0_f64, |max, ao| max.max(ao.scale.abs()));
            let mut cutoff = cutoff.into_inner();
            if primitive_error > 0.0 {
                // Reserve room for the error in using a primitive-screened
                // Schwarz bound to decide whether to omit a whole quartet.
                cutoff = (cutoff - primitive_error).next_down().max(0.0);
            }
            if max_scale <= 1.0 {
                return cutoff;
            }
            // An AO ERI gains one scale per index. Convert the requested
            // cutoff with the largest possible quartet scale, rounding the
            // scale up and the engine cutoff down to favor retention.
            let pair_scale = (max_scale * max_scale).next_up();
            let quartet_scale = (pair_scale * pair_scale).next_up();
            (cutoff / quartet_scale).next_down().max(0.0)
        });
        Self {
            unit_weights: vec![1.0; shell_count * shell_count],
            engine_cutoff,
        }
    }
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

#[derive(Default)]
struct Channel {
    density: Vec<f64>,
    coulomb: Vec<f64>,
    exchange: Vec<f64>,
}

impl Channel {
    fn prepare(&mut self, density: &DMatrix<f64>, aos: &[Ao]) -> Result<(), NumericalError> {
        let n = aos.len();
        self.density.resize(n * n, 0.0);
        self.coulomb.resize(n * n, 0.0);
        self.exchange.resize(n * n, 0.0);
        self.coulomb.fill(0.0);
        self.exchange.fill(0.0);

        // If a RustiQ AO is s times an engine AO, the density sent to the
        // engine has a factor s on each index. The same factors transform J/K back.
        for (i, row) in aos.iter().enumerate() {
            for (j, col) in aos.iter().enumerate() {
                let value = density[(i, j)] * row.scale * col.scale;
                if !value.is_finite() {
                    return Err(NumericalError::NonFiniteValues {
                        values: "direct HF density",
                    });
                }
                self.density[row.index * n + col.index] = value;
            }
        }
        Ok(())
    }
}

struct Worker {
    workspace: DirectWorkspace,
    outputs: [(Vec<f64>, Vec<f64>); 2],
}

impl Worker {
    fn new() -> Self {
        Self {
            workspace: DirectWorkspace::new(),
            outputs: std::array::from_fn(|_| (Vec::new(), Vec::new())),
        }
    }
}

/// Owns prepared shell pairs and a bounded set of reusable workspaces.
pub(crate) struct DirectFockBuilder {
    plan: DirectContractor,
    workers: Vec<Worker>,
    aos: Vec<Ao>,
    screening: ShellScreening,
    channels: [Channel; 2],
}

impl DirectFockBuilder {
    /// `shell_cutoff` bounds individual AO ERIs omitted by the shell screen
    /// up to numerical precision. Fock and energy errors also depend on
    /// the density and the accumulation of omitted terms.
    #[cfg(test)]
    pub(crate) fn new(
        basis: &Basis,
        shell_cutoff: Option<PositiveFiniteF64>,
        token: CancellationToken<'_>,
    ) -> Result<Self, DirectSetupError> {
        Self::with_budget(basis, shell_cutoff, u64::MAX, token)
    }

    pub(crate) fn with_budget(
        basis: &Basis,
        shell_cutoff: Option<PositiveFiniteF64>,
        budget: u64,
        token: CancellationToken<'_>,
    ) -> Result<Self, DirectSetupError> {
        token.check()?;
        let workers = Self::admitted_workers(basis, budget)?;
        let (basis, aos, primitive_error) = convert_basis(basis, shell_cutoff, token)?;
        let screening =
            ShellScreening::new(basis.shells().len(), &aos, shell_cutoff, primitive_error);
        let plan = DirectContractor::new(&basis);
        token.check()?;
        let worker_count = workers.min(plan.bra_pairs().len().max(1));
        Ok(Self {
            plan,
            workers: (0..worker_count).map(|_| Worker::new()).collect(),
            aos,
            screening,
            channels: std::array::from_fn(|_| Channel::default()),
        })
    }

    // Admission estimate for the pinned engine. The caller-owned matrix
    // buffers have exact sizes. Upstream scratch and allocation overhead
    // are covered by conservative allowances rather than allocator quotas.
    fn admitted_workers(basis: &Basis, budget: u64) -> Result<usize, DirectSetupError> {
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
            return Err(DirectSetupError::MemoryBudgetExceeded { required, budget });
        }
        let max_workers = rayon::current_num_threads().min(MAX_WORKERS);
        Ok(((u128::from(budget) - shared) / worker).min(max_workers as u128) as usize)
    }

    pub(crate) fn primitive_screening_error(
        shells: &[integral::Shell],
        effective_coefficients: &[Vec<f64>],
        mut aos: &[Ao],
        shell_cutoff: Option<PositiveFiniteF64>,
        token: CancellationToken<'_>,
    ) -> Result<f64, DirectSetupError> {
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
                            return Err(DirectSetupError::UnsupportedPrimitiveScreening {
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
            return Err(DirectSetupError::UnsupportedPrimitiveScreening { first, second });
        }
        Ok(error)
    }

    pub(crate) fn restricted(
        &mut self,
        core: &DMatrix<f64>,
        density: &DMatrix<f64>,
        token: CancellationToken<'_>,
    ) -> Result<DMatrix<f64>, NumericalError> {
        Self::contract(
            &self.plan,
            &mut self.workers,
            &self.aos,
            &self.screening,
            std::array::from_mut(&mut self.channels[0]),
            [density],
            token,
        )?;
        let [channel, _] = &self.channels;
        self.fock(core, |i| channel.coulomb[i] - 0.5 * channel.exchange[i])
    }

    pub(crate) fn spin_resolved(
        &mut self,
        core: &DMatrix<f64>,
        density: &SpinMatrices,
        token: CancellationToken<'_>,
    ) -> Result<SpinMatrices, NumericalError> {
        Self::contract(
            &self.plan,
            &mut self.workers,
            &self.aos,
            &self.screening,
            &mut self.channels,
            [&density.alpha, &density.beta],
            token,
        )?;
        let [alpha, beta] = &self.channels;
        // J(Pα + Pβ) = J(Pα) + J(Pβ). Both channels contract the
        // same quartets because density-dependent screening is disabled.
        let coulomb = |i: usize| alpha.coulomb[i] + beta.coulomb[i];
        Ok(SpinMatrices::new(
            self.fock(core, |i| coulomb(i) - alpha.exchange[i])?,
            self.fock(core, |i| coulomb(i) - beta.exchange[i])?,
        ))
    }

    fn contract<const N: usize>(
        plan: &DirectContractor,
        workers: &mut [Worker],
        aos: &[Ao],
        screening: &ShellScreening,
        channels: &mut [Channel; N],
        densities: [&DMatrix<f64>; N],
        token: CancellationToken<'_>,
    ) -> Result<(), NumericalError> {
        token.check()?;
        for (channel, density) in channels.iter_mut().zip(densities) {
            channel.prepare(density, aos)?;
        }
        let densities: [&[f64]; N] = std::array::from_fn(|i| channels[i].density.as_slice());
        // Unit weights disable density-dependent screening. integral still
        // skips bra shell pairs with zero Schwarz bounds at zero threshold.
        let worker_count = workers.len();
        workers.par_iter_mut().enumerate().try_for_each(
            |(worker_index, worker)| -> Result<(), Cancelled> {
                token.check()?;
                for (j, k) in &mut worker.outputs[..N] {
                    j.resize(aos.len() * aos.len(), 0.0);
                    k.resize(aos.len() * aos.len(), 0.0);
                    j.fill(0.0);
                    k.fill(0.0);
                }
                let mut output_iter = worker.outputs[..N].iter_mut();
                let mut outputs: [DirectBuffers<'_>; N] = std::array::from_fn(|_| {
                    let (j, k) = output_iter.next().expect("one output per channel");
                    DirectBuffers {
                        coulomb: j,
                        exchange: Some(k),
                    }
                });
                for &bra in plan
                    .bra_pairs()
                    .iter()
                    .skip(worker_index)
                    .step_by(worker_count)
                {
                    token.check()?;
                    plan.accumulate_bra_pair(
                        &mut worker.workspace,
                        bra,
                        &densities,
                        &[screening.unit_weights.as_slice(); N],
                        screening.engine_cutoff,
                        true,
                        &mut outputs,
                    );
                }
                token.check()
            },
        )?;
        for worker in workers {
            token.check()?;
            for (channel, (j, k)) in channels.iter_mut().zip(&worker.outputs[..N]) {
                for ((total_j, total_k), (&j, &k)) in channel
                    .coulomb
                    .iter_mut()
                    .zip(&mut channel.exchange)
                    .zip(j.iter().zip(k))
                {
                    *total_j += j;
                    *total_k += k;
                }
            }
        }
        token.check()?;
        if channels
            .iter()
            .flat_map(|channel| channel.coulomb.iter().chain(&channel.exchange))
            .any(|value| !value.is_finite())
        {
            return Err(NumericalError::NonFiniteValues {
                values: "direct HF J/K matrices",
            });
        }
        Ok(())
    }

    fn fock(
        &self,
        core: &DMatrix<f64>,
        correction: impl Fn(usize) -> f64,
    ) -> Result<DMatrix<f64>, NumericalError> {
        let n = self.aos.len();
        let fock = DMatrix::from_fn(n, n, |i, j| {
            let (i, j) = (i.max(j), i.min(j));
            let (row, col) = (self.aos[i], self.aos[j]);
            core[(i, j)] + row.scale * col.scale * correction(row.index * n + col.index)
        });
        if fock.iter().any(|value| !value.is_finite()) {
            return Err(NumericalError::NonFiniteValues {
                values: "direct HF Fock matrix",
            });
        }
        Ok(fock)
    }
}

pub(crate) fn convert_basis(
    basis: &Basis,
    shell_cutoff: Option<PositiveFiniteF64>,
    token: CancellationToken<'_>,
) -> Result<(integral::Basis, Vec<Ao>, f64), DirectSetupError> {
    let mut shells = Vec::with_capacity(basis.shells.len());
    let mut effective_coefficients = Vec::with_capacity(basis.shells.len());
    let mut aos = Vec::with_capacity(basis.nbasis());
    for (shell, source) in basis.shells.iter().enumerate() {
        token.check()?;
        // Basis::try_load splits general and combined sp shells into
        // separate contractions. A portable AO snapshot has no such shells.
        let [contraction] = source.contr.as_slice() else {
            return Err(DirectSetupError::UnsupportedShell { shell });
        };
        if contraction.l > MAX_L {
            return Err(DirectSetupError::UnsupportedAngularMomentum {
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
        .map_err(|_| DirectSetupError::InvalidPrimitives { shell })?;

        let mut effective_coeffs = Vec::with_capacity(converted.n_prim());
        for p in 0..converted.n_prim() {
            let effective = converted.primitive_coeff(p);
            if !effective.is_finite() || (effective == 0.0 && converted.coefficients()[p] != 0.0) {
                return Err(DirectSetupError::InvalidPrimitives { shell });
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

    let primitive_error = DirectFockBuilder::primitive_screening_error(
        &shells,
        &effective_coefficients,
        &aos,
        shell_cutoff,
        token,
    )?;
    Ok((integral::Basis::new(shells), aos, primitive_error))
}

#[cfg(test)]
mod tests {
    use approx::assert_abs_diff_eq;
    use integral::engine::os_eri::{surviving_pair_count, ShellRef};
    use nalgebra::{Point3, Rotation3};

    use super::*;
    use crate::{
        basis::gaussian::{contraction::Contraction, shell::Shell},
        cancellation::CancellationTokenSource,
        eri::{electron_repulsion_ints_with_threshold, CompactEri},
    };

    const TOLERANCE: f64 = 2.0e-10;

    fn shell(
        l: u8,
        pure: bool,
        center: Point3<f64>,
        exponents: Vec<f64>,
        coeff: Vec<f64>,
    ) -> Shell {
        Shell::new(exponents, vec![Contraction::new(l, pure, coeff)], center)
    }

    fn density(n: usize, phase: f64) -> DMatrix<f64> {
        DMatrix::from_fn(n, n, |i, j| {
            let triangular = i.max(j) * (i.max(j) + 1) / 2 + i.min(j);
            (phase + f64::from(u32::try_from(triangular).expect("small test matrix"))).sin() * 0.3
        })
    }

    // Use all ordered AO indices from the native ERI engine. This reference
    // shares neither quartet scatter nor density/Fock construction with direct HF.
    fn reference_jk(eri: &CompactEri, p: &DMatrix<f64>) -> (DMatrix<f64>, DMatrix<f64>) {
        let n = p.nrows();
        let mut j = DMatrix::zeros(n, n);
        let mut k = DMatrix::zeros(n, n);
        for a in 0..n {
            for b in 0..n {
                for c in 0..n {
                    for d in 0..n {
                        j[(a, b)] += eri[(a, b, c, d)] * p[(c, d)];
                        k[(a, b)] += eri[(a, c, b, d)] * p[(c, d)];
                    }
                }
            }
        }
        (j, k)
    }

    fn assert_channel(
        builder: &DirectFockBuilder,
        channel: &Channel,
        j: &DMatrix<f64>,
        k: &DMatrix<f64>,
    ) {
        let n = builder.aos.len();
        for (i, row) in builder.aos.iter().enumerate() {
            for (p, col) in builder.aos.iter().enumerate() {
                let index = row.index * n + col.index;
                let scale = row.scale * col.scale;
                assert_abs_diff_eq!(
                    channel.coulomb[index] * scale,
                    j[(i, p)],
                    epsilon = TOLERANCE
                );
                assert_abs_diff_eq!(
                    channel.exchange[index] * scale,
                    k[(i, p)],
                    epsilon = TOLERANCE
                );
            }
        }
    }

    fn assert_jk_and_fock_against(
        basis: &Basis,
        shell_cutoff: Option<PositiveFiniteF64>,
        eri: &CompactEri,
    ) {
        let token = CancellationToken::never();
        let mut builder = DirectFockBuilder::new(basis, shell_cutoff, token).unwrap();
        let n = basis.nbasis();
        let core = density(n, 2.5);
        let spin = SpinMatrices::new(density(n, 0.7), density(n, 1.8));

        let (j_alpha, k_alpha) = reference_jk(eri, &spin.alpha);
        let (j_beta, k_beta) = reference_jk(eri, &spin.beta);
        let (j_total, _) = reference_jk(eri, &(&spin.alpha + &spin.beta));
        let fock = builder.spin_resolved(&core, &spin, token).unwrap();
        assert_channel(&builder, &builder.channels[0], &j_alpha, &k_alpha);
        assert_channel(&builder, &builder.channels[1], &j_beta, &k_beta);
        assert_abs_diff_eq!(fock.alpha, &core + &j_total - k_alpha, epsilon = TOLERANCE);
        assert_abs_diff_eq!(fock.beta, &core + j_total - k_beta, epsilon = TOLERANCE);

        // A new density exercises buffer reuse after spin-resolved construction.
        let restricted = density(n, -0.5);
        let (j, k) = reference_jk(eri, &restricted);
        let fock = builder.restricted(&core, &restricted, token).unwrap();
        assert_channel(&builder, &builder.channels[0], &j, &k);
        assert_abs_diff_eq!(fock, core + j - 0.5 * k, epsilon = TOLERANCE);
    }

    fn assert_jk_and_fock(basis: &Basis) {
        let eri = electron_repulsion_ints_with_threshold(basis, None).unwrap();
        assert_jk_and_fock_against(basis, None, &eri);
    }

    #[test]
    fn shell_screening_matches_native_shell_block_reference() {
        let basis = Basis::new(vec![
            shell(2, false, Point3::origin(), vec![0.75], vec![1.0]),
            shell(0, false, Point3::new(4.0, 0.5, 0.5), vec![0.6], vec![1.0]),
        ]);
        let cutoff = PositiveFiniteF64::try_new(0.9).unwrap();
        let n = basis.nbasis();
        let mut eri = electron_repulsion_ints_with_threshold(&basis, None).unwrap();
        // Only xy, xz, and yz in this fixture acquire a factor of sqrt(3).
        let scale = |i: usize| {
            if basis.angular_momenta[i].iter().filter(|&&l| l == 1).count() == 2 {
                3.0_f64.sqrt()
            } else {
                1.0
            }
        };
        let mut shell_bounds = [[0.0_f64; 2]; 2];
        for i in 0..n {
            for j in 0..n {
                let [si, sj] = [basis.shell_ids[i], basis.shell_ids[j]];
                let bound = eri[(i, j, i, j)].sqrt() / (scale(i) * scale(j));
                shell_bounds[si][sj] = shell_bounds[si][sj].max(bound);
            }
        }
        let bound = |i: usize, j: usize| shell_bounds[basis.shell_ids[i]][basis.shell_ids[j]];
        let engine_cutoff = cutoff.into_inner() / 9.0;
        // The d self block survives the converted cutoff and would be
        // discarded if the cutoff were passed to integral without conversion.
        assert!((engine_cutoff..cutoff.into_inner()).contains(&shell_bounds[0][0].powi(2)));
        let mut screened_nonzero = false;
        {
            let mut reference = eri.try_make_mut(crate::config::MemoryLimit::Auto).unwrap();
            for i in 0..n {
                for j in 0..n {
                    for k in 0..n {
                        for l in 0..n {
                            if bound(i, j) * bound(k, l) < engine_cutoff {
                                let value = &mut reference[(i, j, k, l)];
                                assert!(value.abs() < cutoff.into_inner());
                                screened_nonzero |= value.abs() > TOLERANCE;
                                *value = 0.0;
                            }
                        }
                    }
                }
            }
        }
        assert!(screened_nonzero);
        assert_jk_and_fock_against(&basis, Some(cutoff), &eri);
    }

    #[test]
    fn cartesian_polarized_jk_matches_native() {
        let basis = Basis::new(vec![
            shell(0, false, Point3::origin(), vec![0.4, 1.7], vec![0.9, -0.2]),
            shell(1, false, Point3::new(0.7, -0.2, 0.4), vec![0.6], vec![1.0]),
            shell(2, false, Point3::new(0.1, 0.5, 0.8), vec![0.75], vec![1.0]),
        ]);
        assert_jk_and_fock(&basis);
    }

    #[test]
    fn rotated_spherical_df_jk_matches_native() {
        let rotation = Rotation3::from_euler_angles(0.37, -0.59, 0.81);
        let basis = Basis::new(vec![
            shell(1, true, Point3::origin(), vec![0.91], vec![1.0]),
            shell(
                2,
                true,
                rotation * Point3::new(0.0, 0.0, 0.9),
                vec![0.3, 0.8],
                vec![0.7, 0.4],
            ),
            shell(
                3,
                true,
                rotation * Point3::new(0.4, 0.0, 0.2),
                vec![0.53],
                vec![1.0],
            ),
        ]);
        assert_jk_and_fock(&basis);
    }

    #[test]
    fn rejects_unsupported_angular_momentum_before_plan_construction() {
        let basis = Basis::new(vec![shell(7, true, Point3::origin(), vec![0.8], vec![1.0])]);
        assert!(matches!(
            DirectFockBuilder::new(&basis, None, CancellationToken::never()),
            Err(DirectSetupError::UnsupportedAngularMomentum { shell: 0, l: 7 })
        ));
    }

    #[test]
    fn rejects_diffuse_p_and_d_shells_in_either_order() {
        let p = shell(1, false, Point3::origin(), vec![1e-13], vec![1.0]);
        let d = shell(
            2,
            false,
            Point3::new(0.7, -0.2, 0.4),
            vec![1e-13],
            vec![1.0],
        );
        for shells in [vec![p.clone(), d.clone()], vec![d, p]] {
            let basis = Basis::new(shells);
            let eri = electron_repulsion_ints_with_threshold(&basis, None).unwrap();
            assert!(eri[(0, 0, 0, 0)] > 1e-8);
            assert!(matches!(
                DirectFockBuilder::new(&basis, None, CancellationToken::never()),
                Err(DirectSetupError::UnsupportedPrimitiveScreening { .. })
            ));
        }
    }

    #[test]
    fn accepts_partially_and_fully_screened_far_shell_pairs() {
        let basis = Basis::new(vec![
            shell(0, false, Point3::origin(), vec![1.0, 0.1], vec![1.0, 1.0]),
            shell(0, false, Point3::new(15.0, 0.0, 0.0), vec![1.0], vec![1.0]),
            shell(2, true, Point3::new(0.0, 50.0, 0.0), vec![1.0], vec![1.0]),
        ]);
        let exps = [1.0, 0.1];
        let coeffs = basis.shells[0].contr[0].coeff.as_slice();
        let effective = std::array::from_fn::<_, 2, _>(|i| {
            coeffs[i] * integral::math::norm::shell_norm(exps[i], 0)
        });
        let contracted = ShellRef {
            center: [0.0; 3],
            l: 0,
            exps: &exps,
            coeffs: &effective,
        };
        let tight = ShellRef {
            center: [15.0, 0.0, 0.0],
            l: 0,
            exps: &[1.0],
            coeffs: &[integral::math::norm::shell_norm(1.0, 0)],
        };
        let far = ShellRef {
            center: [0.0, 50.0, 0.0],
            l: 2,
            exps: &[1.0],
            coeffs: &[integral::math::norm::shell_norm(1.0, 2)],
        };
        assert_eq!(surviving_pair_count(tight, contracted), 1);
        assert_eq!(surviving_pair_count(far, contracted), 0);

        assert_jk_and_fock(&basis);
        // A requested cutoff below the certified primitive error is rejected.
        let cutoff = PositiveFiniteF64::try_new(1e-80).unwrap();
        assert!(matches!(
            DirectFockBuilder::new(&basis, Some(cutoff), CancellationToken::never()),
            Err(DirectSetupError::UnsupportedPrimitiveScreening {
                first: 1,
                second: 0
            })
        ));
    }

    #[test]
    fn rejects_partial_screening_when_diffuse_pair_is_significant() {
        let center = Point3::origin();
        let basis = Basis::new(vec![
            shell(2, true, center, vec![1.0, 1e-13], vec![1.0, 1.0]),
            shell(1, false, center, vec![1e-13], vec![1.0]),
        ]);
        let eri = electron_repulsion_ints_with_threshold(&basis, None).unwrap();
        assert!(eri[(0, 0, 0, 0)] > 1e-2);
        assert!(eri[(5, 5, 5, 5)] > 1e-8);
        assert!(matches!(
            DirectFockBuilder::new(&basis, None, CancellationToken::never()),
            Err(DirectSetupError::UnsupportedPrimitiveScreening { .. })
        ));
    }

    #[test]
    fn david_302_cc_pvdz_direct_setup_accepts_geometry() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let geometry = crate::molecules::Geometry::from_file(
            std::fs::File::open(root.join("samples/david-302/molecule.xyz")).unwrap(),
        )
        .unwrap();
        let mut molecule = crate::molecules::Molecule::new_unchecked(
            geometry,
            crate::molecules::Units::Angstrom,
            0,
            std::num::NonZeroU8::MIN,
        );
        molecule.convert_to(crate::molecules::Units::Bohr);
        let file = crate::basis::BasisFile::from_reader(
            std::fs::File::open(root.join("tests/data/reference/RustiQ/basis_sets/cc-pvdz.json"))
                .unwrap(),
        )
        .unwrap();
        let basis = Basis::try_load(&file, molecule.geometry()).unwrap();
        DirectFockBuilder::new(
            &basis,
            Some(PositiveFiniteF64::try_new(1e-12).unwrap()),
            CancellationToken::never(),
        )
        .unwrap();
    }

    #[test]
    fn standard_and_augmented_basis_jk_match_native() {
        let geometry = crate::test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        for name in ["cc-pvdz", "def2-tzvpd"] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/data/reference/RustiQ/basis_sets")
                .join(format!("{name}.json"));
            let file =
                crate::basis::BasisFile::from_reader(std::fs::File::open(path).unwrap()).unwrap();
            let basis = Basis::try_load(&file, &geometry).unwrap();
            assert_jk_and_fock(&basis);
        }
    }

    #[test]
    fn accepts_primitives_with_exactly_zero_coefficients() {
        let basis = Basis::new(vec![shell(
            2,
            false,
            Point3::origin(),
            vec![0.8, 1e-13],
            vec![1.0, 0.0],
        )]);
        assert_jk_and_fock(&basis);
    }

    #[test]
    fn bounded_workers_match_reference_and_reuse_buffers() {
        let basis = Basis::new(vec![
            shell(0, false, Point3::origin(), vec![0.8], vec![1.0]),
            shell(1, false, Point3::new(0.5, 0.1, 0.2), vec![0.7], vec![1.0]),
            shell(0, false, Point3::new(-0.4, 0.3, 0.6), vec![0.9], vec![1.0]),
            shell(0, false, Point3::new(0.2, -0.5, 0.1), vec![0.6], vec![1.0]),
        ]);
        let eri = electron_repulsion_ints_with_threshold(&basis, None).unwrap();
        for threads in [1, 4, MAX_WORKERS + 1] {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap();
            pool.install(|| {
                assert_jk_and_fock_against(&basis, None, &eri);
                let token = CancellationToken::never();
                let mut builder = DirectFockBuilder::new(&basis, None, token).unwrap();
                assert_eq!(
                    builder.workers.len(),
                    threads.min(MAX_WORKERS).min(builder.plan.bra_pairs().len())
                );
                let p = density(basis.nbasis(), 0.5);
                let spin = SpinMatrices::new(p.clone(), p.clone());
                builder.spin_resolved(&p, &spin, token).unwrap();
                let buffers: Vec<_> = builder
                    .workers
                    .iter()
                    .map(|worker| {
                        worker
                            .outputs
                            .each_ref()
                            .map(|(j, k)| (j.as_ptr(), k.as_ptr()))
                    })
                    .collect();
                builder.spin_resolved(&p, &spin, token).unwrap();
                for (worker, expected) in builder.workers.iter().zip(buffers) {
                    assert_eq!(
                        worker
                            .outputs
                            .each_ref()
                            .map(|(j, k)| (j.as_ptr(), k.as_ptr())),
                        expected
                    );
                }
                let source = CancellationTokenSource::new();
                source.cancel();
                assert!(matches!(
                    builder.restricted(&p, &p, source.token()),
                    Err(NumericalError::Cancelled(_))
                ));
                let result = builder.restricted(&p, &p, token).unwrap();
                let (j, k) = reference_jk(&eri, &p);
                assert_abs_diff_eq!(result, &p + j - 0.5 * k, epsilon = TOLERANCE);
            });
        }
    }

    #[test]
    fn rejects_restricted_fock_overflow_after_adding_core() {
        let token = CancellationToken::never();
        let basis = Basis::new(vec![shell(
            0,
            false,
            Point3::origin(),
            vec![0.5],
            vec![1.0],
        )]);
        let mut builder = DirectFockBuilder::new(&basis, None, token).unwrap();
        let core = DMatrix::from_element(1, 1, f64::MAX);
        let density = DMatrix::from_element(1, 1, f64::MAX / 2.0);
        assert!(matches!(
            builder.restricted(&core, &density, token),
            Err(NumericalError::NonFiniteValues {
                values: "direct HF Fock matrix"
            })
        ));
    }

    #[test]
    fn rejects_spin_fock_overflow_when_combining_channels() {
        let token = CancellationToken::never();
        let basis = Basis::new(vec![shell(
            0,
            false,
            Point3::origin(),
            vec![0.5],
            vec![1.0],
        )]);
        let mut builder = DirectFockBuilder::new(&basis, None, token).unwrap();
        let core = DMatrix::zeros(1, 1);
        let density = SpinMatrices::new(
            DMatrix::from_element(1, 1, 0.75 * f64::MAX),
            DMatrix::from_element(1, 1, 0.75 * f64::MAX),
        );
        assert!(matches!(
            builder.spin_resolved(&core, &density, token),
            Err(NumericalError::NonFiniteValues {
                values: "direct HF Fock matrix"
            })
        ));
    }

    #[test]
    fn rejects_overflow_in_beta_fock_when_alpha_is_finite() {
        let token = CancellationToken::never();
        let basis = Basis::new(vec![shell(
            0,
            false,
            Point3::origin(),
            vec![0.5],
            vec![1.0],
        )]);
        let mut builder = DirectFockBuilder::new(&basis, None, token).unwrap();
        let core = DMatrix::from_element(1, 1, f64::MAX);
        let density = SpinMatrices::new(
            DMatrix::from_element(1, 1, f64::MAX / 2.0),
            DMatrix::zeros(1, 1),
        );
        // For one AO, alpha exchange cancels the entire Coulomb correction.
        assert!(matches!(
            builder.spin_resolved(&core, &density, token),
            Err(NumericalError::NonFiniteValues {
                values: "direct HF Fock matrix"
            })
        ));
    }

    #[test]
    fn observes_cancellation_during_setup_and_contraction() {
        let basis = Basis::new(vec![shell(
            0,
            false,
            Point3::origin(),
            vec![0.8],
            vec![1.0],
        )]);
        let mut builder = DirectFockBuilder::new(&basis, None, CancellationToken::never()).unwrap();
        let source = CancellationTokenSource::new();
        source.cancel();
        assert!(matches!(
            DirectFockBuilder::new(&basis, None, source.token()),
            Err(DirectSetupError::Cancelled(_))
        ));
        let p = DMatrix::identity(1, 1);
        assert!(matches!(
            builder.restricted(&p, &p, source.token()),
            Err(NumericalError::Cancelled(_))
        ));
    }
}
