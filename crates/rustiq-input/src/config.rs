//! Configuration records, independent of input syntax and source locations.
//!
//! Parsers apply the Nickel contracts. Direct construction and Serde access
//! are for editing or transport. Validate edited records explicitly before
//! sharing them or passing them to the scientific builder.
mod basis;
mod cache;
mod calculation;
mod diis;
mod error;
mod guess;
mod hf;
mod integral;
mod metadata;
mod method;
mod molecule;
mod mp2;
mod orthogonalization;

pub use basis::BasisConfig;
pub use cache::CacheConfig;
pub use calculation::{CalculationConfig, CalculationConfigData};
pub use diis::DiisConfig;
pub use error::ConversionError;
pub use guess::{Distribution, Guess};
pub use hf::{HfConfig, HfMethod};
pub use integral::{IntegralConfig, IntegralRepresentation, IntegralStrategy};
pub use metadata::Metadata;
pub use method::MethodConfig;
pub use molecule::{
    validate_geometry_path, GeometryAtom, GeometryInput, InlineGeometry, MoleculeConfig, Units,
};
pub use mp2::Mp2Config;
pub use orthogonalization::OrthogonalizationConfig;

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
