#![allow(
    unknown_lints,
    reason = "assert_is_empty is only available starting with Clippy 1.99"
)]
#![allow(
    clippy::assert_is_empty,
    reason = "Idiomatic is_empty assertions express the test intent without typed empty collections"
)]
#![allow(
    clippy::unwrap_used,
    reason = "Integration tests and their fixture helpers intentionally panic on unexpected failures"
)]

use std::{
    env, fs,
    io::Cursor,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{SystemTime, UNIX_EPOCH},
};

use rustiq_core::{basis::BasisStore, persistence::EriCache};

fn temp_root(test_name: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    env::temp_dir().join(format!(
        "rustiq-{test_name}-{}-{unique}",
        std::process::id()
    ))
}

fn prepare_basis_store(temp_root: &Path) {
    let basis_dir = temp_root.join("rustiq").join("basis_sets");
    // This is test setup cleanup; a missing temporary directory is harmless.
    drop(fs::remove_dir_all(temp_root));
    let store = BasisStore::new(&basis_dir);
    store
        .import(Cursor::new(include_bytes!("data/sto-3g.json")))
        .unwrap();
}

fn run_rustiq(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .args(args)
        .output()
        .unwrap()
}

fn run_rustiq_with_data_home(args: &[&str], data_home: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .args(args)
        .env("FORCE_HYPERLINK", "0")
        .env("RUSTIQ_DATA_HOME", data_home)
        .env("RUSTIQ_CACHE_HOME", data_home.join("cache"))
        .output()
        .unwrap()
}

fn run_rustiq_with_data_and_cache_home(
    args: &[&str],
    data_home: &Path,
    cache_home: &Path,
) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .args(args)
        .env("RUSTIQ_DATA_HOME", data_home)
        .env("RUSTIQ_CACHE_HOME", cache_home)
        .output()
        .unwrap()
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "CLI failed with stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn assert_error(output: &Output) {
    assert!(
        !output.status.success(),
        "CLI succeeded unexpectedly with stdout:\n{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn color_options_and_environment_control_terminal_styling() {
    let always = Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .args([
            "--color",
            "always",
            "geometry",
            "info",
            "samples/h2/molecule.xyz",
        ])
        .env("NO_COLOR", "1")
        .env_remove("RUSTIQ_COLOR")
        .output()
        .unwrap();
    assert_success(&always);
    let stdout = String::from_utf8_lossy(&always.stdout);
    assert!(
        stdout.contains("\x1b["),
        "--color always should force ANSI: {stdout}"
    );

    let never = Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .args([
            "--color",
            "never",
            "geometry",
            "info",
            "samples/h2/molecule.xyz",
        ])
        .env("RUSTIQ_COLOR", "always")
        .output()
        .unwrap();
    assert_success(&never);
    assert!(!String::from_utf8_lossy(&never.stdout).contains("\x1b["));

    let env_always = Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .args(["geometry", "info", "samples/h2/molecule.xyz"])
        .env("RUSTIQ_COLOR", "always")
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    assert_success(&env_always);
    assert!(String::from_utf8_lossy(&env_always.stdout).contains("\x1b["));
}

#[test]
fn color_option_applies_to_help_even_when_stdout_is_piped() {
    let output = Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .args(["--color", "always", "--help"])
        .env_remove("NO_COLOR")
        .env_remove("RUSTIQ_COLOR")
        .output()
        .unwrap();
    assert_success(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("\x1b["));
}

#[test]
fn color_option_controls_runtime_diagnostics() {
    let always = Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .args(["--color", "always", "geometry", "info", "missing.xyz"])
        .env_remove("NO_COLOR")
        .env_remove("RUSTIQ_COLOR")
        .output()
        .unwrap();
    assert_error(&always);
    assert!(String::from_utf8_lossy(&always.stderr).contains("\x1b["));

    let never = Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .args(["--color", "never", "geometry", "info", "missing.xyz"])
        .env_remove("NO_COLOR")
        .env_remove("RUSTIQ_COLOR")
        .output()
        .unwrap();
    assert_error(&never);
    assert!(!String::from_utf8_lossy(&never.stderr).contains("\x1b["));
}

fn strip_ansi(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut visible = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index..].starts_with(b"\x1b[") {
            index += 2;
            while index < bytes.len() && !(0x40..=0x7e).contains(&bytes[index]) {
                index += 1;
            }
            index += usize::from(index < bytes.len());
        } else {
            let character = input[index..].chars().next().unwrap();
            let end = index + character.len_utf8();
            visible.extend_from_slice(&bytes[index..end]);
            index = end;
        }
    }
    String::from_utf8(visible).unwrap()
}

#[test]
#[cfg(feature = "online")]
fn test_online_basis_commands_are_available_with_default_features() {
    let basis_help = Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .args(["basis", "--help"])
        .output()
        .unwrap();
    assert!(basis_help.status.success());
    assert!(
        String::from_utf8_lossy(&basis_help.stdout).contains("download"),
        "basis help should expose download when the online feature is enabled"
    );

    let list_help = Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .args(["basis", "list", "--help"])
        .output()
        .unwrap();
    assert!(list_help.status.success());
    assert!(
        String::from_utf8_lossy(&list_help.stdout).contains("--online"),
        "basis list help should expose --online when the online feature is enabled"
    );
}

