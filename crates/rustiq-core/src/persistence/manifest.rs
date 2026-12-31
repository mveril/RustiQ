use std::collections::BTreeMap;

use relative_path::RelativePathBuf;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::{Sha256Digest, COMPACT_ERI_REPRESENTATION};

pub(crate) fn validate_metadata(value: &Value) -> Result<(), String> {
    fn walk(value: &Value, depth: usize, nodes: &mut usize) -> Result<(), String> {
        *nodes += 1;
        if depth > 64 || *nodes > 10_000 {
            return Err("metadata exceeds the supported nesting or item limit".into());
        }
        match value {
            Value::Null => Err("metadata does not support null values".into()),
            Value::Number(number) => {
                if number
                    .as_u64()
                    .is_some_and(|integer| integer > i64::MAX as u64)
                {
                    return Err("metadata integers must fit in signed 64-bit range".into());
                }
                if number.as_i64().is_none()
                    && number.as_u64().is_none()
                    && !number.as_f64().is_some_and(f64::is_finite)
                {
                    return Err("metadata numbers must be finite representable values".into());
                }
                Ok(())
            }
            Value::Array(values) => values
                .iter()
                .try_for_each(|value| walk(value, depth + 1, nodes)),
            Value::Object(fields) => fields
                .values()
                .try_for_each(|value| walk(value, depth + 1, nodes)),
            Value::Bool(_) | Value::String(_) => Ok(()),
        }
    }
    if !value.is_object() {
        return Err("portable metadata must be a dictionary".into());
    }
    walk(value, 0, &mut 0_usize)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ManifestKind {
    IntegralCache,
    Portable,
    Unknown(String),
}

impl ManifestKind {
    pub(crate) fn as_str(&self) -> &str {
        match self {
            Self::IntegralCache => "integral-cache",
            Self::Portable => "portable",
            Self::Unknown(value) => value,
        }
    }
}

impl Serialize for ManifestKind {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for ManifestKind {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Ok(match value.as_str() {
            "integral-cache" => Self::IntegralCache,
            "portable" => Self::Portable,
            _ => Self::Unknown(value),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Manifest {
    pub format: String,
    pub format_version: u32,
    pub kind: ManifestKind,
    pub producer: Producer,
    pub scientific_identity: ScientificIdentityManifest,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub metadata: Value,
    pub artifacts: BTreeMap<String, ArtifactManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calculation: Option<SnapshotManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<SnapshotManifest>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<SourceManifest>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SourceManifest {
    pub original_name: String,
    pub path: String,
    pub version: u32,
    pub size: u64,
    pub digest: Sha256Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SnapshotManifest {
    pub path: String,
    pub version: u32,
    pub size: u64,
    pub digest: Sha256Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Producer {
    pub name: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ScientificIdentityManifest {
    pub version: u32,
    pub digest: Sha256Digest,
}

/// Representation-specific metadata for a persisted artifact.
///
/// Known representations are decoded into typed variants. Unknown representations
/// retain their attributes so newer manifests remain inspectable by older readers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(crate) enum ArtifactAttributes {
    AoEri(AoEriAttributes),
    Unknown(BTreeMap<String, Value>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AoEriAttributes {
    pub basis_functions: usize,
    pub computation_version: u32,
}

// Keep the folder-cache/domain API while defining a pointer-width-independent wire record.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AoEriAttributesV1 {
    basis_functions: u64,
    computation_version: u32,
}
impl Serialize for AoEriAttributes {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        AoEriAttributesV1 {
            basis_functions: u64::try_from(self.basis_functions)
                .map_err(serde::ser::Error::custom)?,
            computation_version: self.computation_version,
        }
        .serialize(serializer)
    }
}
impl<'de> Deserialize<'de> for AoEriAttributes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = AoEriAttributesV1::deserialize(deserializer)?;
        Ok(Self {
            basis_functions: usize::try_from(wire.basis_functions)
                .map_err(serde::de::Error::custom)?,
            computation_version: wire.computation_version,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ArtifactManifest {
    pub path: RelativePathBuf,
    pub size: u64,
    pub representation: String,
    pub digest: Sha256Digest,
    pub attributes: ArtifactAttributes,
}

#[derive(Deserialize)]
struct RawArtifactManifest {
    path: RelativePathBuf,
    size: u64,
    representation: String,
    digest: Sha256Digest,
    #[serde(default)]
    attributes: BTreeMap<String, Value>,
}

impl<'de> Deserialize<'de> for ArtifactManifest {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = RawArtifactManifest::deserialize(deserializer)?;
        let attributes = decode_attributes(&raw.representation, raw.attributes)
            .map_err(serde::de::Error::custom)?;

        Ok(Self {
            path: raw.path,
            size: raw.size,
            representation: raw.representation,
            digest: raw.digest,
            attributes,
        })
    }
}

fn decode_attributes(
    representation: &str,
    raw: BTreeMap<String, Value>,
) -> Result<ArtifactAttributes, serde_json::Error> {
    if representation == COMPACT_ERI_REPRESENTATION {
        let value = Value::Object(raw.into_iter().collect());
        return serde_json::from_value(value).map(ArtifactAttributes::AoEri);
    }

    Ok(ArtifactAttributes::Unknown(raw))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::persistence::{
        AO_ERI_COMPUTATION_VERSION, AO_ERI_PATH, FORMAT_NAME, FORMAT_VERSION,
        SCIENTIFIC_IDENTITY_VERSION,
    };

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn manifest_v1_json_matches_golden_shape() {
        let mut artifacts = BTreeMap::new();
        artifacts.insert(
            "ao_eri".to_string(),
            ArtifactManifest {
                path: RelativePathBuf::from(AO_ERI_PATH),
                size: 176,
                representation: COMPACT_ERI_REPRESENTATION.to_string(),
                digest: Sha256Digest::from([0x22; 32]),
                attributes: ArtifactAttributes::AoEri(AoEriAttributes {
                    basis_functions: 2,
                    computation_version: AO_ERI_COMPUTATION_VERSION,
                }),
            },
        );

        let manifest = Manifest {
            calculation: None,
            request: None,
            sources: Vec::new(),
            format: FORMAT_NAME.to_string(),
            format_version: FORMAT_VERSION,
            kind: ManifestKind::IntegralCache,
            producer: Producer {
                name: "RustiQ".to_string(),
                version: "0.1.0".to_string(),
            },
            scientific_identity: ScientificIdentityManifest {
                version: SCIENTIFIC_IDENTITY_VERSION,
                digest: Sha256Digest::from([0x11; 32]),
            },
            metadata: Value::Null,
            artifacts,
        };

        let json = serde_json::to_string_pretty(&manifest).unwrap();
        assert_eq!(
            json,
            concat!(
                "{\n",
                "  \"format\": \"rustiq-persistence\",\n",
                "  \"format_version\": 1,\n",
                "  \"kind\": \"integral-cache\",\n",
                "  \"producer\": {\n",
                "    \"name\": \"RustiQ\",\n",
                "    \"version\": \"0.1.0\"\n",
                "  },\n",
                "  \"scientific_identity\": {\n",
                "    \"version\": 1,\n",
                "    \"digest\": \"sha256:1111111111111111111111111111111111111111111111111111111111111111\"\n",
                "  },\n",
                "  \"artifacts\": {\n",
                "    \"ao_eri\": {\n",
                "      \"path\": \"arrays/integrals/ao-eri.npy\",\n",
                "      \"size\": 176,\n",
                "      \"representation\": \"rustiq-compact-eri-v1\",\n",
                "      \"digest\": \"sha256:2222222222222222222222222222222222222222222222222222222222222222\",\n",
                "      \"attributes\": {\n",
                "        \"basis_functions\": 2,\n",
                "        \"computation_version\": 1\n",
                "      }\n",
                "    }\n",
                "  }\n",
                "}"
            )
        );
        assert_eq!(serde_json::from_str::<Manifest>(&json).unwrap(), manifest);
    }

    proptest! {
        #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
        fn unknown_manifest_kind_round_trips(value in "[A-Za-z0-9_-]{1,64}") {
            prop_assume!(value != "integral-cache");

            let kind = ManifestKind::Unknown(value.clone());
            let json = serde_json::to_string(&kind).unwrap();
            let restored: ManifestKind = serde_json::from_str(&json).unwrap();

            prop_assert_eq!(restored, ManifestKind::Unknown(value));
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn unknown_artifact_attributes_are_preserved() {
        let json = r#"{
            "format": "rustiq-persistence",
            "format_version": 1,
            "kind": "future-state",
            "producer": {"name": "RustiQ", "version": "0.2.0"},
            "scientific_identity": {
                "version": 1,
                "digest": "sha256:1111111111111111111111111111111111111111111111111111111111111111"
            },
            "artifacts": {
                "future": {
                    "path": "arrays/post-hf/future.npy",
                    "size": 42,
                    "representation": "rustiq-future-state-v3",
                    "digest": "sha256:2222222222222222222222222222222222222222222222222222222222222222",
                    "attributes": {
                        "engine_version": 7,
                        "spin": "alpha"
                    }
                }
            }
        }"#;

        let manifest: Manifest = serde_json::from_str(json).unwrap();
        let artifact = manifest.artifacts.get("future").unwrap();
        let ArtifactAttributes::Unknown(attributes) = &artifact.attributes else {
            panic!("unknown representation must retain raw attributes");
        };
        assert_eq!(
            attributes.get("engine_version"),
            Some(&serde_json::json!(7))
        );
        assert_eq!(attributes.get("spin"), Some(&serde_json::json!("alpha")));

        let encoded = serde_json::to_value(&manifest).unwrap();
        assert_eq!(
            encoded["artifacts"]["future"]["attributes"]["engine_version"],
            serde_json::json!(7)
        );
        assert_eq!(
            encoded["artifacts"]["future"]["attributes"]["spin"],
            serde_json::json!("alpha")
        );
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn malformed_known_attributes_are_rejected() {
        let json = r#"{
            "format": "rustiq-persistence",
            "format_version": 1,
            "kind": "integral-cache",
            "producer": {"name": "RustiQ", "version": "0.1.0"},
            "scientific_identity": {
                "version": 1,
                "digest": "sha256:1111111111111111111111111111111111111111111111111111111111111111"
            },
            "artifacts": {
                "ao_eri": {
                    "path": "arrays/integrals/ao-eri.npy",
                    "size": 176,
                    "representation": "rustiq-compact-eri-v1",
                    "digest": "sha256:2222222222222222222222222222222222222222222222222222222222222222",
                    "attributes": {
                        "basis_functions": "not-an-integer",
                        "computation_version": 1
                    }
                }
            }
        }"#;

        assert!(serde_json::from_str::<Manifest>(json).is_err());
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn manifest_rejects_invalid_digest_strings() {
        let json = r#"{
            "format": "rustiq-persistence",
            "format_version": 1,
            "kind": "integral-cache",
            "producer": {"name": "RustiQ", "version": "0.1.0"},
            "scientific_identity": {"version": 1, "digest": "banana"},
            "artifacts": {}
        }"#;

        assert!(serde_json::from_str::<Manifest>(json).is_err());
    }
}

#[cfg(test)]
mod wire_tests {
    use super::*;

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn ao_dimension_wire_is_u64_with_checked_host_conversion() {
        let encoded = format!(
            r#"{{"basis_functions":{},"computation_version":1}}"#,
            u64::MAX
        );
        let result = serde_json::from_str::<AoEriAttributes>(&encoded);
        assert_eq!(result.is_ok(), usize::try_from(u64::MAX).is_ok());
        if let Ok(attributes) = result {
            assert_eq!(serde_json::to_string(&attributes).unwrap(), encoded);
        }
        for invalid in ["-1", "18446744073709551616"] {
            assert!(serde_json::from_str::<AoEriAttributes>(
                &encoded.replace("18446744073709551615", invalid)
            )
            .is_err());
        }
    }
}

/// Portable wire format is independent of the single-artifact directory cache.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PortableManifest {
    pub format: String,
    pub format_version: u32,
    pub kind: ManifestKind,
    pub producer: Producer,
    #[serde(default)]
    pub sources: Vec<SourceManifest>,
    pub calculations: Vec<PortableCalculation>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PortableCalculation {
    pub id: String,
    pub scientific_identity: ScientificIdentityManifest,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub metadata: Value,
    pub request: SnapshotManifest,
    pub calculation: SnapshotManifest,
    pub artifacts: BTreeMap<String, ArtifactManifest>,
}
