#![cfg(unix)]

use std::{
    io::{BufRead, BufReader, Read},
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
        let _ = self.0.kill();
        let _ = self.0.wait();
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
                .contains("Building electron repulsion integrals")
            {
                let _ = progress.send(());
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