#[test]
#[cfg(not(feature = "online"))]
fn test_online_basis_commands_are_hidden_without_online_feature() {
    let basis_help = Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .args(["basis", "--help"])
        .output()
        .unwrap();
    assert!(basis_help.status.success());
    assert!(
        !String::from_utf8_lossy(&basis_help.stdout).contains("download"),
        "basis help should hide download when the online feature is disabled"
    );

    let list_help = Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .args(["basis", "list", "--help"])
        .output()
        .unwrap();
    assert!(list_help.status.success());
    assert!(
        !String::from_utf8_lossy(&list_help.stdout).contains("--online"),
        "basis list help should hide --online when the online feature is disabled"
    );
}

#[test]
fn test_cli_h2_sample_converges_and_prints_reference_energy() {
    let temp_root = temp_root("cli-sample");
    prepare_basis_store(&temp_root);

    let output =
        run_rustiq_with_data_home(&["run", "samples/h2/sto-3g/calculation.toml"], &temp_root);

    assert_success(&output);

    let stdout = strip_ansi(&String::from_utf8_lossy(&output.stdout));
    let version_output = run_rustiq(&["--version", "--verbose"]);
    assert_success(&version_output);
    let version_text = String::from_utf8(version_output.stdout).unwrap();
    let metadata_line = |label: &str| {
        version_text
            .lines()
            .find(|line| line.trim_start().starts_with(label))
            .unwrap()
            .split_once(label)
            .unwrap()
            .1
            .trim()
    };
    let commit = metadata_line("Git commit");
    let status = metadata_line("Status");
    let banner_lines: Vec<_> = stdout.lines().collect();
    let version_index = banner_lines
        .iter()
        .position(|line| line.trim() == format!("v{}", env!("CARGO_PKG_VERSION")))
        .unwrap();
    let build_line = banner_lines[version_index + 1].trim();
    assert!(build_line.contains(&format!("Build: {}", &commit[..12.min(commit.len())])));
    if status != "clean" {
        assert!(build_line.ends_with(&format!("({status})")));
    }
    assert!(stdout.contains("SCF converged after 2 iterations."));
    assert!(stdout.contains("Total Energy (including nuclear repulsion): -1.116759 Hartree"));
    assert!(stdout.contains("Overlap effective rank: 2/2 (0 discarded"));
    let stdout = stdout.replace('\\', "/");
    let expected_geometry = Path::new("samples/h2/sto-3g")
        .join("..")
        .join("molecule.xyz")
        .display()
        .to_string()
        .replace('\\', "/");
    assert!(stdout.contains(&format!("Calculation\n  Geometry      {expected_geometry}")));
    assert!(stdout.contains("  Atoms         2"));
    assert!(stdout.contains("  Charge        0"));
    assert!(stdout.contains("  Multiplicity  1"));
    assert!(stdout.contains("  Coordinates   Bohr (input: Angstrom)"));
    assert!(stdout.contains("  HF            RHF (requested: Auto)"));
    assert!(stdout.contains("  Basis         STO-3G (2 functions)"));
    assert!(stdout.contains("Requested calculation (canonical TOML)"));
    assert!(stdout.contains("method = \"Auto\""));
    assert!(stdout.contains("max_iterations = 100"));
    assert!(stdout.contains("Requested geometry (canonical XYZ, Angstrom)"));
    assert_eq!(stdout.matches("H 0 0 -0.37").count(), 1);
    assert_eq!(stdout.matches("H 0 0 0.37").count(), 1);
    for hidden_section in [
        "Original calculation (TOML source)",
        "Original geometry (XYZ source",
        "Resolved configuration (canonical TOML)",
        "Resolved geometry (canonical XYZ",
    ] {
        assert!(
            !stdout.contains(hidden_section),
            "unexpected {hidden_section}"
        );
    }
}

#[test]
fn test_cli_shows_canonical_request_without_original_source_dump() {
    let temp_root = temp_root("cli-original-input");
    prepare_basis_store(&temp_root);
    let input_dir = temp_root.join("input");
    fs::create_dir_all(&input_dir).unwrap();
    let toml = "# Keep the original path and formatting\n[basis]\nname = 'sto-3g'\n\n[molecule]\ngeometry = 'molecule.xyz'  # relative to this file\n";
    let xyz = "2\nHydrogen molecule -- original comment\nH  0  0  -0.370000000123456789\nH  0  0   0.370000000123456789\n";
    let calculation_path = input_dir.join("calculation.toml");
    fs::write(&calculation_path, toml).unwrap();
    fs::write(input_dir.join("molecule.xyz"), xyz).unwrap();

    let output =
        run_rustiq_with_data_home(&["run", calculation_path.to_str().unwrap()], &temp_root);
    assert_success(&output);

    let stdout = strip_ansi(&String::from_utf8(output.stdout).unwrap());
    assert!(stdout.contains("Requested calculation (canonical TOML)"));
    assert!(stdout.contains("name = \"sto-3g\""));
    assert!(stdout.contains("geometry = \"molecule.xyz\""));
    assert!(stdout.contains("Requested geometry (canonical XYZ, Angstrom)"));
    assert!(stdout.contains("H 0 0 -0.3700000001234568"));
    assert!(stdout.contains("Calculation\n"));
    assert!(stdout.contains(&format!(
        "Geometry      {}",
        input_dir.join("molecule.xyz").display()
    )));
    assert!(!stdout.contains("Keep the original path and formatting"));
    assert!(!stdout.contains("Hydrogen molecule -- original comment"));
    assert!(!stdout.contains("relative to this file"));
    assert!(!stdout.contains("Resolved configuration (canonical TOML)"));
    assert!(!stdout.contains("Resolved geometry (canonical XYZ"));
}

