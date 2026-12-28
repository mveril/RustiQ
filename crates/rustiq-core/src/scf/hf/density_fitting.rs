//! Coulomb metric density fitting for the Coulomb and exchange operators.

use nalgebra::{linalg::SymmetricEigen, DMatrix};
use rayon::prelude::*;
use thiserror::Error;

use super::{numerical_error::NumericalError, spin::SpinMatrices};
use crate::{
    basis::gaussian::basis::Basis,
    calculation::EriProgress,
    cancellation::{CancellationToken, Cancelled},
    eri::with_eri_progress,
    integral_adapter::{
        adapt_auxiliary_basis, adapt_basis, AdaptedBasis, Ao, IntegralAdapterError, MAX_WORKERS,
    },
};

pub(crate) const METRIC_RELATIVE_CUTOFF: f64 = 1e-10;

/// Failures while constructing the Coulomb metric and fitting factors.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum DensityFittingError {
    #[error(transparent)]
    Cancelled(#[from] Cancelled),
    #[error("could not adapt density fitting basis: {0}")]
    Basis(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error(
        "density fitting needs an estimated {required} bytes, exceeding the {budget}-byte budget"
    )]
    MemoryBudget { required: u128, budget: u64 },
    #[error("auxiliary Coulomb metric is nonfinite, indefinite, or has no retained eigenvectors")]
    InvalidMetric,
    #[error("density fitting integrals contain nonfinite values")]
    NonFiniteIntegrals,
}

/// Each column contains one symmetric AO matrix in RustiQ AO order.
pub(crate) struct DensityFittedFockBuilder {
    factors: DMatrix<f64>,
    parallel_worker_limit: usize,
}

impl DensityFittedFockBuilder {
    pub(crate) fn new(
        basis: &Basis,
        auxiliary: &Basis,
        budget: u64,
        token: CancellationToken<'_>,
        progress: Option<&mut dyn FnMut(EriProgress)>,
    ) -> Result<Self, DensityFittingError> {
        token.check()?;
        let plan = DensityFittingPlan::admit(basis, auxiliary, budget)?;
        let adapt_error = |error| match error {
            IntegralAdapterError::Cancelled(cancelled) => DensityFittingError::Cancelled(cancelled),
            other => DensityFittingError::Basis(Box::new(other)),
        };
        let main = adapt_basis(basis, None, token).map_err(adapt_error)?;
        let aux = adapt_auxiliary_basis(auxiliary, token).map_err(adapt_error)?;
        let shells = main.basis.shells().len();
        let total = shells * (shells + 1) / 2;
        let factors = with_eri_progress(total, progress, |advance| {
            let whitening = metric_whitening(&aux, token)?;
            let workers = if plan.preparation_worker_limit == 1 {
                1
            } else {
                rayon::current_num_threads().min(plan.preparation_worker_limit)
            };
            build_factors(&main, &aux, &whitening, workers, token, advance)
        })?;
        Ok(Self {
            factors,
            parallel_worker_limit: plan.contraction_worker_limit,
        })
    }

    pub(crate) fn restricted(
        &mut self,
        core: &DMatrix<f64>,
        density: &DMatrix<f64>,
        token: CancellationToken<'_>,
    ) -> Result<DMatrix<f64>, NumericalError> {
        self.contract(core, [density], 0.5, token)
            .map(|[fock]| fock)
    }

    pub(crate) fn spin_resolved(
        &mut self,
        core: &DMatrix<f64>,
        density: &SpinMatrices,
        token: CancellationToken<'_>,
    ) -> Result<SpinMatrices, NumericalError> {
        self.contract(core, [&density.alpha, &density.beta], 1.0, token)
            .map(|[alpha, beta]| SpinMatrices::new(alpha, beta))
    }

    fn contract<const N: usize>(
        &self,
        core: &DMatrix<f64>,
        densities: [&DMatrix<f64>; N],
        exchange_scale: f64,
        token: CancellationToken<'_>,
    ) -> Result<[DMatrix<f64>; N], NumericalError> {
        // Small matrices do not justify Rayon scheduling or reduction.
        let workers = if core.nrows() < 32 {
            1
        } else {
            rayon::current_num_threads().min(self.parallel_worker_limit)
        };
        self.contract_with_workers(core, densities, exchange_scale, token, workers)
    }

