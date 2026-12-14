//! Single-buffer translation from integral's shell-grouped packed ERIs.

use integral::{PackedEriBuilder, PackedEriWorkspace};
use rayon::prelude::*;

use super::{
    checked_eri_storage_len, schwarz_bound_from_self_integral, CompactEri, EriError, PairIndex,
};
use crate::{
    basis::gaussian::basis::Basis,
    cancellation::CancellationToken,
    config::validated::PositiveFiniteF64,
    integral_adapter::{adapt_basis, admitted_workers, DirectSetupError},
};

pub(crate) const ENABLED: bool = option_env!("RUSTIQ_EXPERIMENTAL_STORED_ERI").is_some();

pub(crate) fn build(
    basis: &Basis,
    cutoff: Option<PositiveFiniteF64>,
    budget: u64,
    token: CancellationToken<'_>,
    mut progress: Option<&mut dyn FnMut(usize)>,
) -> Result<CompactEri, EriError> {
    #[cfg(feature = "bench")]
    let setup = crate::bench_stage::Stage::new("integral_0.4.3_stored_adapter_v1_setup");
    token.check()?;
    let n = basis.nbasis();
    super::check_eri_budget(n, budget)?;
    let len = checked_eri_storage_len(n)?;
    let bytes = (len * size_of::<f64>()) as u64;
    let setup_error = |error: DirectSetupError| match error {
        DirectSetupError::Cancelled(cancelled) => EriError::Cancelled(cancelled),
        DirectSetupError::MemoryBudgetExceeded { required, .. } => EriError::MemoryBudgetExceeded {
            required: u64::try_from(required.saturating_add(u128::from(bytes))).unwrap_or(u64::MAX),
            limit: budget,
        },
        other => EriError::ExperimentalSetup {
            reason: other.to_string(),
        },
    };
    // Reuse the pinned engine's conservative allowance for shared preparation
    // and worker scratch, in addition to the exactly sized payload.
    let workers = admitted_workers(basis, budget - bytes).map_err(setup_error)?;
    let adapted = adapt_basis(basis, cutoff, token).map_err(setup_error)?;
    let plan = PackedEriBuilder::new(&adapted.basis);
    token.check()?;

    let mut inverse_ao = vec![0; n];
    for (canonical, ao) in adapted.aos.iter().enumerate() {
        inverse_ao[ao.index] = canonical;
    }
    // The pinned builder indexes a quartet at T(max(p, q)) + min(p, q)
    // for its shell-grouped pair labels. PairIndex uses the same formula
    // with canonical AO pair labels.
    let pairs = plan.ao_pairs();
    let mut destinations = Vec::with_capacity(pairs.len());
    let mut scales = Vec::with_capacity(pairs.len());
    for &(p, q) in pairs {
        let (p, q) = (inverse_ao[p], inverse_ao[q]);
        destinations.push(PairIndex::new(p, q).0);
        scales.push(adapted.aos[p].scale * adapted.aos[q].scale);
    }

    let mut values = Vec::new();
    values
        .try_reserve_exact(len)
        .map_err(|_| EriError::AllocationFailed { values: len })?;
    for initialized in (0..len).step_by(1 << 20) {
        token.check()?;
        values.resize((initialized + (1 << 20)).min(len), 0.0);
    }
    #[cfg(feature = "bench")]
    drop(setup);
    #[cfg(feature = "bench")]
    let generation = crate::bench_stage::Stage::new("integral_eri_generation");
    let mut tasks = plan.partition(&mut values);
    let mut workspaces = (0..workers.min(tasks.len()))
        .map(|_| PackedEriWorkspace::new())
        .collect::<Vec<_>>();
    let mut completed = 0;
    for batch in tasks.chunks_mut(workers) {
        let batch_len = batch.len();
        let filled = batch
            .par_iter_mut()
            .zip(&mut workspaces[..batch_len])
            .try_fold(
                || 0,
                |count, (task, workspace)| {
                    token.check()?;
                    // Upstream screens whole shell quartets. Apply RustiQ's
                    // individual AO-pair screening after normalization instead.
                    plan.fill(workspace, task, 0.0);
                    let (i, j) = plan.bra_pairs()[task.bra()];
                    let shells = adapted.basis.shells();
                    let ni = shells[i].n_func();
                    let pair_count = if i == j {
                        packed_row(ni)
                    } else {
                        ni * shells[j].n_func()
                    };
                    Ok::<_, crate::cancellation::Cancelled>(count + pair_count)
                },
            )
            .try_reduce(|| 0, |a, b| Ok(a + b))?;
        completed += filled;
        if let Some(report) = &mut progress {
            report(packed_row(completed).min(len.saturating_sub(1)));
        }
    }
    drop(tasks);
    #[cfg(feature = "bench")]
    drop(generation);
    #[cfg(feature = "bench")]
    let _conversion = crate::bench_stage::Stage::new("integral_eri_conversion");

    normalize_and_screen(
        &mut values,
        &scales,
        &destinations,
        adapted.primitive_error,
        cutoff,
        token,
    )?;
    reorder(&mut values, &mut destinations, token)?;
    let mut eri = CompactEri::from_ordered_values(n, values).map_err(|error| {
        EriError::ExperimentalSetup {
            reason: error.to_string(),
        }
    })?;
    eri.computation_version = crate::persistence::EXPERIMENTAL_STORED_ERI_VERSION;
    Ok(eri)
}

