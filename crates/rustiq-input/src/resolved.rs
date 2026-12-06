//! Editable frontend records, independent of input syntax and source locations.
//!
//! Parsers apply the Nickel contracts. Direct construction and Serde access
//! are for editing or transport. Use the runfile exporters to validate edited
//! records against the contracts before sharing them.
mod basis;
mod cache;
mod calculation;
mod diis;
mod error;
mod guess;
mod hf;
mod integral;
mod method;
mod molecule;
mod mp2;
mod orthogonalization;

pub use basis::ResolvedBasisConfig;
pub use cache::ResolvedCacheConfig;
pub use calculation::ResolvedCalculationConfig;
pub use diis::ResolvedDiisConfig;
pub use error::ResolutionError;
pub use guess::{Distribution, Guess};
pub use hf::{HfMethod, ResolvedHfConfig};
pub use integral::ResolvedIntegralConfig;
pub use method::ResolvedMethodConfig;
pub use molecule::{validate_geometry_path, ResolvedMoleculeConfig, Units};
pub use mp2::ResolvedMp2Config;
pub use orthogonalization::ResolvedOrthogonalizationConfig;

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "Serde serializer callbacks receive references"
)]
fn serialize_finite<S: serde::Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    if !value.is_finite() {
        return Err(serde::ser::Error::custom(
            "configuration numbers must be finite",
        ));
    }
    serializer.serialize_f64(*value)
}