    fn contract_with_workers<const N: usize>(
        &self,
        core: &DMatrix<f64>,
        densities: [&DMatrix<f64>; N],
        exchange_scale: f64,
        token: CancellationToken<'_>,
        workers: usize,
    ) -> Result<[DMatrix<f64>; N], NumericalError> {
        token.check()?;
        let n = core.nrows();
        let workers = workers.min(self.factors.ncols());
        let mut focks = std::array::from_fn(|_| core.clone());
        if workers <= 1 {
            Self::accumulate(
                self.factors.as_slice(),
                &mut focks,
                densities,
                exchange_scale,
                token,
            )?;
        } else {
            let block_size = self.factors.ncols().div_ceil(workers) * self.factors.nrows();
            let partials: Vec<_> = self
                .factors
                .as_slice()
                .par_chunks(block_size)
                .map(|block| {
                    let mut partial = std::array::from_fn(|_| DMatrix::zeros(n, n));
                    Self::accumulate(block, &mut partial, densities, exchange_scale, token)?;
                    Ok::<_, NumericalError>(partial)
                })
                .collect();
            // The indexed chunks are collected in factor order. Keep the
            // reduction independent of which Rayon thread finished first.
            for partial in partials {
                token.check()?;
                for (fock, contribution) in focks.iter_mut().zip(partial?) {
                    *fock += contribution;
                }
            }
        }
        token.check()?;
        for fock in &mut focks {
            if !fock.iter().all(|value| value.is_finite()) {
                return Err(NumericalError::NonFiniteValues {
                    values: "density fitted Fock matrix",
                });
            }
            // Matrix multiplication can round the two triangles differently.
            for j in 0..n {
                for i in j + 1..n {
                    let symmetric = fock[(i, j)].midpoint(fock[(j, i)]);
                    fock[(i, j)] = symmetric;
                    fock[(j, i)] = symmetric;
                }
            }
        }
        Ok(focks)
    }

    fn accumulate<const N: usize>(
        factors: &[f64],
        focks: &mut [DMatrix<f64>; N],
        densities: [&DMatrix<f64>; N],
        exchange_scale: f64,
        token: CancellationToken<'_>,
    ) -> Result<(), NumericalError> {
        token.check()?;
        let n = focks[0].nrows();
        let mut intermediate = DMatrix::zeros(n, n);
        for values in factors.chunks_exact(n * n) {
            token.check()?;
            let factor = nalgebra::DMatrixView::from_slice(values, n, n);
            let charge = densities
                .iter()
                .map(|density| factor.dot(*density))
                .sum::<f64>();
            for (fock, density) in focks.iter_mut().zip(densities) {
                for (value, coefficient) in fock.iter_mut().zip(factor.iter()) {
                    *value += charge * coefficient;
                }
                intermediate.gemm(1.0, &factor, density, 0.0);
                fock.gemm(-exchange_scale, &intermediate, &factor, 1.0);
            }
        }
        Ok(())
    }
}

fn metric_whitening(
    aux: &AdaptedBasis,
    token: CancellationToken<'_>,
) -> Result<DMatrix<f64>, DensityFittingError> {
    let n = aux.aos.len();
    let raw = cancellable_metric(&aux.basis, token, || {})?;
    let metric = DMatrix::from_fn(n, n, |i, j| {
        let (p, q) = (aux.aos[i], aux.aos[j]);
        raw[p.index * n + q.index] * p.scale * q.scale
    });
    drop(raw);
    if n == 0 || !metric.iter().all(|value| value.is_finite()) {
        return Err(DensityFittingError::InvalidMetric);
    }
    let eig = SymmetricEigen::try_new(metric, f64::EPSILON, 100 * n)
        .ok_or(DensityFittingError::InvalidMetric)?;
    token.check()?;
    let max = eig.eigenvalues.max();
    let cutoff = max * METRIC_RELATIVE_CUTOFF;
    if max <= 0.0
        || eig
            .eigenvalues
            .iter()
            .any(|&value| !value.is_finite() || value < -cutoff)
    {
        return Err(DensityFittingError::InvalidMetric);
    }
    let columns = eig
        .eigenvalues
        .iter()
        .enumerate()
        .filter(|&(_, &value)| value > cutoff)
        .map(|(index, value)| (index, value.sqrt().recip()))
        .collect::<Vec<_>>();
    Ok(DMatrix::from_fn(n, columns.len(), |row, col| {
        let (index, scale) = columns[col];
        eig.eigenvectors[(row, index)] * scale
    }))
}