fn normalize_and_screen(
    values: &mut [f64],
    scales: &[f64],
    destinations: &[usize],
    primitive_error: f64,
    cutoff: Option<PositiveFiniteF64>,
    token: CancellationToken<'_>,
) -> Result<(), EriError> {
    let bounds = scales
        .iter()
        .enumerate()
        .map(|(p, scale)| {
            token.check()?;
            let raw = values[packed_row(p) + p] * scale * scale;
            let bound = schwarz_bound_from_self_integral(destinations[p], raw)?;
            // Allow for underestimation of the self-integral due to the
            // upstream fixed primitive-pair cutoff.
            Ok(if primitive_error == 0.0 {
                bound
            } else {
                (raw.max(0.0) + primitive_error).next_up().sqrt().next_up()
            })
        })
        .collect::<Result<Vec<_>, EriError>>()?;
    let threshold = cutoff.map_or(0.0, PositiveFiniteF64::into_inner);
    for (p, scale) in scales.iter().enumerate() {
        token.check()?;
        let row = packed_row(p);
        for (q, value) in values[row..][..=p].iter_mut().enumerate() {
            *value *= scale * scales[q];
            if !value.is_finite() {
                return Err(EriError::ExperimentalNonFinite { index: row + q });
            }
            if threshold > 0.0 && bounds[p] * bounds[q] < threshold {
                *value = 0.0;
            }
        }
    }

    Ok(())
}

fn packed_row(pair: usize) -> usize {
    super::index::triangular_number(pair).expect("checked packed ERI size")
}

// Swapping two pair labels swaps their diagonals and all incident entries.
// The entry connecting them is invariant. Sorting the destination labels
// therefore applies their permutation to both axes using only pair metadata.
fn reorder(
    values: &mut [f64],
    destinations: &mut [usize],
    token: CancellationToken<'_>,
) -> Result<(), EriError> {
    for p in 0..destinations.len() {
        while destinations[p] != p {
            token.check()?;
            let q = destinations[p];
            values.swap(packed_row(p) + p, packed_row(q) + q);
            for r in (0..destinations.len()).filter(|&r| r != p && r != q) {
                values.swap(PairIndex::new(p, r).0, PairIndex::new(q, r).0);
            }
            destinations.swap(p, q);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cancellation::CancellationTokenSource, test_utils};
    use approx::assert_abs_diff_eq;

    fn hydrogen_basis() -> Basis {
        let geometry = test_utils::load_sample_geometry_in_bohr("samples/h2/molecule.xyz");
        test_utils::load_sto3g_basis(&geometry)
    }

    #[test]
    fn screens_individual_ao_pair_products() {
        let basis = hydrogen_basis();
        let token = CancellationToken::never();
        let threshold = PositiveFiniteF64::try_new(0.5).unwrap();
        let native = super::super::electron_repulsion_ints_checked(
            &basis,
            Some(threshold),
            &crate::cancellation::NeverCancellationToken,
            None,
        )
        .unwrap();
        let screened = build(&basis, Some(threshold), u64::MAX, token, None).unwrap();
        let full = build(&basis, None, u64::MAX, token, None).unwrap();
        assert!(screened[(1, 0, 1, 0)].abs() < f64::EPSILON);
        assert!(full[(1, 0, 1, 0)] > 0.1);
        for (reference, actual) in native
            .ordered_values()
            .iter()
            .zip(screened.ordered_values())
        {
            assert_abs_diff_eq!(reference, actual, epsilon = 1e-12);
        }
    }

    #[test]
    fn admits_workspace_and_observes_cancellation() {
        let basis = hydrogen_basis();
        let source = CancellationTokenSource::new();
        let token = source.token();
        let payload = (checked_eri_storage_len(basis.nbasis()).unwrap() * size_of::<f64>()) as u64;
        assert!(matches!(
            build(&basis, None, payload, token, None),
            Err(EriError::MemoryBudgetExceeded { limit, .. }) if limit == payload
        ));
        assert!(matches!(
            build(
                &basis,
                None,
                u64::MAX,
                token,
                Some(&mut |_| source.cancel())
            ),
            Err(EriError::Cancelled(_))
        ));
    }
}
