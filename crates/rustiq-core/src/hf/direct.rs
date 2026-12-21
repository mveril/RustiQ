//! Experimental shell-direct J/K adapter for integral 0.4.3.
//!
//! The optional direct cutoff screens whole shell quartets using a
//! density-independent Schwarz bound. It can retain AO integrals that the
//! stored backend would discard with its individual AO-pair bounds.

pub(crate) use crate::integral_adapter::IntegralAdapterError;
use crate::integral_adapter::{adapt_basis, admitted_workers, Ao};
use integral::{DirectBuffers, DirectContractor, DirectWorkspace};
use nalgebra::DMatrix;
use rayon::prelude::*;

use super::{numerical_error::NumericalError, spin::SpinMatrices};
use crate::{
    basis::gaussian::basis::Basis,
    cancellation::{CancellationToken, Cancelled},
    config::validated::PositiveFiniteF64,
};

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
    ) -> Result<Self, IntegralAdapterError> {
        Self::with_budget(basis, shell_cutoff, u64::MAX, token)
    }

    pub(crate) fn with_budget(
        basis: &Basis,
        shell_cutoff: Option<PositiveFiniteF64>,
        budget: u64,
        token: CancellationToken<'_>,
    ) -> Result<Self, IntegralAdapterError> {
        token.check()?;
        let workers = admitted_workers(basis, budget)?;
        let adapted = adapt_basis(basis, shell_cutoff, token)?;
        let aos = adapted.aos;
        let primitive_error = adapted.primitive_error;
        let screening = ShellScreening::new(
            adapted.basis.shells().len(),
            &aos,
            shell_cutoff,
            primitive_error,
        );
        let plan = DirectContractor::new(&adapted.basis);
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

#[cfg(test)]
mod tests {
    use crate::integral_adapter::MAX_WORKERS;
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

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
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

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn cartesian_polarized_jk_matches_native() {
        let basis = Basis::new(vec![
            shell(0, false, Point3::origin(), vec![0.4, 1.7], vec![0.9, -0.2]),
            shell(1, false, Point3::new(0.7, -0.2, 0.4), vec![0.6], vec![1.0]),
            shell(2, false, Point3::new(0.1, 0.5, 0.8), vec![0.75], vec![1.0]),
        ]);
        assert_jk_and_fock(&basis);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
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

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn rejects_unsupported_angular_momentum_before_plan_construction() {
        let basis = Basis::new(vec![shell(7, true, Point3::origin(), vec![0.8], vec![1.0])]);
        assert!(matches!(
            DirectFockBuilder::new(&basis, None, CancellationToken::never()),
            Err(IntegralAdapterError::UnsupportedAngularMomentum { shell: 0, l: 7 })
        ));
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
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
            #[cfg(not(feature = "experimental-stored-integral"))]
            {
                let eri = electron_repulsion_ints_with_threshold(&basis, None).unwrap();
                assert!(eri[(0, 0, 0, 0)] > 1e-8);
            }
            assert!(matches!(
                DirectFockBuilder::new(&basis, None, CancellationToken::never()),
                Err(IntegralAdapterError::UnsupportedPrimitiveScreening { .. })
            ));
        }
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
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
            Err(IntegralAdapterError::UnsupportedPrimitiveScreening {
                first: 1,
                second: 0
            })
        ));
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn rejects_partial_screening_when_diffuse_pair_is_significant() {
        let center = Point3::origin();
        let basis = Basis::new(vec![
            shell(2, true, center, vec![1.0, 1e-13], vec![1.0, 1.0]),
            shell(1, false, center, vec![1e-13], vec![1.0]),
        ]);
        #[cfg(not(feature = "experimental-stored-integral"))]
        {
            let eri = electron_repulsion_ints_with_threshold(&basis, None).unwrap();
            assert!(eri[(0, 0, 0, 0)] > 1e-2);
            assert!(eri[(5, 5, 5, 5)] > 1e-8);
        }
        assert!(matches!(
            DirectFockBuilder::new(&basis, None, CancellationToken::never()),
            Err(IntegralAdapterError::UnsupportedPrimitiveScreening { .. })
        ));
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn david_302_cc_pvdz_direct_setup_accepts_geometry() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let geometry_path = root.join("samples/chorismic-acid/cc-pvdz/molecule.xyz");
        let geometry =
            crate::molecules::Geometry::from_file(std::fs::File::open(geometry_path).unwrap())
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

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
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

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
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

    #[cfg_attr(target_family = "wasm", ignore = "Requires native threads or panic unwinding")]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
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

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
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

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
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

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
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

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Scientific runtime or fixture portability pending (#336)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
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
            Err(IntegralAdapterError::Cancelled(_))
        ));
        let p = DMatrix::identity(1, 1);
        assert!(matches!(
            builder.restricted(&p, &p, source.token()),
            Err(NumericalError::Cancelled(_))
        ));
    }
}