fn cancellable_metric(
    basis: &integral::Basis,
    token: CancellationToken<'_>,
    mut after_block: impl FnMut(),
) -> Result<Vec<f64>, DensityFittingError> {
    let shells = basis.shells();
    let offsets = shell_offsets(basis);
    let n = basis.nao();
    let mut result = vec![0.0; n * n];
    for (p, shell_p) in shells.iter().enumerate() {
        for (q, shell_q) in shells.iter().enumerate().take(p + 1) {
            token.check()?;
            let np = shell_p.n_func();
            let nq = shell_q.n_func();
            let block_basis = if p == q {
                integral::Basis::new(vec![shell_p.clone()])
            } else {
                integral::Basis::new(vec![shell_p.clone(), shell_q.clone()])
            };
            let block = block_basis.eri_2c();
            let block_n = if p == q { np } else { np + nq };
            let q_offset = if p == q { 0 } else { np };
            for a in 0..np {
                for b in 0..nq {
                    let value = block[a * block_n + q_offset + b];
                    result[(offsets[p] + a) * n + offsets[q] + b] = value;
                    result[(offsets[q] + b) * n + offsets[p] + a] = value;
                }
            }
            after_block();
        }
    }
    token.check()?;
    Ok(result)
}

fn inverse_map(basis: &AdaptedBasis) -> Vec<Ao> {
    let mut inverse = vec![
        Ao {
            index: 0,
            scale: 0.0
        };
        basis.aos.len()
    ];
    for (index, ao) in basis.aos.iter().enumerate() {
        inverse[ao.index] = Ao {
            index,
            scale: ao.scale,
        };
    }
    inverse
}

fn shell_offsets(basis: &integral::Basis) -> Vec<usize> {
    basis
        .shells()
        .iter()
        .scan(0, |offset, shell| {
            let current = *offset;
            *offset += shell.n_func();
            Some(current)
        })
        .collect()
}

struct WorkerPhase {
    shared: u128,
    per_worker: u128,
}

impl WorkerPhase {
    fn required(&self) -> u128 {
        self.shared.saturating_add(self.per_worker)
    }

    fn workers(&self, budget: u128) -> usize {
        debug_assert!(budget >= self.required());
        usize::try_from(
            (budget.saturating_sub(self.shared) / self.per_worker.max(1))
                .clamp(1, MAX_WORKERS as u128),
        )
        .unwrap_or(MAX_WORKERS)
    }
}

/// Allocation-free admission result for preparing and contracting fitting factors.
struct DensityFittingPlan {
    preparation_worker_limit: usize,
    contraction_worker_limit: usize,
}

impl DensityFittingPlan {
    fn admit(basis: &Basis, auxiliary: &Basis, budget: u64) -> Result<Self, DensityFittingError> {
        let n = basis.nbasis();
        let m = auxiliary.nbasis();
        let largest_shell = |basis: &Basis| {
            basis
                .shells
                .iter()
                .map(crate::basis::gaussian::shell::Shell::size)
                .max()
                .unwrap_or(1)
        };
        let plan = MemoryPlan::new(n, m, largest_shell(basis), largest_shell(auxiliary));
        let usable_budget = u128::from(budget).min(isize::MAX as u128);
        let required = plan.required();
        if required > usable_budget {
            return Err(DensityFittingError::MemoryBudget { required, budget });
        }
        Ok(Self {
            preparation_worker_limit: if n < 32 {
                1
            } else {
                plan.preparation.workers(usable_budget)
            },
            contraction_worker_limit: plan.contraction.workers(usable_budget),
        })
    }
}

struct MemoryPlan {
    metric: u128,
    preparation: WorkerPhase,
    contraction: WorkerPhase,
}

