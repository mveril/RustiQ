use nalgebra::DMatrix;

use crate::calculation::{EriCacheAction, EriCacheEvent, EriProgress};
use crate::{
    basis::gaussian::basis::Basis,
    cancellation::CancellationToken,
    config::validated::PositiveFiniteF64,
    eri::{electron_repulsion_ints_cancellable, CompactEri, EriError},
    molecules::Molecule,
    persistence::EriCache,
};

use super::core::nucl_attraction_ints_cancellable;

/// Integral data shared by restricted and unrestricted SCF calculations.
pub(crate) struct ScfIntegrals {
    pub(crate) overlap: DMatrix<f64>,
    pub(crate) kinetic: DMatrix<f64>,
    pub(crate) nuclear_attraction: DMatrix<f64>,
}

/// Produces the one- and two-electron integrals used by SCF.
pub(crate) struct IntegralBuilder<'a> {
    molecule: &'a Molecule,
    basis: &'a Basis,
    eri_schwarz_threshold: Option<PositiveFiniteF64>,
    eri_cache: Option<&'a EriCache>,
    eri_memory_limit: crate::config::MemoryLimit,
}

impl<'a> IntegralBuilder<'a> {
    pub(crate) fn new(
        molecule: &'a Molecule,
        basis: &'a Basis,
        eri_schwarz_threshold: Option<PositiveFiniteF64>,
        eri_cache: Option<&'a EriCache>,
        eri_memory_limit: crate::config::MemoryLimit,
    ) -> Self {
        Self {
            molecule,
            basis,
            eri_schwarz_threshold,
            eri_cache,
            eri_memory_limit,
        }
    }

    pub(crate) fn core_hamiltonian(
        &self,
        token: CancellationToken<'_>,
    ) -> Result<(DMatrix<f64>, DMatrix<f64>), crate::cancellation::Cancelled> {
        Ok((
            self.basis.kinetic_ints_cancellable(token)?,
            nucl_attraction_ints_cancellable(self.molecule, self.basis, token)?,
        ))
    }

    pub(crate) fn overlap(
        &self,
        token: CancellationToken<'_>,
    ) -> Result<DMatrix<f64>, crate::cancellation::Cancelled> {
        self.basis.overlap_ints_cancellable(token)
    }

    #[cfg(test)]
    pub(crate) fn electron_repulsion(
        &self,
    ) -> Result<(CompactEri, Option<EriCacheEvent>), EriError> {
        self.electron_repulsion_cancellable(CancellationToken::default(), None)
    }

    pub(crate) fn electron_repulsion_cancellable(
        &self,
        token: CancellationToken<'_>,
        progress: Option<&mut dyn FnMut(EriProgress)>,
    ) -> Result<(CompactEri, Option<EriCacheEvent>), EriError> {
        token.check()?;
        let resolved_limit = self.eri_memory_limit.resolve();
        crate::eri::check_eri_budget(self.basis.nbasis(), resolved_limit.as_u64())?;
        let cache = self.eri_cache;
        #[cfg(feature = "experimental-stored-integral")]
        let cache = cache.filter(|_| false);
        let cached = match cache {
            Some(cache) => cache.load_with_reference(
                self.molecule,
                self.basis,
                self.eri_schwarz_threshold,
                crate::config::MemoryLimit::Fixed(resolved_limit),
            )?,
            None => None,
        };
        if let Some((eri, reference)) = cached {
            return Ok((
                eri,
                Some(EriCacheEvent {
                    action: EriCacheAction::Hit,
                    name: reference.name,
                    fingerprint: reference.fingerprint,
                }),
            ));
        }
        let eri = electron_repulsion_ints_cancellable(
            self.basis,
            self.eri_schwarz_threshold,
            resolved_limit,
            token,
            progress,
        )?;
        if let Some(cache) = cache {
            // Caching is an optimization: cache I/O never invalidates a calculation.
            let event = cache
                .store_with_reference(self.molecule, self.basis, self.eri_schwarz_threshold, &eri)
                .ok()
                .map(|reference| EriCacheEvent {
                    action: EriCacheAction::Stored,
                    name: reference.name,
                    fingerprint: reference.fingerprint,
                });
            return Ok((eri, event));
        }
        Ok((eri, None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::DEFAULT_ERI_SCHWARZ_THRESHOLD,
        molecules::{Molecule, Units},
        test_utils::{load_sample_geometry_in_bohr, load_sto3g_basis},
    };

    #[test]
    fn memory_budget_applies_before_cache_and_computation() {
        let molecule = Molecule::try_new(
            load_sample_geometry_in_bohr("samples/h2/molecule.xyz"),
            Units::Bohr,
            0,
            std::num::NonZeroU8::MIN,
        )
        .unwrap();
        let basis = load_sto3g_basis(molecule.geometry());
        let temporary = tempfile::tempdir().unwrap();
        let cache = EriCache::new(temporary.path());
        IntegralBuilder::new(
            &molecule,
            &basis,
            None,
            Some(&cache),
            crate::config::MemoryLimit::Auto,
        )
        .electron_repulsion()
        .unwrap();
        let limit = crate::config::MemoryLimit::Fixed(bytesize::ByteSize::b(1));
        for cache in [None, Some(&cache)] {
            assert!(matches!(
                IntegralBuilder::new(&molecule, &basis, None, cache, limit).electron_repulsion(),
                Err(EriError::MemoryBudgetExceeded { limit: 1, .. })
            ));
        }
    }

    #[test]
    fn cache_reuse_preserves_ao_eri_values() {
        let molecule = Molecule::try_new(
            load_sample_geometry_in_bohr("samples/h2/molecule.xyz"),
            Units::Bohr,
            0,
            std::num::NonZeroU8::MIN,
        )
        .unwrap();
        let basis = load_sto3g_basis(molecule.geometry());
        let threshold = Some(PositiveFiniteF64::try_new(DEFAULT_ERI_SCHWARZ_THRESHOLD).unwrap());
        let temporary = tempfile::tempdir().unwrap();
        let cache = EriCache::new(temporary.path());

        let uncached = IntegralBuilder::new(
            &molecule,
            &basis,
            threshold,
            None,
            crate::config::MemoryLimit::Auto,
        )
        .electron_repulsion()
        .unwrap()
        .0;
        let cached = IntegralBuilder::new(
            &molecule,
            &basis,
            threshold,
            Some(&cache),
            crate::config::MemoryLimit::Auto,
        )
        .electron_repulsion()
        .unwrap()
        .0;
        let reused = IntegralBuilder::new(
            &molecule,
            &basis,
            threshold,
            Some(&cache),
            crate::config::MemoryLimit::Auto,
        )
        .electron_repulsion()
        .unwrap()
        .0;

        assert_eq!(cached.ordered_values(), uncached.ordered_values());
        assert_eq!(reused.ordered_values(), uncached.ordered_values());
        assert_eq!(
            cache.entries().unwrap().len(),
            usize::from(!cfg!(feature = "experimental-stored-integral"))
        );
    }
}