#[test]
fn test_cli_h2_sample_uses_eri_cache_when_enabled_in_runfile() {
    let temp_root = temp_root("cli-enabled-eri-cache");
    prepare_basis_store(&temp_root);
    let cache_root = temp_root.join("cache");

    let output = run_rustiq_with_data_and_cache_home(
        &["run", "samples/h2/sto-3g/calculation-cache.toml"],
        &temp_root,
        &cache_root,
    );
    assert_success(&output);

    let first_stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!first_stdout.contains("AO ERIs "));
    assert!(!String::from_utf8_lossy(&output.stderr).contains("AO ERIs "));
    if cfg!(feature = "experimental-stored-integral") {
        assert!(!first_stdout.contains("AO ERI cache:"));
        assert!(EriCache::new(cache_root).entries().unwrap().is_empty());
        return;
    }
    let stored_line = first_stdout
        .lines()
        .find(|line| line.starts_with("AO ERI cache: stored as "))
        .expect("first run should report cache publication");
    let target = stored_line
        .strip_prefix("AO ERI cache: stored as ")
        .unwrap();
    assert!(target.contains('-'));

    let output = run_rustiq_with_data_and_cache_home(
        &["run", "samples/h2/sto-3g/calculation-cache.toml"],
        &temp_root,
        &cache_root,
    );
    assert_success(&output);
    assert!(String::from_utf8_lossy(&output.stdout)
        .lines()
        .any(|line| line == format!("AO ERI cache: hit {target}")));
    assert!(!String::from_utf8_lossy(&output.stderr).contains("AO ERIs "));

    let entries = EriCache::new(cache_root).entries().unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].verified);
    assert!(entries[0].name.is_some());
}

#[test]
fn cache_list_names_old_entries_and_remove_accepts_names() {
    let root = tempfile::tempdir().unwrap();
    let fingerprint = "a".repeat(64);
    fs::create_dir_all(root.path().join("eri").join(&fingerprint)).unwrap();
    let directory = root.path().to_str().unwrap();
    let output = run_rustiq(&["cache", "list", "--cache-dir", directory]);
    assert_success(&output);
    let cache = EriCache::new(root.path());
    let name = cache.entries().unwrap()[0].name.clone().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    for expected in [
        "NAME",
        "FINGERPRINT",
        "SIZE",
        "STATUS",
        "invalid",
        "unknown",
        &name,
        &fingerprint,
    ] {
        assert!(stdout.contains(expected));
    }
    assert_success(&run_rustiq(&[
        "cache",
        "remove",
        &name,
        "--cache-dir",
        directory,
    ]));
    assert_error(&run_rustiq(&[
        "cache",
        "remove",
        &name,
        "--cache-dir",
        directory,
    ]));
    let output = run_rustiq(&["cache", "list", "--cache-dir", directory]);
    assert_success(&output);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "No cache entries found."
    );
}

#[test]
#[cfg_attr(
    feature = "experimental-stored-integral",
    ignore = "requires native ERI cache publication"
)]
fn calculation_succeeds_when_cache_names_cannot_be_written() {
    let root = temp_root("cache-names-unavailable");
    prepare_basis_store(&root);
    let cache_root = root.join("cache");
    fs::create_dir(&cache_root).unwrap();
    fs::write(cache_root.join("names"), "not a directory").unwrap();
    let output = run_rustiq_with_data_and_cache_home(
        &["run", "samples/h2/sto-3g/calculation-cache.toml"],
        &root,
        &cache_root,
    );
    assert_success(&output);
    assert!(String::from_utf8_lossy(&output.stdout)
        .lines()
        .any(|line| line.starts_with("AO ERI cache: stored as ")));
    let entries = EriCache::new(&cache_root).entries().unwrap();
    assert!(entries[0].verified);
    assert!(entries[0].name.is_none());
    let stored_stdout = String::from_utf8_lossy(&output.stdout);
    let line = stored_stdout
        .lines()
        .find(|line| line.starts_with("AO ERI cache: stored as "))
        .unwrap();
    let fingerprint = line.strip_prefix("AO ERI cache: stored as ").unwrap();
    assert_eq!(fingerprint.len(), 64);
    let output = run_rustiq_with_data_and_cache_home(
        &["run", "samples/h2/sto-3g/calculation-cache.toml"],
        &root,
        &cache_root,
    );
    assert_success(&output);
    assert!(String::from_utf8_lossy(&output.stdout)
        .lines()
        .any(|line| line == format!("AO ERI cache: hit {fingerprint}")));
    assert_success(&run_rustiq(&[
        "cache",
        "remove",
        fingerprint,
        "--cache-dir",
        cache_root.to_str().unwrap(),
    ]));
}

#[test]
fn test_cli_cache_is_disabled_when_runfile_omits_cache_section() {
    let temp_root = temp_root("cli-cache-disabled-by-default");
    prepare_basis_store(&temp_root);
    let cache_root = temp_root.join("cache");

    let output = run_rustiq_with_data_and_cache_home(
        &[
            "run",
            "samples/h2/sto-3g/calculation.toml",
            "--cache-dir",
            cache_root.to_str().unwrap(),
        ],
        &temp_root,
        &cache_root,
    );
    assert_success(&output);

    assert!(!String::from_utf8_lossy(&output.stdout).contains("AO ERI cache:"));
    assert!(EriCache::new(cache_root).entries().unwrap().is_empty());
}

