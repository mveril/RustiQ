//! Scientific persistence primitives and storage infrastructure.
//!
//! This module defines the stable logical persistence representation and storage
//! components such as the directory-backed deterministic artifact cache. Cache
//! location policy remains outside `rustiq-chem-core`.

mod cache_names;
pub(crate) mod calculation;
mod provenance;
mod request;
pub use calculation::{CalculationContext, ResolvedAo, ResolvedComponent};
pub use provenance::SourceProvenance;
mod checksum;
mod data;
mod eri_cache;
mod error;
mod export;
mod identity;
mod manifest;
mod npy;
pub use npy::validate_matching_npy_shapes;
mod payload;
mod storage;

pub use crate::eri::{CompactEri, CompactEriMut};
pub use checksum::{sha256, sha256_reader, verify_sha256, Sha256Digest, Sha256DigestParseError};
pub use data::{
    AoEriArtifact, AoEriReuse, Artifact, ArtifactCheck, ArtifactCheckStatus, ArtifactCheckSummary,
    ArtifactRef, ConvergedHf, ConvergedHfArtifact, HfOrbitalChannel, HfOrbitals, RhfOrbitals,
    RustiQBundle, RustiQData, UhfOrbitals,
};
pub use eri_cache::{EriCache, EriCacheEntry};
pub use error::{ArtifactError, NpyError, PortableError};
pub(crate) use error::{ManifestError, PersistenceReadError, PersistenceWriteError, StorageError};
pub use export::{ArtifactExport, ExportError, ExportFormat};
#[allow(
    unused_imports,
    reason = "Re-exports are retained across feature configurations and internal consumers"
)]
// integral 0.4.3 with RustiQ stored adapter v1. Keep experimental
// versions outside the sequence used by the native engine.
pub(crate) const EXPERIMENTAL_STORED_ERI_VERSION: u32 = 0x8000_0001;

pub(crate) use identity::{ao_eri_identity, ScientificIdentity, AO_ERI_COMPUTATION_VERSION};
pub(crate) use manifest::{
    AoEriAttributes, ArtifactAttributes, ArtifactManifest, Manifest, ManifestKind, Producer,
    ScientificIdentityManifest,
};
pub(crate) use storage::Storage;

#[allow(
    unused_imports,
    reason = "Re-exports are retained across feature configurations and internal consumers"
)]
pub(crate) use npy::{
    read_compact_eri, read_dmatrix, validate_compact_eri_header, write_compact_eri,
};
pub(crate) use storage::validate_path as validate_storage_path;

pub(crate) const FORMAT_NAME: &str = "rustiq-persistence";
pub(crate) const FORMAT_VERSION: u32 = 1;
pub(crate) const PORTABLE_FORMAT_VERSION: u32 = 3;
pub(crate) const MANIFEST_PATH: &str = "manifest.json";
pub(crate) const AO_ERI_PATH: &str = "arrays/integrals/ao-eri.npy";
pub(crate) const COMPACT_ERI_REPRESENTATION: &str = "rustiq-compact-eri-v1";
pub(crate) const SCIENTIFIC_IDENTITY_VERSION: u32 = 1;

mod scf;
pub use scf::PersistScf;
mod restore;
pub use restore::RestoreFromRustiQ;

mod post_scf;
pub use post_scf::{
    PostHfMethod, PostScfError, PostScfExecutor, PostScfMethod, PostScfMp2Error, PostScfMp2Result,
    PostScfSession,
};
