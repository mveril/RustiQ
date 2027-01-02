//! Explicit normalized-request V1 wire records, independent of frontend syntax.
use mendeleev::Element;
use std::num::{NonZeroU8, NonZeroUsize};

use serde::{Deserialize, Serialize};

use super::{
    calculation::{resolve_hf_method_v1, Guess},
    PortableError,
};
use crate::{
    calculation::CalculationRequest,
    config::{
        validated::{DiisSize, NonNegativeFiniteF64, PositiveFiniteF64},
        DiisConfig, HfConfig, HfMethod, IntegralConfig, MemoryLimit, MoleculeConfig, Mp2Config,
        OrthogonalizationConfig,
    },
    molecules::{Atom, Geometry, Units},
};

pub(crate) const REQUEST_PATH: &str = "request.json";
pub(crate) const MAX_REQUEST_BYTES: u64 = 64 * 1024 * 1024;
pub(crate) const REQUEST_VERSIONS: &[u32] = &[1, 2];

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RequestSnapshot {
    format: String,
    version: u32,
    units: CoordinateUnits,
    atoms: Vec<RequestAtom>,
    charge: i32,
    multiplicity: u8,
    basis: String,
    hf: RequestedHf,
    mp2: Option<RequestedMp2>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum CoordinateUnits {
    Bohr,
    Angstrom,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RequestAtom {
    atomic_number: u32,
    position: [f64; 3],
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum RequestedMethod {
    Auto,
    Rhf,
    Uhf,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RequestedHf {
    method: RequestedMethod,
    max_iterations: u64,
    convergence_threshold: f64,
    linear_dependency_threshold: f64,
    eri_schwarz_threshold: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    eri_strategy: Option<RequestedIntegralStrategy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    eri_representation: Option<RequestedIntegralRepresentation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    eri_auxiliary_basis: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    eri_memory_limit: Option<RequestedMemory>,
    diis: bool,
    diis_size: u64,
    guess: Guess,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum RequestedIntegralStrategy {
    Auto,
    Stored,
    Direct,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum RequestedIntegralRepresentation {
    DensityFitting,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RequestedMp2 {
    frozen_orbitals: u64,
    memory_limit: RequestedMemory,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum RequestedMemory {
    Auto,
    Fixed { bytes: u64 },
    Percentage { percent: u8 },
}

impl TryFrom<Units> for CoordinateUnits {
    type Error = PortableError;

    fn try_from(units: Units) -> Result<Self, Self::Error> {
        match units {
            Units::Bohr => Ok(Self::Bohr),
            Units::Angstrom => Ok(Self::Angstrom),
            _ => Err(PortableError::InvalidRequest(
                "unsupported coordinate unit".into(),
            )),
        }
    }
}

impl TryFrom<HfMethod> for RequestedMethod {
    type Error = PortableError;

    fn try_from(method: HfMethod) -> Result<Self, Self::Error> {
        match method {
            HfMethod::Auto => Ok(Self::Auto),
            HfMethod::Rhf => Ok(Self::Rhf),
            HfMethod::Uhf => Ok(Self::Uhf),
            _ => Err(PortableError::InvalidRequest(
                "unsupported HF method".into(),
            )),
        }
    }
}

fn requested_integral_strategy(
    strategy: crate::config::IntegralStrategy,
) -> Result<Option<RequestedIntegralStrategy>, PortableError> {
    use crate::config::IntegralStrategy;
    match strategy {
        IntegralStrategy::Auto => Ok(None),
        IntegralStrategy::Stored => Ok(Some(RequestedIntegralStrategy::Stored)),
        IntegralStrategy::Direct => Ok(Some(RequestedIntegralStrategy::Direct)),
        _ => Err(PortableError::InvalidRequest(
            "unsupported integral strategy".into(),
        )),
    }
}

impl RequestSnapshot {
    pub(crate) fn from_request(request: &CalculationRequest) -> Result<Self, PortableError> {
        let invalid = || PortableError::InvalidRequest("integer exceeds V1 u64 range".into());
        let hf = request.hf();
        let integrals = request.integrals();
        let needs_v2 = integrals.representation.value
            != crate::config::IntegralRepresentation::Conventional
            || integrals.strategy.value != crate::config::IntegralStrategy::Auto
            || !matches!(integrals.memory_limit.value, MemoryLimit::Auto)
            || request
                .mp2()
                .is_some_and(|mp2| matches!(mp2.memory_limit.value, MemoryLimit::Percentage(_)));
        let (eri_representation, eri_auxiliary_basis) = match &integrals.representation.value {
            crate::config::IntegralRepresentation::Conventional => (None, None),
            crate::config::IntegralRepresentation::DensityFitting(config) => (
                Some(RequestedIntegralRepresentation::DensityFitting),
                Some(config.auxiliary_basis.clone()),
            ),
        };
        Ok(Self {
            format: "rustiq-request".into(),
            version: if needs_v2 { 2 } else { 1 },
            units: CoordinateUnits::try_from(request.molecule().units)?,
            atoms: request
                .geometry()
                .atoms
                .iter()
                .map(|atom| RequestAtom {
                    atomic_number: atom.element.atomic_number(),
                    position: atom.position.into(),
                })
                .collect(),
            charge: request.molecule().charge.value,
            multiplicity: request.molecule().multiplicity.value.get(),
            basis: request.basis_name().into(),
            hf: RequestedHf {
                method: RequestedMethod::try_from(hf.method.value)?,
                max_iterations: u64::try_from(hf.max_iterations.get()).map_err(|_| invalid())?,
                convergence_threshold: hf.convergence_threshold.into_inner(),
                linear_dependency_threshold: hf
                    .orthogonalization
                    .linear_dependency_threshold
                    .value
                    .into_inner(),
                eri_schwarz_threshold: request
                    .integrals()
                    .schwarz_threshold
                    .value
                    .map(crate::config::validated::PositiveFiniteF64::into_inner),
                eri_strategy: requested_integral_strategy(integrals.strategy.value)?,
                eri_representation,
                eri_auxiliary_basis,
                eri_memory_limit: match request.integrals().memory_limit.value {
                    MemoryLimit::Auto => None,
                    MemoryLimit::Percentage(percentage) => Some(RequestedMemory::Percentage {
                        percent: percentage.get(),
                    }),
                    MemoryLimit::Fixed(bytes) => Some(RequestedMemory::Fixed {
                        bytes: bytes.as_u64(),
                    }),
                },
                diis: hf.diis.enabled,
                diis_size: u64::try_from(hf.diis.max_history.value.into_inner())
                    .map_err(|_| invalid())?,
                guess: hf.guess.value.into(),
            },
            mp2: request
                .mp2()
                .map(|mp2| {
                    Ok::<_, PortableError>(RequestedMp2 {
                        frozen_orbitals: u64::try_from(mp2.frozen_orbitals.value)
                            .map_err(|_| invalid())?,
                        memory_limit: match mp2.memory_limit.value {
                            MemoryLimit::Auto => RequestedMemory::Auto,
                            MemoryLimit::Percentage(percentage) => RequestedMemory::Percentage {
                                percent: percentage.get(),
                            },
                            MemoryLimit::Fixed(bytes) => RequestedMemory::Fixed {
                                bytes: bytes.as_u64(),
                            },
                        },
                    })
                })
                .transpose()?,
        })
    }

    pub(crate) fn version(&self) -> u32 {
        self.version
    }

    #[allow(
        clippy::too_many_lines,
        reason = "Validate and reconstruct each portable request component in one coherent conversion"
    )]
    pub(crate) fn to_request(&self) -> Result<CalculationRequest, PortableError> {
        if self.format != "rustiq-request" || !REQUEST_VERSIONS.contains(&self.version) {
            return Err(PortableError::UnsupportedVersion);
        }
        if self.version == 1
            && (self.hf.eri_representation.is_some() || self.hf.eri_auxiliary_basis.is_some())
        {
            return Err(PortableError::InvalidRequest(
                "density fitting requires request V2".into(),
            ));
        }
        if self.version == 1
            && (matches!(
                self.hf.eri_memory_limit,
                Some(RequestedMemory::Percentage { .. })
            ) || self
                .mp2
                .as_ref()
                .is_some_and(|mp2| matches!(mp2.memory_limit, RequestedMemory::Percentage { .. })))
        {
            return Err(PortableError::InvalidRequest(
                "percentage memory policy requires request V2".into(),
            ));
        }
        let invalid = || PortableError::InvalidRequest("invalid normalized request".into());
        if self.atoms.is_empty() {
            return Err(invalid());
        }
        let atoms = self
            .atoms
            .iter()
            .map(|atom| {
                let index = atom.atomic_number.checked_sub(1).ok_or_else(invalid)?;
                let element = *Element::list()
                    .get(usize::try_from(index).map_err(|_| invalid())?)
                    .ok_or_else(invalid)?;
                if !atom.position.iter().all(|v| v.is_finite()) {
                    return Err(invalid());
                }
                Ok(Atom::new(element, atom.position.into()))
            })
            .collect::<Result<Vec<_>, PortableError>>()?;
        self.hf
            .guess
            .validate()
            .map_err(|error| PortableError::InvalidRequest(error.to_string()))?;
        let hf = HfConfig {
            method: match self.hf.method {
                RequestedMethod::Auto => HfMethod::Auto,
                RequestedMethod::Rhf => HfMethod::Rhf,
                RequestedMethod::Uhf => HfMethod::Uhf,
            }
            .into(),
            max_iterations: NonZeroUsize::new(
                usize::try_from(self.hf.max_iterations).map_err(|_| invalid())?,
            )
            .ok_or_else(invalid)?,
            convergence_threshold: PositiveFiniteF64::try_new(self.hf.convergence_threshold)
                .map_err(|_| invalid())?,
            orthogonalization: OrthogonalizationConfig {
                linear_dependency_threshold: NonNegativeFiniteF64::try_new(
                    self.hf.linear_dependency_threshold,
                )
                .map_err(|_| invalid())?
                .into(),
            },
            guess: self.hf.guess.to_config().into(),
            diis: DiisConfig {
                enabled: self.hf.diis,
                max_history: DiisSize::try_new(
                    usize::try_from(self.hf.diis_size).map_err(|_| invalid())?,
                )
                .map_err(|_| invalid())?
                .into(),
            },
        };
        let request = CalculationRequest {
            geometry: Geometry::new(String::new(), atoms),
            molecule: MoleculeConfig {
                units: match self.units {
                    CoordinateUnits::Bohr => Units::Bohr,
                    CoordinateUnits::Angstrom => Units::Angstrom,
                },
                charge: self.charge.into(),
                multiplicity: NonZeroU8::new(self.multiplicity)
                    .ok_or_else(invalid)?
                    .into(),
            },
            basis_name: self.basis.clone(),
            hf,
            integrals: IntegralConfig {
                representation: match (self.hf.eri_representation, &self.hf.eri_auxiliary_basis) {
                    (
                        Some(RequestedIntegralRepresentation::DensityFitting),
                        Some(auxiliary_basis),
                    ) if !auxiliary_basis.trim().is_empty()
                        && !matches!(
                            self.hf.eri_strategy,
                            Some(RequestedIntegralStrategy::Direct)
                        ) =>
                    {
                        crate::config::IntegralRepresentation::DensityFitting(
                            crate::config::DensityFittingConfig::new(auxiliary_basis.clone()),
                        )
                    }
                    (None, None) => crate::config::IntegralRepresentation::Conventional,
                    _ => return Err(invalid()),
                }
                .into(),
                strategy: match self.hf.eri_strategy {
                    None | Some(RequestedIntegralStrategy::Auto) => {
                        crate::config::IntegralStrategy::Auto
                    }
                    Some(RequestedIntegralStrategy::Stored) => {
                        crate::config::IntegralStrategy::Stored
                    }
                    Some(RequestedIntegralStrategy::Direct) => {
                        crate::config::IntegralStrategy::Direct
                    }
                }
                .into(),
                memory_limit: match self.hf.eri_memory_limit {
                    None | Some(RequestedMemory::Auto) => MemoryLimit::Auto,
                    Some(RequestedMemory::Percentage { percent }) => MemoryLimit::Percentage(
                        crate::config::MemoryPercentage::new(percent).ok_or_else(invalid)?,
                    ),
                    Some(RequestedMemory::Fixed { bytes }) => {
                        if bytes == 0 || bytes > isize::MAX as u64 {
                            return Err(invalid());
                        }
                        MemoryLimit::Fixed(bytesize::ByteSize(bytes))
                    }
                }
                .into(),
                schwarz_threshold: self
                    .hf
                    .eri_schwarz_threshold
                    .map(PositiveFiniteF64::try_new)
                    .transpose()
                    .map_err(|_| invalid())?
                    .into(),
            },
            mp2: self
                .mp2
                .as_ref()
                .map(|mp2| {
                    Ok::<_, PortableError>(Mp2Config {
                        frozen_orbitals: usize::try_from(mp2.frozen_orbitals)
                            .map_err(|_| invalid())?
                            .into(),
                        memory_limit: match mp2.memory_limit {
                            RequestedMemory::Auto => MemoryLimit::Auto,
                            RequestedMemory::Percentage { percent } => MemoryLimit::Percentage(
                                crate::config::MemoryPercentage::new(percent)
                                    .ok_or_else(invalid)?,
                            ),
                            RequestedMemory::Fixed { bytes } => {
                                MemoryLimit::Fixed(bytesize::ByteSize(bytes))
                            }
                        }
                        .into(),
                    })
                })
                .transpose()?,
        };
        let molecule = request
            .molecule()
            .build(request.geometry().clone())
            .map_err(|error| PortableError::InvalidRequest(error.to_string()))?;
        resolve_hf_method_v1(request.hf().method.value, &molecule).ok_or_else(|| {
            PortableError::InvalidRequest("invalid V1 HF method resolution".into())
        })?;
        Ok(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn golden() -> Value {
        serde_json::from_str(include_str!(
            "../../tests/data/persistence/request-h2-v1.json"
        ))
        .unwrap()
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn eri_strategy_round_trips_and_old_records_default_to_auto() {
        for (text, expected) in [
            ("stored", crate::config::IntegralStrategy::Stored),
            ("direct", crate::config::IntegralStrategy::Direct),
        ] {
            let mut value = golden();
            value["hf"]["eri_strategy"] = json!(text);
            let request = serde_json::from_value::<RequestSnapshot>(value.clone())
                .unwrap()
                .to_request()
                .unwrap();
            assert_eq!(request.integrals().strategy.value, expected);
            // Accept the formerly emitted V1 extension, but do not write it as V1.
            value["version"] = json!(2);
            assert_eq!(
                serde_json::to_value(RequestSnapshot::from_request(&request).unwrap()).unwrap(),
                value
            );
        }
        let request = serde_json::from_value::<RequestSnapshot>(golden())
            .unwrap()
            .to_request()
            .unwrap();
        assert_eq!(
            request.integrals().strategy.value,
            crate::config::IntegralStrategy::Auto
        );
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn density_fitting_request_round_trips_with_an_explicit_auxiliary_basis() {
        let mut value = golden();
        value["version"] = json!(2);
        value["hf"]["eri_representation"] = json!("density-fitting");
        let from_json = |value| {
            serde_json::from_value::<RequestSnapshot>(value)
                .unwrap()
                .to_request()
        };
        assert!(from_json(value.clone()).is_err());
        value["hf"]["eri_auxiliary_basis"] = json!("6-31g");
        let request = from_json(value.clone()).unwrap();
        assert_eq!(
            request.integrals().representation.value,
            crate::config::IntegralRepresentation::DensityFitting(
                crate::config::DensityFittingConfig::new("6-31g")
            )
        );
        assert_eq!(
            serde_json::to_value(RequestSnapshot::from_request(&request).unwrap()).unwrap(),
            value,
        );
        value["version"] = json!(1);
        assert!(from_json(value).is_err());
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn percentage_memory_limits_round_trip_as_unresolved_policies() {
        let mut value = golden();
        value["version"] = json!(2);
        value["hf"]["eri_memory_limit"] = json!({"kind": "percentage", "percent": 75});
        value["mp2"] = json!({
            "frozen_orbitals": 0,
            "memory_limit": {"kind": "percentage", "percent": 25}
        });
        let request = serde_json::from_value::<RequestSnapshot>(value.clone())
            .unwrap()
            .to_request()
            .unwrap();
        assert_eq!(
            request.integrals().memory_limit.value,
            MemoryLimit::Percentage(crate::config::MemoryPercentage::new(75).unwrap())
        );
        assert_eq!(
            serde_json::to_value(RequestSnapshot::from_request(&request).unwrap()).unwrap(),
            value
        );

        let mut mislabeled = value.clone();
        mislabeled["version"] = json!(1);
        assert!(serde_json::from_value::<RequestSnapshot>(mislabeled)
            .unwrap()
            .to_request()
            .is_err());

        for path in ["/hf/eri_memory_limit/percent", "/mp2/memory_limit/percent"] {
            for invalid in [json!(0), json!(101), json!(-1), json!(12.5)] {
                let mut invalid_value = value.clone();
                *invalid_value.pointer_mut(path).unwrap() = invalid;
                assert!(serde_json::from_value::<RequestSnapshot>(invalid_value)
                    .and_then(|snapshot| snapshot.to_request().map_err(serde::de::Error::custom))
                    .is_err());
            }
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn eri_memory_limit_round_trips_and_rejects_zero() {
        let mut value = golden();
        value["hf"]["eri_memory_limit"] = json!({"kind": "fixed", "bytes": 513});
        let schema: Value = serde_json::from_str(include_str!(
            "../../../../schemas/request-snapshot-v1.schema.json"
        ))
        .unwrap();
        assert!(schema["$defs"]["hf"]["properties"]
            .get("eri_memory_limit")
            .is_some());
        let request = serde_json::from_value::<RequestSnapshot>(value.clone())
            .unwrap()
            .to_request()
            .unwrap();
        assert_eq!(
            request.integrals().memory_limit.value,
            MemoryLimit::Fixed(bytesize::ByteSize::b(513))
        );
        value["version"] = json!(2);
        assert_eq!(
            serde_json::to_value(RequestSnapshot::from_request(&request).unwrap()).unwrap(),
            value
        );
        value["hf"]["eri_memory_limit"]["bytes"] = json!(0);
        assert!(serde_json::from_value::<RequestSnapshot>(value)
            .unwrap()
            .to_request()
            .is_err());
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn element_list_is_ordered_by_atomic_number() {
        for (index, element) in Element::list().iter().enumerate() {
            assert_eq!(element.atomic_number(), u32::try_from(index + 1).unwrap());
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn schema_and_decoder_require_diis_size_even_when_disabled() {
        let schema: Value = serde_json::from_str(include_str!(
            "../../../../schemas/request-snapshot-v1.schema.json"
        ))
        .unwrap();
        assert!(schema["$defs"]["hf"]["required"]
            .as_array()
            .unwrap()
            .contains(&json!("diis_size")));
        for enabled in [false, true] {
            let mut value = golden();
            value["hf"]["diis"] = json!(enabled);
            value["hf"]["diis_size"] = json!(17);
            let snapshot: RequestSnapshot = serde_json::from_value(value.clone()).unwrap();
            let request = snapshot.to_request().unwrap();
            assert_eq!(request.hf().diis.enabled, enabled);
            assert_eq!(request.hf().diis.max_history.value.into_inner(), 17);
            assert_eq!(
                serde_json::to_value(RequestSnapshot::from_request(&request).unwrap()).unwrap()
                    ["hf"]["diis_size"],
                json!(17)
            );
            value["hf"].as_object_mut().unwrap().remove("diis_size");
            assert!(serde_json::from_value::<RequestSnapshot>(value).is_err());
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn unsigned_wire_limits_and_checked_domain_conversions() {
        let schema: Value = serde_json::from_str(include_str!(
            "../../../../schemas/request-snapshot-v1.schema.json"
        ))
        .unwrap();
        for (definition, field) in [
            ("hf", "max_iterations"),
            ("hf", "diis_size"),
            ("mp2", "frozen_orbitals"),
        ] {
            assert_eq!(
                schema["$defs"][definition]["properties"][field]["maximum"],
                json!(u64::MAX)
            );
            let mut value = golden();
            value["mp2"] = json!({"frozen_orbitals":0,"memory_limit":{"kind":"auto"}});
            value[definition][field] = json!(u64::MAX);
            let snapshot: RequestSnapshot = serde_json::from_value(value.clone()).unwrap();
            let decoded = snapshot.to_request();
            assert_eq!(decoded.is_ok(), usize::try_from(u64::MAX).is_ok());
            if let Ok(request) = decoded {
                assert_eq!(
                    serde_json::to_value(RequestSnapshot::from_request(&request).unwrap()).unwrap()
                        [definition][field],
                    json!(u64::MAX)
                );
            }
            for invalid in ["-1", "18446744073709551616"] {
                let encoded = serde_json::to_string(&value)
                    .unwrap()
                    .replace("18446744073709551615", invalid);
                assert!(serde_json::from_str::<RequestSnapshot>(&encoded).is_err());
            }
            // A 32-bit reader must reject this valid V1 integer, not truncate it.
            value[definition][field] = json!(u64::from(u32::MAX) + 1);
            let snapshot: RequestSnapshot = serde_json::from_value(value).unwrap();
            assert_eq!(snapshot.to_request().is_ok(), usize::BITS > 32);
        }
    }
}