#[test]
fn test_cli_json_output_has_no_cache_message() {
    let temp_root = temp_root("cli-json-eri-cache");
    prepare_basis_store(&temp_root);
    let cache_root = temp_root.join("cache");

    let output = run_rustiq_with_data_and_cache_home(
        &[
            "run",
            "samples/h2/sto-3g/calculation-cache.toml",
            "--format",
            "json",
        ],
        &temp_root,
        &cache_root,
    );
    assert_success(&output);
    serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap();
    assert!(!String::from_utf8_lossy(&output.stdout).contains("AO ERI cache:"));
}

#[test]
fn test_cli_h2_sample_runs_mp2_when_requested() {
    let temp_root = temp_root("cli-sample-mp2");
    prepare_basis_store(&temp_root);

    let output = run_rustiq_with_data_home(
        &["run", "samples/h2/sto-3g/mp2_calculation.toml"],
        &temp_root,
    );

    assert_success(&output);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("SCF converged after 2 iterations."));
    assert!(stdout.contains("RHF MP2 correlation energy: -0.013138 Hartree"));
    assert!(stdout.contains("RHF MP2 total energy (including nuclear repulsion):"));
}

#[test]
fn cli_percentage_budgets_preserve_h2_energies() {
    let directory = tempfile::tempdir().unwrap();
    prepare_basis_store(directory.path());
    fs::write(
        directory.path().join("molecule.xyz"),
        include_str!("../samples/h2/molecule.xyz"),
    )
    .unwrap();
    let path = directory.path().join("calculation.toml");
    let run = |budget| {
        let input = include_str!("../samples/h2/sto-3g/mp2_calculation.toml")
            .replace("../molecule.xyz", "molecule.xyz");
        fs::write(
            &path,
            format!("{input}memory_limit = '{budget}'\n[integrals]\nmemory_limit = '{budget}'\n"),
        )
        .unwrap();
        let output = run_rustiq_with_data_home(
            &["run", path.to_str().unwrap(), "--format", "json"],
            directory.path(),
        );
        assert_success(&output);
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let fixed = run("512 MiB");
    let percentage = run("75%");
    assert_eq!(
        fixed["calculation"]["hf"]["total_energy"],
        percentage["calculation"]["hf"]["total_energy"]
    );
    assert!(percentage["calculation"]["mp2"].is_object());
    assert_eq!(
        fixed["calculation"]["mp2"],
        percentage["calculation"]["mp2"]
    );
}

#[test]
fn test_cli_h2_mp2_fails_when_hf_does_not_converge() {
    let temp_root = temp_root("cli-sample-mp2-unconverged");
    prepare_basis_store(&temp_root);

    let toml_path = temp_root.join("calculation.toml");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("samples")
            .join("h2")
            .join("molecule.xyz"),
        temp_root.join("molecule.xyz"),
    )
    .unwrap();
    let molecule_path = "molecule.xyz";
    fs::write(
        &toml_path,
        format!(
            r#"
[basis]
name = "sto-3g"

[molecule]
geometry = "{molecule_path}"

[method.hf]
method = "Rhf"
max_iterations = 1

[method.hf.guess]
type = "CoreHamiltonian"

[method.mp2]
"#
        ),
    )
    .unwrap();

    let output = run_rustiq_with_data_home(&["run", toml_path.to_str().unwrap()], &temp_root);

    assert_eq!(output.status.code(), Some(3));

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stdout.contains("RHF MP2 correlation energy"));
    assert!(stderr.contains("MP2 requires converged HF orbitals"));
}

#[test]
fn test_cli_hf_outcomes_preserve_text_and_json_output() {
    let directory = tempfile::tempdir().unwrap();
    prepare_basis_store(directory.path());
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/h2/molecule.xyz"),
        directory.path().join("molecule.xyz"),
    )
    .unwrap();
    let path = directory.path().join("calculation.toml");
    for method in ["Rhf", "Uhf"] {
        for (iterations, converged) in [(1, false), (100, true)] {
            fs::write(
                &path,
                format!(
                    r#"
[basis]
name = "sto-3g"
[molecule]
geometry = "molecule.xyz"
[method.hf]
method = "{method}"
max_iterations = {iterations}
[method.hf.guess]
type = "CoreHamiltonian"
"#
                ),
            )
            .unwrap();
            let output =
                run_rustiq_with_data_home(&["run", path.to_str().unwrap()], directory.path());
            assert_eq!(output.status.code(), Some(if converged { 0 } else { 3 }));
            let text = String::from_utf8_lossy(&output.stdout);
            assert!(text.contains(if converged {
                "SCF converged after"
            } else {
                "SCF did not converge after 1 iterations."
            }));
            if method == "Uhf" {
                assert!(text.contains(if converged {
                    "Spin <S^2>:"
                } else {
                    "Spin <S^2> (unconverged orbitals):"
                }));
            } else {
                assert!(!text.contains("Spin <S^2>"));
            }
            let output = run_rustiq_with_data_home(
                &["run", path.to_str().unwrap(), "--format", "json"],
                directory.path(),
            );
            assert_eq!(output.status.code(), Some(if converged { 0 } else { 3 }));
            let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(value["schema_version"], 1);
            assert_eq!(value["calculation"]["hf"]["converged"], converged);
            assert_eq!(value["calculation"]["hf"]["method"], method.to_uppercase());
            let spin = value["calculation"]["hf"].get("spin");
            if method == "Uhf" {
                let spin = spin.expect("UHF spin diagnostic");
                assert!(spin["s_squared"].is_number());
                assert!(spin["spin_contamination"].is_number());
            } else {
                assert!(spin.is_none());
            }
            assert!(value["calculation"].get("mp2").is_none());
            if !converged {
                assert_eq!(value["calculation"]["hf"]["iterations"], 1);
            }
        }
    }
}

