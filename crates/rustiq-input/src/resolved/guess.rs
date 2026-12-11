use super::serialize_finite;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize)]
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

// Use an internally tagged newtype variant instead of flattening during
// deserialization. Both the outer guess and the distribution can then reject
// unknown fields without changing the existing wire format or public enum.
impl<'de> Deserialize<'de> for Guess {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(tag = "type", deny_unknown_fields)]
        enum Wire {
            CoreHamiltonian {
                perturbation: Option<Distribution>,
            },
            OneElectron {
                perturbation: Option<Distribution>,
            },
            Random(Distribution),
            Zero {},
        }

        Ok(match Wire::deserialize(deserializer)? {
            Wire::CoreHamiltonian { perturbation } => Self::CoreHamiltonian { perturbation },
            Wire::OneElectron { perturbation } => Self::OneElectron { perturbation },
            Wire::Random(distribution) => Self::Random { distribution },
            Wire::Zero {} => Self::Zero,
        })
    }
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