impl MemoryPlan {
    fn new(n: usize, m: usize, orbital_shell: usize, auxiliary_shell: usize) -> Self {
        let n2 = (n as u128).saturating_pow(2);
        let m = m as u128;
        let m2 = m.saturating_pow(2);
        let factors = 8u128.saturating_mul(n2).saturating_mul(m);
        // Allow for small SCF allocations, shell metadata and upstream scratch.
        let margin = 192u128 << 20;
        // The Coulomb metric/eigensolver, panel projection, and Fock contraction
        // peak at different times. Admit each separately. Use the full
        // auxiliary rank before the metric is available.
        Self {
            metric: margin.saturating_add(m2.saturating_mul(64)),
            preparation: WorkerPhase {
                shared: margin
                    .saturating_add(factors)
                    .saturating_add(m2.saturating_mul(8)),
                // One raw panel, one projected panel, one upstream shell block,
                // plus an allowance for the evaluator and matrix-multiply scratch.
                per_worker: (orbital_shell as u128)
                    .saturating_pow(2)
                    .saturating_mul(8)
                    .saturating_mul(m.saturating_mul(2).saturating_add(auxiliary_shell as u128))
                    .saturating_add(4 << 20),
            },
            contraction: WorkerPhase {
                shared: margin
                    .saturating_add(factors)
                    .saturating_add(n2.saturating_mul(32 * 8)),
                // Two UHF accumulators and one exchange intermediate.
                per_worker: n2.saturating_mul(24),
            },
        }
    }

    fn required(&self) -> u128 {
        self.metric
            .max(self.preparation.required())
            .max(self.contraction.required())
    }
}