#[test]
fn test_cli_open_shell_uhf_sample_converges() {
    let temp_root = temp_root("cli-open-shell-uhf-sample");
    prepare_basis_store(&temp_root);

    let output =
        run_rustiq_with_data_home(&["run", "samples/oh/sto-3g/calculation.toml"], &temp_root);

    assert_success(&output);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Resolved HF method: UHF"));
    assert!(stdout.contains("SCF converged after"));
    assert!(stdout.contains("Total Energy (including nuclear repulsion): -74.362669 Hartree"));
    assert!(stdout.contains("Spin <S^2>:"));
    assert!(stdout.contains("Spin contamination:"));
}

#[test]
fn test_cli_oh_sample_runs_mp2_when_requested() {
    let temp_root = temp_root("cli-open-shell-uhf-mp2-sample");
    prepare_basis_store(&temp_root);

    let output = run_rustiq_with_data_home(
        &["run", "samples/oh/sto-3g/mp2_calculation.toml"],
        &temp_root,
    );

    assert_success(&output);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Resolved HF method: UHF"));
    // Numerical OH UMP2 agreement is covered by the core and PySCF reference tests.
    assert!(stdout.contains("UHF MP2 correlation energy:"));
    assert!(stdout.contains("UHF MP2 total energy (including nuclear repulsion):"));
}

#[test]
fn test_cli_uhf_mp2_fails_when_hf_does_not_converge() {
    let temp_root = temp_root("cli-open-shell-uhf-mp2-unconverged");
    prepare_basis_store(&temp_root);

    let toml_path = temp_root.join("calculation.toml");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("samples")
            .join("oh")
            .join("oh.xyz"),
        temp_root.join("oh.xyz"),
    )
    .unwrap();
    let molecule_path = "oh.xyz";
    fs::write(
        &toml_path,
        format!(
            r#"
[basis]
name = "sto-3g"

[molecule]
geometry = "{molecule_path}"
multiplicity = 2

[method.hf]
method = "Uhf"
max_iterations = 1

[method.hf.guess]
type = "CoreHamiltonian"

[method.mp2]
"#
        ),
    )
    .unwrap();

    let output = run_rustiq_with_data_home(&["run", toml_path.to_str().unwrap()], &temp_root);

    assert_eq!(output.status.code(), Some(3));

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stdout.contains("UHF MP2 correlation energy"));
    assert!(stdout.contains("Spin <S^2> (unconverged orbitals):"));
    assert!(stderr.contains("MP2 requires converged HF orbitals"));
}

#[test]
fn test_cli_rejects_removed_output_section() {
    let temp_root = temp_root("cli-sample-quiet-scf");
    prepare_basis_store(&temp_root);

    let toml_path = temp_root.join("calculation.toml");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/h2/molecule.xyz"),
        temp_root.join("molecule.xyz"),
    )
    .unwrap();
    let molecule_path = "molecule.xyz";
    fs::write(
        &toml_path,
        format!(
            r#"
[basis]
name = "sto-3g"

[molecule]
geometry = "{molecule_path}"

[output]
scf = "Quiet"
"#
        ),
    )
    .unwrap();

    let output = run_rustiq_with_data_home(&["run", toml_path.to_str().unwrap()], &temp_root);

    assert_error(&output);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("output"));
}

#[test]
fn test_cli_invalid_runfile_reports_grouped_nickel_diagnostics() {
    let output = run_rustiq(&["run", "samples/invalid_diagnostics.toml"]);

    assert_error(&output);

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("rustiq::runfile::nickel"));
    assert!(
        stderr.contains("runfile contains 4 configuration error(s)"),
        "{stderr}"
    );
    assert!(stderr.contains("The basis set must be written as a string."));
    assert!(stderr.contains("The HF iteration limit must be an integer greater than zero."));
    assert!(stderr.contains("The HF convergence threshold must be a positive finite number."));
    assert!(stderr.contains("samples/invalid_diagnostics.toml:9:19"));
    assert!(stderr.contains("The MP2 frozen orbital count must be a non-negative integer."));
    assert!(stderr.contains("expected a count of frozen orbitals"));
}

