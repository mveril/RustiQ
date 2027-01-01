#![allow(
    clippy::unwrap_used,
    reason = "Tests fail immediately on unexpected fixture errors"
)]

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::TempDir;

fn run(directory: &Path, input: &Path, format: &str) -> Output {
    let store = directory.join("data/rustiq/basis_sets");
    fs::create_dir_all(&store).unwrap();
    fs::write(
        store.join("sto-3g.json"),
        include_bytes!("data/sto-3g.json"),
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .current_dir(directory)
        .env("RUSTIQ_DATA_HOME", directory.join("data"))
        .env("RUSTIQ_AUTO_DOWNLOAD", "0")
        .args(["--color", "always", "run"])
        .arg(input)
        .args(["--format", format])
        .output()
        .unwrap()
}

fn fixture() -> TempDir {
    let directory = tempfile::tempdir().unwrap();
    fs::create_dir_all(directory.path().join("inputs/nested")).unwrap();
    fs::write(
        directory.path().join("inputs/molecule.xyz"),
        "2\nH2\nH 0 0 0\nH 0 0 0.74\n",
    )
    .unwrap();
    directory
}

fn batch_validator() -> jsonschema::Validator {
    let mut schema: serde_json::Value =
        serde_json::from_str(include_str!("../schemas/batch-output-v1.schema.json")).unwrap();
    let calculation_schema: serde_json::Value =
        serde_json::from_str(include_str!("../schemas/calculation-output-v1.schema.json")).unwrap();
    if schema.get("$defs").is_none() {
        schema["$defs"] = serde_json::json!({});
    }
    schema["$defs"]
        .as_object_mut()
        .expect("batch schema definitions are an object")
        .insert("calculation".into(), calculation_schema);
    for outcome in schema["properties"]["calculations"]["items"]["oneOf"]
        .as_array_mut()
        .unwrap()
    {
        if outcome["properties"]["result"].is_object() {
            outcome["properties"]["result"]["$ref"] =
                serde_json::Value::String("#/$defs/calculation".to_owned());
        }
    }
    jsonschema::validator_for(&schema).expect("valid batch JSON Schema")
}

#[test]
fn native_imports_and_resources_work_from_another_directory() {
    let directory = fixture();
    let root = directory.path();
    fs::write(
        root.join("inputs/nested/base.toml"),
        "[molecule]\ngeometry = 'molecule.xyz'\n[basis]\nname = 'sto-3g'\n",
    )
    .unwrap();
    fs::write(
        root.join("inputs/common.ncl"),
        "import \"nested/base.toml\"",
    )
    .unwrap();
    let input = root.join("inputs/calculation.NCL");
    fs::write(&input, "import \"common.ncl\"").unwrap();
    let output = run(root, &input, "json");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let native: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(native["schema_version"], 1);
    assert_eq!(native["calculation"]["hf"]["converged"], true);
    let toml = root.join("inputs/calculation.toml");
    fs::write(&toml, "[basis]\nname = 'sto-3g'\n").unwrap();
    let output = run(root, &toml, "json");
    let baseline: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_matching_hf_reports(&native, baseline);
    let relative = run(root, Path::new("inputs/calculation.NCL"), "json");
    assert!(
        relative.status.success(),
        "{}",
        String::from_utf8_lossy(&relative.stderr)
    );
    assert_matching_hf_reports(&native, serde_json::from_slice(&relative.stdout).unwrap());
    fs::write(&input, "[import \"common.ncl\"]").unwrap();
    let output = run(root, &input, "json");
    assert!(output.status.success());
    assert_matching_hf_reports(&native, serde_json::from_slice(&output.stdout).unwrap());
}

fn assert_matching_hf_reports(expected: &serde_json::Value, mut actual: serde_json::Value) {
    let hf = &mut actual["calculation"]["hf"];
    let expected_hf = &expected["calculation"]["hf"];
    for field in [
        "electronic_energy",
        "total_energy",
        "delta_energy",
        "residual_norm",
    ] {
        approx::assert_abs_diff_eq!(
            hf[field].as_f64().unwrap(),
            expected_hf[field].as_f64().unwrap(),
            epsilon = 1e-12,
        );
        hf[field] = expected_hf[field].clone();
    }
    assert_eq!(&actual, expected);
}

#[test]
fn batch_continues_after_error_and_preserves_order_and_json() {
    let directory = fixture();
    let input = directory.path().join("inputs/batch.ncl");
    fs::write(&input, "std.array.map (fun geometry => { basis.name = \"sto-3g\", molecule.geometry = geometry }) [\"molecule.xyz\", \"missing.xyz\", \"molecule.xyz\"]").unwrap();
    let output = run(directory.path(), &input, "json");
    assert!(!output.status.success());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        batch_validator().is_valid(&value),
        "invalid batch JSON: {value}"
    );
    assert_eq!(value["kind"], "batch");
    let entries = value["calculations"].as_array().unwrap();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0]["status"], "success");
    assert_eq!(entries[1]["status"], "error");
    assert!(entries[1]["error"]["message"].is_string());
    assert_eq!(
        entries[1]["error"]["code"],
        "rustiq::run::geometry_read_failed"
    );
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../schemas/batch-output-v1.schema.json")).unwrap();
    let error_schema = &schema["properties"]["calculations"]["items"]["oneOf"][1];
    assert_eq!(
        entries[1]["status"],
        error_schema["properties"]["status"]["const"]
    );
    for field in error_schema["required"].as_array().unwrap() {
        assert!(entries[1].get(field.as_str().unwrap()).is_some());
    }
    assert_eq!(entries[1].as_object().unwrap().len(), 2);
    assert_eq!(entries[1]["error"].as_object().unwrap().len(), 2);
    assert_eq!(entries[2]["status"], "success");
    assert_eq!(entries[0]["result"], entries[2]["result"]);
    assert!(!entries[0].as_object().unwrap().contains_key("index"));
    let validator = batch_validator();
    assert!(validator.is_valid(&value), "invalid batch JSON: {value}");
    let mut invalid = value.clone();
    invalid["calculations"][0]["result"]["calculation"]["hf"]
        .as_object_mut()
        .unwrap()
        .remove("total_energy");
    assert!(
        !validator.is_valid(&invalid),
        "accepted malformed batch JSON"
    );
    let mut missing = value.clone();
    missing.as_object_mut().unwrap().remove("kind");
    assert!(
        !validator.is_valid(&missing),
        "accepted missing batch field"
    );
    let text = run(directory.path(), &input, "text");
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("Calculation 3/3"));
    assert!(text.contains("2 succeeded, 0 non-converged, 1 failed"));
}

