use super::serialize_finite;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
// Serde does not support deny_unknown_fields alongside flatten. Nickel checks
// the closed guess records before they cross this boundary.
#[serde(tag = "type")]
pub enum Guess {
    CoreHamiltonian {
        perturbation: Option<Distribution>,
    },
    OneElectron {
        perturbation: Option<Distribution>,
    },
    Random {
        #[serde(flatten)]
        distribution: Distribution,
    },
    Zero,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "distribution", deny_unknown_fields)]
pub enum Distribution {
    Normal {
        #[serde(serialize_with = "serialize_finite")]
        mean: f64,
        #[serde(serialize_with = "serialize_finite")]
        std_dev: f64,
        seed: Option<u64>,
    },
    Uniform {
        #[serde(serialize_with = "serialize_finite")]
        min: f64,
        #[serde(serialize_with = "serialize_finite")]
        max: f64,
        seed: Option<u64>,
    },
}