#[test]
fn test_cli_scientific_errors_label_the_original_runfile() {
    let directory = tempfile::tempdir().unwrap();
    prepare_basis_store(directory.path());
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/h2/molecule.xyz"),
        directory.path().join("molecule.xyz"),
    )
    .unwrap();
    let path = directory.path().join("scientific-input.toml");
    for (fields, expected, label, source_line) in [
        (
            "[molecule]\ncharge = 1\nmultiplicity = 2\n[method.hf]\nmethod = 'Rhf'\n",
            "RHF requires a closed-shell singlet",
            "requested HF method",
            "method = 'Rhf'",
        ),
        (
            "[method.hf.orthogonalization]\nlinear_dependency_threshold = 1.0\n",
            "effective overlap rank",
            "SCF configuration",
            "linear_dependency_threshold = 1.0",
        ),
        (
            "[method.hf]\n[method.mp2]\nfrozen_orbitals = 2\n",
            "frozen orbitals (2)",
            "frozen orbital count",
            "frozen_orbitals = 2",
        ),
        (
            "[molecule]\ncharge = 1\nmultiplicity = 1\n[method.hf]\n",
            "invalid electron configuration",
            "spin multiplicity",
            "multiplicity = 1",
        ),
    ] {
        fs::write(
            &path,
            format!("# user source\n[basis]\nname = 'sto-3g'\n{fields}"),
        )
        .unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rustiq"))
            .args(["run", path.to_str().unwrap(), "--format", "json"])
            .env("RUSTIQ_DATA_HOME", directory.path())
            .env("RUSTIQ_AUTO_DOWNLOAD", "0")
            .env("NO_COLOR", "1")
            .output()
            .unwrap();
        assert_error(&output);
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8_lossy(&output.stderr);
        for text in [expected, label, source_line, "scientific-input.toml"] {
            assert!(
                stderr.contains(text),
                "missing {text:?} in diagnostic:\n{stderr}"
            );
        }
    }
}

#[test]
fn test_cli_uses_default_hf_when_requesting_mp2_without_hf_section() {
    let directory = tempfile::tempdir().unwrap();
    prepare_basis_store(directory.path());
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/h2/molecule.xyz"),
        directory.path().join("molecule.xyz"),
    )
    .unwrap();
    let path = directory.path().join("mp2-without-hf.toml");
    fs::write(&path, "[basis]\nname = 'sto-3g'\n[method.mp2]\n").unwrap();
    let output = run_rustiq_with_data_home(
        &["run", path.to_str().unwrap(), "--format", "json"],
        directory.path(),
    );
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("\"method\":\"RHF\""));
    assert!(stdout.contains("\"method\":\"RHF-MP2\""));
}

#[test]
fn test_cli_run_reports_grouped_geometry_diagnostics() {
    let temp_root = temp_root("invalid-geometry-diagnostics");
    fs::create_dir_all(&temp_root).unwrap();
    let geometry_path = temp_root.join("broken.xyz");
    fs::write(
        &geometry_path,
        "3\nBroken molecule\nXx 0.0 0.0 0.0\nH nope 0.0 0.0\nHe 0.0 0.0\n",
    )
    .unwrap();
    let toml_path = temp_root.join("calculation.toml");
    let geometry_path = "broken.xyz";
    fs::write(
        &toml_path,
        format!(
            r#"
[basis]
name = "sto-3g"

[molecule]
geometry = "{geometry_path}"
"#
        ),
    )
    .unwrap();

    let output = run_rustiq(&["run", toml_path.to_str().unwrap()]);

    assert_error(&output);

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("geometry contains 3 atom line error(s)"));
}

#[test]
fn test_cli_run_reports_geometry_atom_count_diagnostic() {
    let temp_root = temp_root("invalid-geometry-atom-count");
    fs::create_dir_all(&temp_root).unwrap();
    let geometry_path = temp_root.join("broken.xyz");
    fs::write(&geometry_path, "two\nBroken molecule\nH 0.0 0.0 0.0\n").unwrap();
    let toml_path = temp_root.join("calculation.toml");
    let geometry_path = "broken.xyz";
    fs::write(
        &toml_path,
        format!(
            r#"
[basis]
name = "sto-3g"

[molecule]
geometry = "{geometry_path}"
"#
        ),
    )
    .unwrap();

    let output = run_rustiq(&["run", toml_path.to_str().unwrap()]);

    assert_error(&output);

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("invalid XYZ atom count"));
}

#[test]
fn test_basis_remove_ignores_missing_names() {
    let temp_root = temp_root("basis-remove-missing");
    prepare_basis_store(&temp_root);

    let output = run_rustiq_with_data_home(&["basis", "remove", "sto-3g", "missing"], &temp_root);

    assert_success(&output);
    let store = BasisStore::new(&temp_root.join("rustiq").join("basis_sets"));
    assert!(matches!(store.get("sto-3g"), Ok(None)));
}

#[test]
fn test_geometry_help_describes_transform_commands() {
    let output = run_rustiq(&["geometry", "--help"]);
    assert_success(&output);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Inspect and transform molecular geometry files"));
    assert!(stdout.contains("rotate"));
    assert!(stdout.contains("translate"));
    assert!(stdout.contains("center"));
    assert!(stdout.contains("oriente"));
    assert!(stdout.contains("isometry"));
}

#[test]
fn test_geometry_rotate_help_describes_axis_format() {
    let output = run_rustiq(&["geometry", "rotate", "--help"]);
    assert_success(&output);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains("<ANGLE> <AXIS>"));
    assert!(stdout.contains("Rotation angle in degrees"));
    assert!(stdout.contains("Rotation axis: x, y, z"));
    assert!(stdout.contains("--angle <ANGLE>"));
    assert!(stdout.contains("--axis <AXIS>"));
}