#[test]
fn configuration_errors_abort_before_execution_and_keep_import_sources() {
    let directory = fixture();
    let input = directory.path().join("inputs/error.ncl");
    for source in ["[]", "[{ basis.name = \"sto-3g\" }, { basis.name = 42 }]"] {
        fs::write(&input, source).unwrap();
        let output = run(directory.path(), &input, "json");
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(output.stdout, [] as [u8; 0]);
    }
    let bad = directory.path().join("inputs/nested/bad.ncl");
    for source in ["{ basis.name = 42 }", "{ basis.name = "] {
        fs::write(&bad, source).unwrap();
        fs::write(&input, "import \"nested/bad.ncl\"").unwrap();
        let output = run(directory.path(), &input, "json");
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("bad.ncl"));
    }
    fs::write(&input, "import \"absent.ncl\"").unwrap();
    let output = run(directory.path(), &input, "json");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("absent.ncl"));
}

#[test]
fn batch_reports_non_convergence_and_mp2_error_then_continues() {
    let directory = fixture();
    let input = directory.path().join("inputs/scf.ncl");
    fs::write(&input, "[ { basis.name = \"sto-3g\", method.hf.max_iterations = 1 }, { basis.name = \"sto-3g\", method.hf.max_iterations = 1, method.mp2 = {} }, { basis.name = \"sto-3g\" } ]").unwrap();
    let output = run(directory.path(), &input, "json");
    assert_eq!(output.status.code(), Some(4));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["calculations"][0]["status"], "non_converged");
    assert_eq!(
        value["calculations"][0]["result"]["calculation"]["hf"]["converged"],
        false
    );
    assert!(
        batch_validator().is_valid(&value),
        "invalid mixed batch JSON: {value}"
    );
    assert_eq!(value["calculations"][1]["status"], "error");
    assert_eq!(value["calculations"][2]["status"], "success");
}

#[cfg(target_os = "linux")]
#[test]
fn json_output_write_failure_is_fatal() {
    use std::fs::File;

    let directory = fixture();
    let input = directory.path().join("inputs/batch.ncl");
    fs::write(
        &input,
        "[{ basis.name = \"sto-3g\", method.hf.max_iterations = 1 }, { basis.name = \"sto-3g\" }]",
    )
    .unwrap();
    let store = directory.path().join("data/rustiq/basis_sets");
    fs::create_dir_all(&store).unwrap();
    fs::write(
        store.join("sto-3g.json"),
        include_bytes!("data/sto-3g.json"),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .current_dir(directory.path())
        .env("RUSTIQ_DATA_HOME", directory.path().join("data"))
        .env("RUSTIQ_AUTO_DOWNLOAD", "0")
        .args(["run"])
        .arg(input)
        .args(["--format", "json"])
        .stdout(File::create("/dev/full").unwrap())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn documented_dissociation_study_parses_all_calculations() {
    let input = rustiq_input::parse_nickel(
        "samples/h2/dissociation/rhf-uhf.ncl",
        include_str!("../samples/h2/dissociation/rhf-uhf.ncl"),
    )
    .unwrap();
    assert_eq!(input.len(), 1004);
    for (basis_index, basis) in ["6-31g", "cc-pvdz"].into_iter().enumerate() {
        for (method_index, method) in ["RHF", "UHF"].into_iter().enumerate() {
            let start = (basis_index * 2 + method_index) * 251;
            for (offset, distance) in [(0, 0.5), (250, 3.0)] {
                let calculation = &input[start + offset];
                let metadata = calculation.metadata.as_map();
                assert_eq!(metadata["basis"], basis);
                assert_eq!(metadata["method"], method);
                assert_eq!(metadata["bond_length"], distance);
                assert!(calculation.molecule.geometry.path().is_none());
            }
        }
    }
}

#[test]
fn inline_geometry_diagnostics_highlight_multiple_original_source_values() {
    let directory = fixture();
    let root = directory.path();
    let input = root.join("inputs/broken.ncl");
    fs::write(
        &input,
        r#"{ basis.name = "sto-3g", molecule.geometry = {
            atoms = [["Xx", "bad", 0, 0], ["H", 0, 0, true]]
        } }"#,
    )
    .unwrap();
    let output = run(root, &input, "json");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    for expected in ["broken.ncl", "atoms[0].element", "atoms[0].x", "atoms[1].z"] {
        assert!(stderr.contains(expected), "{stderr}");
    }

    let imported = root.join("inputs/imported.ncl");
    fs::write(&imported, r#"import "broken.ncl""#).unwrap();
    let output = run(root, &imported, "json");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("broken.ncl"), "{stderr}");
    assert!(stderr.contains("atoms[0].element"), "{stderr}");
}