fn build_factors(
    main: &AdaptedBasis,
    aux: &AdaptedBasis,
    whitening: &DMatrix<f64>,
    workers: usize,
    token: CancellationToken<'_>,
    mut progress: Option<&mut dyn FnMut(usize)>,
) -> Result<DMatrix<f64>, DensityFittingError> {
    let (main_map, aux_map) = (inverse_map(main), inverse_map(aux));
    let (main_offsets, aux_offsets) = (shell_offsets(&main.basis), shell_offsets(&aux.basis));
    let n = main_map.len();
    let mut factors = DMatrix::zeros(n * n, whitening.ncols());
    let shells = main.basis.shells();
    let project = |i: usize, j: usize| {
        token.check()?;
        let (ni, nj) = (shells[i].n_func(), shells[j].n_func());
        let mut integrals = DMatrix::zeros(ni * nj, aux_map.len());
        for (p, sp) in aux.basis.shells().iter().enumerate() {
            token.check()?;
            let block = main.basis.eri_3c_block(&aux.basis, i, j, p);
            for (pair, row) in block.chunks_exact(sp.n_func()).enumerate() {
                let a = main_map[main_offsets[i] + pair / nj];
                let b = main_map[main_offsets[j] + pair % nj];
                for (local, &value) in row.iter().enumerate() {
                    let c = aux_map[aux_offsets[p] + local];
                    integrals[(pair, c.index)] = value * a.scale * b.scale * c.scale;
                }
            }
        }
        Ok::<_, DensityFittingError>(integrals * whitening)
    };
    let mut completed = 0;
    let mut store = |i: usize, j: usize, projected: &DMatrix<f64>| {
        token.check()?;
        let nj = shells[j].n_func();
        for (pair, row) in projected.row_iter().enumerate() {
            let a = main_map[main_offsets[i] + pair / nj].index;
            let b = main_map[main_offsets[j] + pair % nj].index;
            if i == j && a < b {
                continue;
            }
            factors.row_mut(a + n * b).copy_from(&row);
            factors.row_mut(b + n * a).copy_from(&row);
        }
        if let Some(report) = &mut progress {
            completed += 1;
            report(completed);
        }
        Ok::<_, DensityFittingError>(())
    };
    for i in 0..shells.len() {
        if workers == 1 || i == 0 {
            for j in 0..=i {
                store(i, j, &project(i, j)?)?;
            }
        } else {
            // Stage at most one panel per admitted worker. Only the caller
            // writes the symmetric factor rows, in the original pair order.
            for first in (0..=i).step_by(workers) {
                let end = (i + 1).min(first + workers);
                let panels: Vec<_> = (first..end)
                    .into_par_iter()
                    .map(|j| project(i, j))
                    .collect();
                for (j, panel) in (first..end).zip(panels) {
                    store(i, j, &panel?)?;
                }
            }
        }
    }
    token.check()?;
    if factors.iter().any(|value| !value.is_finite()) {
        return Err(DensityFittingError::NonFiniteIntegrals);
    }
    Ok(factors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        eri::{index::PairIndex, CompactEri},
        test_utils,
    };

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn metric_blocks_match_engine_and_observe_cancellation() {
        let basis = integral::Basis::new(vec![
            integral::Shell::new(0, [0.0, 0.0, 0.0], vec![1.0], vec![1.0]).unwrap(),
            integral::Shell::new_spherical(2, [1.0, 0.0, 0.0], vec![0.7], vec![1.0]).unwrap(),
        ]);
        let expected = basis.eri_2c();
        let actual = cancellable_metric(&basis, CancellationToken::never(), || {}).unwrap();
        for (a, b) in actual.iter().zip(expected) {
            assert!((a - b).abs() < 1e-12);
        }
        let source = crate::cancellation::CancellationTokenSource::new();
        let mut blocks = 0;
        let result = cancellable_metric(&basis, source.token(), || {
            blocks += 1;
            source.cancel();
        });
        assert!(matches!(result, Err(DensityFittingError::Cancelled(_))));
        assert_eq!(blocks, 1);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn auxiliary_screening_uses_unit_pairs_not_auxiliary_products() {
        use crate::basis::gaussian::{contraction::Contraction, shell::Shell};
        use nalgebra::Point3;

        let shell = |x| {
            Shell::new(
                vec![1.693_480_9],
                vec![Contraction::new(4, true, vec![1.0])],
                Point3::new(x, 0.0, 0.0),
            )
        };
        // A tight primitive elsewhere increases the global four-center
        // bound, as in the def2-universal-JKFIT oxygen basis.
        let tight = Shell::new(
            vec![1e5],
            vec![Contraction::new(0, false, vec![1.0])],
            Point3::origin(),
        );
        let auxiliary = Basis::new(vec![shell(0.0), shell(9.6), tight]);
        let token = CancellationToken::never();
        assert!(matches!(
            adapt_basis(&auxiliary, None, token),
            Err(IntegralAdapterError::UnsupportedPrimitiveScreening { .. })
        ));
        let adapted = adapt_auxiliary_basis(&auxiliary, token).unwrap();
        assert!(metric_whitening(&adapted, token).is_ok());
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn auxiliary_screening_rejects_omitted_unit_pairs() {
        use crate::basis::gaussian::{contraction::Contraction, shell::Shell};
        use nalgebra::Point3;

        let shell = Shell::new(
            vec![1.0, 0.5],
            vec![Contraction::new(0, false, vec![1.0, 1e-40])],
            Point3::origin(),
        );
        let auxiliary = Basis::new(vec![shell]);
        assert!(matches!(
            adapt_auxiliary_basis(&auxiliary, CancellationToken::never()),
            Err(IntegralAdapterError::UnsupportedAuxiliaryPrimitiveScreening { .. })
        ));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn david_303_def2_jkfit_auxiliary_basis_is_accepted() {
        let geometry = crate::molecules::Geometry::from_source(
            "samples/chorismic-acid/def2-tzvp/molecule.xyz",
            include_str!("../../../tests/data/samples/chorismic-acid/def2-tzvp/molecule.xyz"),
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
            &include_bytes!("../../../tests/data/def2-universal-jkfit-hco.json")[..],
        )
        .unwrap();
        let auxiliary = Basis::try_load(&file, molecule.geometry()).unwrap();
        assert_eq!(auxiliary.nbasis(), 1392);
        assert!(adapt_auxiliary_basis(&auxiliary, CancellationToken::never()).is_ok());
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn exact_product_is_recovered_with_redundant_auxiliary_functions() {
        use crate::basis::gaussian::{contraction::Contraction, shell::Shell};
        use nalgebra::Point3;

        let shell = |exponent| {
            Shell::new(
                vec![exponent],
                vec![Contraction::new(0, false, vec![1.0])],
                Point3::origin(),
            )
        };
        let orbital = Basis::new(vec![shell(0.5)]);
        // The product of two exponent-0.5 primitives has exponent 1.0.
        let auxiliary = Basis::new(vec![shell(1.0), shell(1.0)]);
        let mut events = Vec::new();
        let builder = DensityFittedFockBuilder::new(
            &orbital,
            &auxiliary,
            u64::MAX,
            CancellationToken::never(),
            Some(&mut |event| events.push(event)),
        )
        .unwrap();
        assert_eq!(
            events,
            [
                EriProgress::Started { total: 1 },
                EriProgress::Advanced {
                    completed: 1,
                    total: 1
                },
                EriProgress::Finished { total: 1 },
            ]
        );
        assert_eq!(builder.factors.ncols(), 1);
        let eri = builder.factors[(0, 0)].powi(2);
        let expected = (2.0 / std::f64::consts::PI).sqrt();
        assert!((eri - expected).abs() < 1e-12);
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn fitting_checks_budget_and_cancellation_before_building_integrals() {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        assert!(matches!(
            DensityFittedFockBuilder::new(&basis, &basis, 1, CancellationToken::never(), None),
            Err(DensityFittingError::MemoryBudget { budget: 1, .. })
        ));
        let source = crate::cancellation::CancellationTokenSource::new();
        source.cancel();
        assert!(matches!(
            DensityFittedFockBuilder::new(&basis, &basis, u64::MAX, source.token(), None),
            Err(DensityFittingError::Cancelled(_))
        ));
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn memory_plan_admits_one_tensor_and_only_affordable_workers() {
        let plan = MemoryPlan::new(556, 1392, 21, 21);
        assert!(plan.required() < 4 << 30);
        assert!(plan.required() > 3 << 30);
        for phase in [&plan.preparation, &plan.contraction] {
            let budget = phase.required();
            assert_eq!(phase.workers(budget), 1);
            let budget = budget + 2 * phase.per_worker;
            assert_eq!(phase.workers(budget), 3);
            assert_eq!(phase.workers(budget - 1), 2);
            assert_eq!(phase.workers(u128::MAX), MAX_WORKERS);
        }
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires a native Rayon thread pool (#339)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn parallel_factor_preparation_preserves_the_sequential_factors() {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let token = CancellationToken::never();
        let main = adapt_basis(&basis, None, token).unwrap();
        let aux = adapt_auxiliary_basis(&basis, token).unwrap();
        let whitening = metric_whitening(&aux, token).unwrap();

        let sequential = build_factors(&main, &aux, &whitening, 1, token, None).unwrap();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(4)
            .build()
            .unwrap();
        pool.install(|| {
            let plan = MemoryPlan::new(2, 2, 1, 1);
            assert_eq!(plan.preparation.workers(plan.preparation.required()), 1);
            let workers = rayon::current_num_threads()
                .min(plan.preparation.workers(plan.required() + (64 << 20)));
            assert_eq!(workers, 4);
            let parallel = build_factors(&main, &aux, &whitening, workers, token, None).unwrap();
            assert_eq!(sequential, parallel);
        });
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires a native Rayon thread pool (#339)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn parallel_fock_matches_sequential_rhf_and_uhf() {
        let n = 32;
        let builder = DensityFittedFockBuilder {
            factors: DMatrix::from_fn(n * n, 13, |row, col| {
                let (i, j) = (row / n, row % n);
                let label = u32::try_from(i.max(j) * n + i.min(j) + 3 * col).unwrap();
                (f64::from(label) * 0.7).sin() * 0.3
            }),
            parallel_worker_limit: 12,
        };
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(4)
            .build()
            .unwrap();
        let core = DMatrix::from_diagonal_element(n, n, -0.5);
        let alpha = DMatrix::from_fn(n, n, |i, j| if i == j { 0.4 } else { -0.07 });
        let beta = DMatrix::from_fn(n, n, |i, j| if i == j { 0.2 } else { 0.03 });
        let total = &alpha + &beta;
        let token = CancellationToken::never();
        pool.install(|| {
            let [automatic] = builder.contract(&core, [&total], 0.5, token).unwrap();
            let [four_blocks] = builder
                .contract_with_workers(&core, [&total], 0.5, token, 4)
                .unwrap();
            assert_eq!(automatic, four_blocks);
            for workers in [2, 4, 12] {
                let compare = |sequential: DMatrix<f64>, parallel: DMatrix<f64>| {
                    assert!((sequential - parallel).amax() < 1e-12);
                };
                let [rhf_ref] = builder
                    .contract_with_workers(&core, [&total], 0.5, token, 1)
                    .unwrap();
                let [rhf] = builder
                    .contract_with_workers(&core, [&total], 0.5, token, workers)
                    .unwrap();
                compare(rhf_ref, rhf);

                let uhf_ref = builder
                    .contract_with_workers(&core, [&alpha, &beta], 1.0, token, 1)
                    .unwrap();
                let uhf = builder
                    .contract_with_workers(&core, [&alpha, &beta], 1.0, token, workers)
                    .unwrap();
                for (reference, actual) in uhf_ref.into_iter().zip(uhf) {
                    compare(reference, actual);
                }
            }
        });
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn polarized_coulomb_and_exchange_matrices_match_pyscf() {
        use crate::basis::gaussian::{contraction::Contraction, shell::Shell};
        use nalgebra::Point3;

        #[derive(serde::Deserialize)]
        struct Reference {
            j: [[f64; 7]; 7],
            k: [[f64; 7]; 7],
        }

        let center = Point3::new(0.6, -0.3, 1.1);
        let shell = |position, l, exponent| {
            Shell::new(
                vec![exponent],
                vec![Contraction::new(l, true, vec![1.0])],
                position,
            )
        };
        let orbital = Basis::new(vec![
            shell(Point3::origin(), 0, 0.8),
            shell(Point3::origin(), 2, 0.55),
            shell(center, 0, 0.45),
        ]);
        let auxiliary = Basis::new(vec![
            shell(Point3::origin(), 0, 0.3),
            shell(Point3::origin(), 0, 1.4),
            shell(Point3::origin(), 1, 0.65),
            shell(Point3::origin(), 2, 0.7),
            shell(center, 0, 0.5),
            shell(center, 1, 0.75),
        ]);
        let n = 7;
        let weights = [3., -2., 1., 4., -5., 6., 2.].map(|w| w / 16.);
        let density = DMatrix::from_fn(n, n, |i, j| {
            weights[i] * weights[j]
                + if i == j {
                    f64::from(u32::try_from(i + 1).unwrap()) / 32.
                } else {
                    0.
                }
        });
        let zero = DMatrix::zeros(n, n);
        let token = CancellationToken::never();
        let builder =
            DensityFittedFockBuilder::new(&orbital, &auxiliary, u64::MAX, token, None).unwrap();
        // UHF with an empty beta density gives F_beta = J and F_alpha = J - K.
        let [alpha, j] = builder
            .contract_with_workers(&zero, [&density, &zero], 1., token, 3)
            .unwrap();
        let k = &j - alpha;
        let reference: Reference = serde_json::from_str(include_str!(
            "../../../tests/data/density-fitting-polarized-jk.json"
        ))
        .unwrap();
        for (label, matrix, expected) in [("J", j, reference.j), ("K", k, reference.k)] {
            for i in 0..n {
                for j in 0..n {
                    let actual = matrix[(i, j)];
                    assert!(
                        (actual - expected[i][j]).abs() < 1e-10,
                        "{label}[{i},{j}]: expected {}, got {actual}",
                        expected[i][j]
                    );
                }
            }
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn contractions_match_explicit_fitted_integrals() {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        let basis = test_utils::load_sto3g_basis(&geometry);
        let token = CancellationToken::never();
        let mut builder =
            DensityFittedFockBuilder::new(&basis, &basis, u64::MAX, token, None).unwrap();
        let mut values = Vec::new();
        for p in 0..3 {
            let (i, j) = PairIndex(p).indices();
            for q in 0..=p {
                let (k, l) = PairIndex(q).indices();
                values.push(
                    builder
                        .factors
                        .row(i + 2 * j)
                        .dot(&builder.factors.row(k + 2 * l)),
                );
            }
        }
        let eri = CompactEri::from_ordered_values(2, values).unwrap();
        let core = DMatrix::from_diagonal_element(2, 2, -0.5);
        let alpha = DMatrix::from_row_slice(2, 2, &[0.7, 0.3, 0.3, 0.2]);
        let beta = DMatrix::from_row_slice(2, 2, &[0.1, -0.2, -0.2, 0.6]);
        let total = &alpha + &beta;
        let tolerance = 1e-12;
        let actual = builder.restricted(&core, &total, token).unwrap();
        let never = crate::cancellation::NeverCancellationToken::new();
        let expected = super::super::fock::restricted(&core, &eri, &total, &never).unwrap();
        assert!((actual - expected).amax() < tolerance);
        let densities = SpinMatrices::new(alpha, beta);
        let actual = builder.spin_resolved(&core, &densities, token).unwrap();
        let expected = super::super::fock::spin_resolved(&core, &eri, &densities, &never).unwrap();
        assert!((actual.alpha - expected.alpha).amax() < tolerance);
        assert!((actual.beta - expected.beta).amax() < tolerance);
    }
}