#[test]
fn test_geometry_center_help_lists_center_types() {
    let output = run_rustiq(&["geometry", "center", "--help"]);
    assert_success(&output);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains("geometry center [OPTIONS] <CENTER_TYPE>"));
    assert!(stdout.contains("--center <CENTER_TYPE>"));
    assert!(stdout.contains("Possible values:"));
    assert!(stdout.contains("mass"));
    assert!(stdout.contains("geometry"));
    assert!(stdout.contains("charge"));
}

#[test]
fn test_geometry_translate_writes_valid_xyz_to_stdout() {
    let output = run_rustiq(&[
        "geometry",
        "translate",
        "--dx",
        "1",
        "samples/h2/molecule.xyz",
    ]);
    assert_success(&output);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("2\nHydrogen molecule"));
    assert!(stdout.contains("H      1.000000     0.000000    -0.370000"));
    assert!(stdout.contains("H      1.000000     0.000000     0.370000"));
}

#[test]
fn test_geometry_translate_writes_output_file() {
    let temp_root = temp_root("geometry-translate-output");
    let output_path = temp_root.join("translated.xyz");
    fs::create_dir_all(&temp_root).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .args([
            "geometry",
            "translate",
            "--dy",
            "1",
            "--output",
            output_path.to_str().unwrap(),
            "samples/h2/molecule.xyz",
        ])
        .output()
        .unwrap();
    assert_success(&output);

    let contents = fs::read_to_string(output_path).unwrap();
    assert!(contents.contains("H      0.000000     1.000000    -0.370000"));
    assert!(contents.contains("H      0.000000     1.000000     0.370000"));
}

#[test]
fn test_geometry_rotate_rotates_coordinates() {
    let output = run_rustiq(&[
        "geometry",
        "rotate",
        "--angle",
        "180",
        "--axis",
        "y",
        "samples/h2/molecule.xyz",
    ]);
    assert_success(&output);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("H     -0.000000     0.000000     0.370000"));
    assert!(stdout.contains("H      0.000000     0.000000    -0.370000"));
}

