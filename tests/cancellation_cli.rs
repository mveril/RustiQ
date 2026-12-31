#![cfg(unix)]

use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(30);

/// Always reap the subprocess, including after a timeout or assertion failure.
struct RunningChild(Child);

impl RunningChild {
    fn interrupt(&self) {
        assert!(Command::new("kill")
            .args(["-INT", &self.0.id().to_string()])
            .status()
            .expect("send SIGINT")
            .success());
    }

    fn finish(mut self) -> ExitStatus {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if self.0.try_wait().expect("poll rustiq").is_some() {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "rustiq did not exit after SIGINT"
            );
            thread::sleep(Duration::from_millis(10));
        }
        self.0.wait().expect("reap rustiq")
    }
}

impl Drop for RunningChild {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

fn drain(reader: impl Read + Send + 'static) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        BufReader::new(reader)
            .read_to_end(&mut bytes)
            .expect("drain pipe");
        bytes
    })
}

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
    let mut child = RunningChild(
        Command::new(env!("CARGO_BIN_EXE_rustiq"))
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
            .expect("launch rustiq"),
    );
    let stdout = child.0.stdout.take().expect("stdout pipe");
    let stderr = drain(child.0.stderr.take().expect("stderr pipe"));
    let (progress, started) = mpsc::channel();
    let reader = thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            if line
                .expect("read progress")
                .contains("Preparing electron repulsion integrals")
                && progress.send(()).is_err()
            {
                break;
            }
        }
    });
    started
        .recv_timeout(TIMEOUT)
        .expect("calculation did not reach integral construction");
    child.interrupt();
    let output = child.finish();
    reader.join().expect("stdout reader");
    let stderr = stderr.join().expect("stderr reader");
    let stderr = String::from_utf8_lossy(&stderr);
    assert_eq!(output.code(), Some(130), "{stderr}");
    assert!(
        stderr.contains("rustiq::calculation::cancelled"),
        "{stderr}"
    );
    assert!(!artifact.exists());
}

#[test]
fn sigint_in_batch_preserves_completed_entries_and_json_contract() {
    for json in [false, true] {
        interrupted_batch(json);
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "Keep the synchronized subprocess scenario and assertions together"
)]
fn interrupted_batch(json: bool) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir().expect("temporary directory");
    let basis = dir.path().join("basis");
    std::fs::create_dir(&basis).expect("basis store");
    std::fs::copy(
        root.join("tests/data/sto-3g.json"),
        basis.join("sto-3g.json"),
    )
    .expect("basis fixture");
    let geometry = std::fs::read(root.join("samples/h2/molecule.xyz")).expect("geometry fixture");
    std::fs::write(dir.path().join("first.xyz"), &geometry).expect("first geometry");
    let fifo = dir.path().join("second.xyz");
    assert!(Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("create FIFO")
        .success());
    // Opening the second geometry proves the first entry has completed, even
    // in JSON mode where progress is deliberately absent from stdout.
    let (ready_tx, ready) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let writer = thread::spawn(move || {
        let mut file = std::fs::File::create(fifo).expect("open geometry FIFO");
        ready_tx.send(()).expect("notify FIFO reader");
        if released.recv_timeout(TIMEOUT).is_ok() {
            file.write_all(&geometry).expect("release geometry reader");
        }
    });
    let input = dir.path().join("batch.ncl");
    std::fs::write(
        &input,
        r#"[
        { basis.name = "sto-3g", molecule.geometry = "first.xyz", integrals.strategy = "direct" },
        { basis.name = "sto-3g", molecule.geometry = "second.xyz" },
        { basis.name = "sto-3g", molecule.geometry = "must-not-be-read.xyz" },
    ]"#,
    )
    .expect("batch input");
    let artifact = dir.path().join("partial.rustiq");
    let mut command = Command::new(env!("CARGO_BIN_EXE_rustiq"));
    command
        .current_dir(root)
        .env("RUSTIQ_DATA_BASIS", &basis)
        .env("RUSTIQ_AUTO_DOWNLOAD", "0")
        .env("RUSTIQ_CACHE_HOME", dir.path().join("cache"))
        .env("RUSTIQ_COLOR", "never")
        .args(["run"])
        .arg(input)
        .arg("--artifact")
        .arg(&artifact)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if json {
        command.args(["--format", "json"]);
    }
    let mut child = RunningChild(command.spawn().expect("launch batch"));
    let stdout = drain(child.0.stdout.take().expect("stdout"));
    let stderr = child.0.stderr.take().expect("stderr");
    let (notice_tx, notice) = mpsc::channel();
    let stderr = thread::spawn(move || {
        let mut bytes = Vec::new();
        for line in BufReader::new(stderr).split(b'\n') {
            let line = line.expect("read stderr");
            if String::from_utf8_lossy(&line).contains("Cancellation requested")
                && notice_tx.send(()).is_err()
            {
                break;
            }
            bytes.extend_from_slice(&line);
            bytes.push(b'\n');
        }
        bytes
    });
    ready
        .recv_timeout(TIMEOUT)
        .expect("batch never opened second geometry");
    child.interrupt();
    notice
        .recv_timeout(TIMEOUT)
        .expect("SIGINT was not acknowledged");
    release.send(()).expect("release geometry");
    let status = child.finish();
    writer.join().expect("geometry writer");
    let stdout = stdout.join().expect("stdout reader");
    let stderr = stderr.join().expect("stderr reader");
    assert_eq!(
        status.code(),
        Some(130),
        "{}",
        String::from_utf8_lossy(&stderr)
    );
    assert!(String::from_utf8_lossy(&stderr).contains("rustiq::calculation::cancelled"));
    if json {
        let value: serde_json::Value = serde_json::from_slice(&stdout).expect("one JSON document");
        let mut schema: serde_json::Value =
            serde_json::from_str(include_str!("../schemas/batch-output-v1.schema.json"))
                .expect("batch schema");
        let calculation_schema: serde_json::Value =
            serde_json::from_str(include_str!("../schemas/calculation-output-v1.schema.json"))
                .expect("calculation schema");
        if schema.get("$defs").is_none() {
            schema["$defs"] = serde_json::json!({});
        }
        schema["$defs"]
            .as_object_mut()
            .expect("batch schema definitions are an object")
            .insert("calculation".into(), calculation_schema);
        schema["properties"]["calculations"]["items"]["oneOf"][0]["properties"]["result"]["$ref"] =
            serde_json::json!("#/$defs/calculation");
        assert!(jsonschema::validator_for(&schema)
            .expect("valid schema")
            .is_valid(&value));
        let entries = value["calculations"].as_array().expect("batch entries");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["status"], "success");
        assert_eq!(entries[1]["status"], "error");
        assert_eq!(
            entries[1]["error"]["code"],
            "rustiq::calculation::cancelled"
        );
    } else {
        assert!(
            String::from_utf8_lossy(&stdout)
                .contains("Batch: 1 succeeded, 0 non-converged, 0 failed, 1 cancelled"),
            "stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&stdout),
            String::from_utf8_lossy(&stderr)
        );
    }
    let bundle = rustiq_core::persistence::RustiQBundle::open_for_restore(&artifact)
        .expect("completed entry saved");
    assert_eq!(bundle.calculations().len(), 1);
    let _: rustiq_core::calculation::AnyHfSolution = bundle.calculations()[0]
        .restore()
        .expect("restore completed converged HF");
}
