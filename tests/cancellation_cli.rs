#![cfg(unix)]

use std::{
    io::{BufRead, BufReader, Read},
    path::Path,
    process::{Command, Stdio},
};

#[test]
fn sigint_during_integrals_exits_130_without_publishing() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir().expect("temporary directory");
    let basis = dir.path().join("basis");
    std::fs::create_dir(&basis).expect("basis store");
    std::fs::copy(
        root.join("tests/data/reference/RustiQ/basis_sets/sto-3g.json"),
        basis.join("sto-3g.json"),
    )
    .expect("basis fixture");
    let artifact = dir.path().join("cancelled.rustiq");
    let mut child = Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .current_dir(root)
        .env("RUSTIQ_DATA_BASIS", &basis)
        .env("RUSTIQ_CACHE_HOME", dir.path().join("cache"))
        .env("RAYON_NUM_THREADS", "2")
        .args([
            "run",
            "samples/benzene/sto-3g/calculation.toml",
            "--artifact",
        ])
        .arg(&artifact)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("launch rustiq");
    let mut stdout = BufReader::new(child.stdout.take().expect("stdout pipe"));
    let started = stdout.by_ref().lines().any(|line| {
        line.expect("read progress")
            .contains("Building electron repulsion integrals")
    });
    if started {
        assert!(Command::new("kill")
            .args(["-INT", &child.id().to_string()])
            .status()
            .expect("send SIGINT")
            .success());
    }
    std::io::copy(&mut stdout, &mut std::io::sink()).expect("drain stdout");
    let output = child.wait_with_output().expect("wait for rustiq");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        started,
        "calculation never reached integral construction: {stderr}"
    );
    assert_eq!(output.status.code(), Some(130), "{stderr}");
    assert!(
        stderr.contains("rustiq::calculation::cancelled"),
        "{stderr}"
    );
    assert!(!artifact.exists());
}