#[test]
fn test_geometry_center_supports_geometric_centering() {
    let temp_root = temp_root("geometry-center");
    let input_path = temp_root.join("linear.xyz");
    fs::create_dir_all(&temp_root).unwrap();
    fs::write(&input_path, "2\nLinear\nH 0.0 0.0 0.0\nHe 2.0 0.0 0.0\n").unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .args([
            "geometry",
            "center",
            "--center",
            "geometry",
            input_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_success(&output);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("H     -1.000000     0.000000     0.000000"));
    assert!(stdout.contains("He     1.000000     0.000000     0.000000"));
}

#[test]
fn test_geometry_oriente_centers_mass_and_diagonalizes_inertia() {
    let temp_root = temp_root("geometry-oriente");
    let input_path = temp_root.join("bent.xyz");
    fs::create_dir_all(&temp_root).unwrap();
    fs::write(
        &input_path,
        "3\nBent\nO 1.0 2.0 0.5\nH 2.2 2.4 1.7\nH 0.4 3.1 1.2\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .args(["geometry", "oriente", input_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert_success(&output);

    let atoms = parse_xyz_atoms(&String::from_utf8(output.stdout).unwrap());
    let center = mass_center(&atoms);
    assert!(center.iter().all(|coord| coord.abs() < 1e-5));

    let inertia = inertia_tensor(&atoms);
    assert!(inertia[0][1].abs() < 1e-5);
    assert!(inertia[0][2].abs() < 1e-5);
    assert!(inertia[1][2].abs() < 1e-5);
}

#[test]
fn test_geometry_oriente_matches_cached_reference_output() {
    const CACHED_H2O_ORIENTED_OUTPUT: &str = "\
3 
 
O       0.00000000       0.00000000      -0.06568926
H       0.00000000      -0.75700000       0.52131074
H       0.00000000       0.75700000       0.52131074
";

    let output = run_rustiq(&["geometry", "oriente", "samples/h2o/h2o.xyz"]);
    assert_success(&output);

    let actual = parse_xyz_atoms(&String::from_utf8(output.stdout).unwrap());
    let expected = parse_xyz_atoms(CACHED_H2O_ORIENTED_OUTPUT);
    assert_xyz_atoms_close(&actual, &expected, 3e-6);
}

#[test]
fn test_geometry_isometry_applies_rotation_and_translation() {
    let temp_root = temp_root("geometry-isometry");
    let input_path = temp_root.join("point.xyz");
    fs::create_dir_all(&temp_root).unwrap();
    fs::write(&input_path, "1\nPoint\nH 1.0 0.0 0.0\n").unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .args([
            "geometry",
            "isometry",
            "--dy",
            "1",
            "--angle",
            "90",
            "--axis",
            "z",
            input_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_success(&output);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("H      0.000000     2.000000     0.000000"));
}

fn parse_xyz_atoms(xyz: &str) -> Vec<(String, [f64; 3])> {
    xyz.lines()
        .skip(2)
        .map(|line| {
            let mut fields = line.split_whitespace();
            let symbol = fields.next().unwrap().to_string();
            let x = fields.next().unwrap().parse().unwrap();
            let y = fields.next().unwrap().parse().unwrap();
            let z = fields.next().unwrap().parse().unwrap();
            (symbol, [x, y, z])
        })
        .collect()
}

fn assert_xyz_atoms_close(
    actual: &[(String, [f64; 3])],
    expected: &[(String, [f64; 3])],
    tolerance: f64,
) {
    assert_eq!(actual.len(), expected.len());
    for ((actual_symbol, actual_coords), (expected_symbol, expected_coords)) in
        actual.iter().zip(expected.iter())
    {
        assert_eq!(actual_symbol, expected_symbol);
        for (actual_coord, expected_coord) in actual_coords.iter().zip(expected_coords.iter()) {
            assert!(
                (actual_coord - expected_coord).abs() <= tolerance,
                "expected {expected_symbol} coordinate {expected_coord}, found {actual_coord}"
            );
        }
    }
}

fn mass_center(atoms: &[(String, [f64; 3])]) -> [f64; 3] {
    let total_mass: f64 = atoms.iter().map(|(symbol, _)| atomic_mass(symbol)).sum();
    let weighted_sum = atoms.iter().fold([0.0; 3], |mut sum, (symbol, position)| {
        let mass = atomic_mass(symbol);
        for axis in 0..3 {
            sum[axis] += mass * position[axis];
        }
        sum
    });

    [
        weighted_sum[0] / total_mass,
        weighted_sum[1] / total_mass,
        weighted_sum[2] / total_mass,
    ]
}

fn inertia_tensor(atoms: &[(String, [f64; 3])]) -> [[f64; 3]; 3] {
    atoms.iter().fold([[0.0; 3]; 3], |mut tensor, (symbol, r)| {
        let mass = atomic_mass(symbol);
        let radius_squared = r.iter().map(|coord| coord * coord).sum::<f64>();
        for row in 0..3 {
            for col in 0..3 {
                let kronecker_delta = if row == col { 1.0 } else { 0.0 };
                tensor[row][col] += mass * (radius_squared * kronecker_delta - r[row] * r[col]);
            }
        }
        tensor
    })
}

#[allow(
    clippy::panic,
    reason = "The test-only mass helper accepts only the explicit fixture elements above"
)]
fn atomic_mass(symbol: &str) -> f64 {
    match symbol {
        "H" => 1.008,
        "O" => 15.999,
        _ => panic!("unexpected test atom symbol: {symbol}"),
    }
}

#[test]
fn run_accepts_bare_filename_in_current_directory() {
    let root = tempfile::tempdir().unwrap();
    prepare_basis_store(root.path());
    fs::write(
        root.path().join("molecule.xyz"),
        include_bytes!("../samples/h2/molecule.xyz"),
    )
    .unwrap();
    fs::write(
        root.path().join("calculation.toml"),
        "[basis]\nname = \"sto-3g\"\n[molecule]\ngeometry = \"molecule.xyz\"\n[method.hf]\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .current_dir(root.path())
        .env("RUSTIQ_DATA_HOME", root.path())
        .args([
            "run",
            "calculation.toml",
            "--no-auto-download",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert_success(&output);
    serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap();
}

#[test]
fn run_resolves_file_resources_and_cli_cache_from_their_own_directories() {
    let root = tempfile::tempdir().unwrap();
    prepare_basis_store(root.path());
    let inputs = root.path().join("inputs");
    let nested_inputs = inputs.join("nested");
    let caller = root.path().join("caller");
    fs::create_dir_all(&nested_inputs).unwrap();
    fs::create_dir(&caller).unwrap();
    fs::write(
        inputs.join("molecule.xyz"),
        include_bytes!("../samples/h2/molecule.xyz"),
    )
    .unwrap();
    fs::write(
        nested_inputs.join("calculation.toml"),
        "[molecule]\ngeometry = \"../molecule.xyz\"\n[basis]\nname = \"sto-3g\"\n[cache]\nenabled = true\n[method.hf]\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .current_dir(&caller)
        .env("RUSTIQ_DATA_HOME", root.path())
        .args([
            "run",
            "../inputs/nested/calculation.toml",
            "--no-auto-download",
            "--cache-dir",
            "local-cache",
        ])
        .output()
        .unwrap();
    assert_success(&output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stdout = stdout.replace('\\', "/");
    let expected_geometry = Path::new("../inputs/nested")
        .join("..")
        .join("molecule.xyz")
        .display()
        .to_string()
        .replace('\\', "/");
    assert!(
        stdout.contains(&format!("Calculation\n  Geometry      {expected_geometry}")),
        "{stdout}"
    );
    assert_eq!(
        caller.join("local-cache").exists(),
        !cfg!(feature = "experimental-stored-integral")
    );
    assert!(!inputs.join("local-cache").exists());
}

#[test]
fn run_resolves_stdin_geometry_from_callers_directory() {
    use std::{io::Write, process::Stdio};
    let root = tempfile::tempdir().unwrap();
    prepare_basis_store(root.path());
    fs::write(
        root.path().join("molecule.xyz"),
        include_bytes!("../samples/h2/molecule.xyz"),
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .current_dir(root.path())
        .env("RUSTIQ_DATA_HOME", root.path())
        .args(["run", "--no-auto-download", "--format", "json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"[basis]\nname = \"sto-3g\"\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_success(&output);
    serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap();
}

#[test]
fn informational_and_invalid_arguments_keep_conventional_exit_codes() {
    for args in [["--help"], ["--version"]] {
        assert_eq!(run_rustiq(&args).status.code(), Some(0));
    }
    assert_eq!(run_rustiq(&["--invalid-option"]).status.code(), Some(2));
}
