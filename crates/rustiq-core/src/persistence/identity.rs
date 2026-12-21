use crate::{basis::Basis, config::validated::PositiveFiniteF64, molecules::Geometry};

use super::{sha256, Sha256Digest, COMPACT_ERI_REPRESENTATION, SCIENTIFIC_IDENTITY_VERSION};

pub(crate) const AO_ERI_COMPUTATION_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ScientificIdentity {
    pub(crate) version: u32,
    pub(crate) digest: Sha256Digest,
}

/// Computes the AO ERI identity from effective, ordered scientific inputs.
///
/// The geometry must already be expressed in Bohr. The encoding uses
/// length-prefixed collections, big-endian integers and IEEE-754 binary64 bits
/// with signed zero normalized. It intentionally does not use Serde or Rust
/// layouts.
pub(crate) fn ao_eri_identity(
    geometry: &Geometry,
    basis: &Basis,
    schwarz_threshold: Option<PositiveFiniteF64>,
) -> ScientificIdentity {
    ao_eri_identity_with_computation_version(
        geometry,
        basis,
        schwarz_threshold,
        AO_ERI_COMPUTATION_VERSION,
    )
}

fn ao_eri_identity_with_computation_version(
    geometry: &Geometry,
    basis: &Basis,
    schwarz_threshold: Option<PositiveFiniteF64>,
    computation_version: u32,
) -> ScientificIdentity {
    let mut bytes = CanonicalBytes::ao_eri(computation_version);

    bytes.len(geometry.atoms.len());
    for atom in &geometry.atoms {
        bytes.u32(atom.element.atomic_number());
        bytes.f64(atom.position.x);
        bytes.f64(atom.position.y);
        bytes.f64(atom.position.z);
    }

    // Encode the effective AO data consumed by the ERI engine, in AO order.
    bytes.len(basis.normalized_components.len());
    for (shell_id, components) in basis.shell_ids.iter().zip(&basis.normalized_components) {
        let origin = basis.shells[*shell_id].origin;
        for coordinate in origin.coords.iter() {
            bytes.f64(*coordinate);
        }

        bytes.len(components.len());
        for component in components {
            for axis in component.angular_momentum.iter() {
                bytes.u8(*axis);
            }
            bytes.len(component.primitives.len());
            for primitive in &component.primitives {
                bytes.f64(primitive.exponent);
                bytes.f64(primitive.coefficient);
            }
        }
    }

    bytes.finish_ao_eri(
        schwarz_threshold.map(crate::config::validated::PositiveFiniteF64::into_inner),
    )
}

#[derive(Default)]
pub(crate) struct CanonicalBytes(Vec<u8>);

impl CanonicalBytes {
    pub(crate) fn ao_eri(computation_version: u32) -> Self {
        let mut bytes = Self::default();
        bytes.text(b"scientific-identity-v1");
        bytes.text(b"ao-eri-computation-version");
        bytes.u32(computation_version);
        bytes.text(COMPACT_ERI_REPRESENTATION.as_bytes());
        bytes
    }

    pub(crate) fn finish_ao_eri(mut self, threshold: Option<f64>) -> ScientificIdentity {
        match threshold {
            None => self.u8(0),
            Some(value) => {
                self.u8(1);
                self.f64(value);
            }
        }
        ScientificIdentity {
            version: SCIENTIFIC_IDENTITY_VERSION,
            digest: sha256(&self.0),
        }
    }

    pub(crate) fn u8(&mut self, value: u8) {
        self.0.push(value);
    }
    pub(crate) fn u32(&mut self, value: u32) {
        self.0.extend_from_slice(&value.to_be_bytes());
    }
    pub(crate) fn len(&mut self, value: usize) {
        self.0.extend_from_slice(&(value as u64).to_be_bytes());
    }
    pub(crate) fn f64(&mut self, value: f64) {
        let canonical = if value == 0.0 { 0.0 } else { value };
        self.0.extend_from_slice(&canonical.to_bits().to_be_bytes());
    }
    fn text(&mut self, value: &[u8]) {
        self.len(value.len());
        self.0.extend_from_slice(value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::DEFAULT_ERI_SCHWARZ_THRESHOLD, test_utils::load_sto3g_basis};

    fn input() -> (Geometry, Basis) {
        let geometry = Geometry::from_source(
            "identity-test.xyz",
            "2\nH2 in Bohr\nH 0.0 0.0 0.0\nH 1.4 0.0 0.0\n",
        )
        .unwrap();
        let basis = load_sto3g_basis(&geometry);
        (geometry, basis)
    }

    #[allow(
        clippy::unnecessary_wraps,
        reason = "The test helper returns the optional threshold accepted by the cache identity API"
    )]
    fn threshold(value: f64) -> Option<PositiveFiniteF64> {
        Some(PositiveFiniteF64::try_new(value).unwrap())
    }

    fn default_threshold() -> Option<PositiveFiniteF64> {
        threshold(DEFAULT_ERI_SCHWARZ_THRESHOLD)
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Native fixture or storage workflow not yet portable (#335)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn identity_is_deterministic() {
        let (geometry, basis) = input();
        let identity = ao_eri_identity(&geometry, &basis, default_threshold());
        assert_eq!(
            identity,
            ao_eri_identity(&geometry, &basis, default_threshold())
        );
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Native fixture or storage workflow not yet portable (#335)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn identity_changes_with_geometry() {
        let (mut geometry, basis) = input();
        let original = ao_eri_identity(&geometry, &basis, default_threshold());
        geometry.atoms[1].position.x += 1e-9;
        assert_ne!(
            original,
            ao_eri_identity(&geometry, &basis, default_threshold())
        );
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Native fixture or storage workflow not yet portable (#335)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn identity_changes_with_effective_basis() {
        let (geometry, mut basis) = input();
        let original = ao_eri_identity(&geometry, &basis, default_threshold());
        basis.normalized_components[0][0].primitives[0].coefficient += 1e-9;
        assert_ne!(
            original,
            ao_eri_identity(&geometry, &basis, default_threshold())
        );
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Native fixture or storage workflow not yet portable (#335)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn identity_changes_with_screening_settings() {
        let (geometry, basis) = input();
        let default = ao_eri_identity(&geometry, &basis, default_threshold());
        assert_ne!(
            default,
            ao_eri_identity(&geometry, &basis, threshold(1e-10))
        );
        assert_ne!(default, ao_eri_identity(&geometry, &basis, None));
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Native fixture or storage workflow not yet portable (#335)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn identity_changes_with_eri_computation_version() {
        let (geometry, basis) = input();
        let current = ao_eri_identity_with_computation_version(
            &geometry,
            &basis,
            default_threshold(),
            AO_ERI_COMPUTATION_VERSION,
        );
        let next = ao_eri_identity_with_computation_version(
            &geometry,
            &basis,
            default_threshold(),
            AO_ERI_COMPUTATION_VERSION + 1,
        );
        assert_ne!(current, next);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Native fixture or storage workflow not yet portable (#335)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn identity_canonicalizes_signed_zero() {
        let (mut geometry, basis) = input();
        geometry.atoms[0].position.x = -0.0;
        let negative_zero = ao_eri_identity(&geometry, &basis, default_threshold());
        geometry.atoms[0].position.x = 0.0;
        assert_eq!(
            negative_zero,
            ao_eri_identity(&geometry, &basis, default_threshold())
        );
    }
}
