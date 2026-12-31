#![allow(
    clippy::unwrap_used,
    reason = "Test setup and assertions require successful operations"
)]
use rustiq_core::molecules::Geometry;
use std::{fs, process::Command};

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_rustiq"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn converts_both_ways_preserving_distances_and_handedness() {
    let dir = tempfile::tempdir().unwrap();
    let xyz = dir.path().join("input.xyz");
    let zmat = dir.path().join("output.zmat");
    let output = dir.path().join("output.xyz");
    fs::write(&xyz, "4\nexample\nO 1 2 3\nH 1 2 5\nH 2 2 5\nC 1 1 5\n").unwrap();
    let result = run(&[
        "geometry",
        "convert",
        "--from",
        "xyz",
        "--to",
        "z-matrix",
        xyz.to_str().unwrap(),
        "-o",
        zmat.to_str().unwrap(),
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let result = run(&[
        "geometry",
        "convert",
        "--from",
        "z-matrix",
        "--to",
        "xyz",
        zmat.to_str().unwrap(),
        "-o",
        output.to_str().unwrap(),
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let a = Geometry::from_path(&xyz).unwrap();
    let b = Geometry::from_path(&output).unwrap();
    for i in 0..4 {
        for j in 0..i {
            assert!(
                ((a[i].position - a[j].position).norm() - (b[i].position - b[j].position).norm())
                    .abs()
                    < 1e-6
            );
        }
    }
    let handed = |g: &Geometry| {
        (g[1].position - g[0].position)
            .cross(&(g[2].position - g[0].position))
            .dot(&(g[3].position - g[0].position))
    };
    assert!((handed(&a) - handed(&b)).abs() < 1e-6);
    let result = run(&[
        "geometry",
        "convert",
        "--from",
        "z-matrix",
        "--to",
        "xyz",
        zmat.to_str().unwrap(),
        "-o",
        output.to_str().unwrap(),
    ]);
    assert!(!result.status.success());
}

#[test]
fn rejects_invalid_references_and_collinear_reference_planes() {
    let dir = tempfile::tempdir().unwrap();
    let zmat = dir.path().join("invalid.zmat");
    fs::write(&zmat, "H\nH 0 1\n").unwrap();
    let invalid = run(&[
        "geometry",
        "convert",
        "--from",
        "z-matrix",
        "--to",
        "xyz",
        zmat.to_str().unwrap(),
    ]);
    assert!(!invalid.status.success());
    let stderr = String::from_utf8_lossy(&invalid.stderr);
    assert!(stderr.contains("rustiq::geometry::z_matrix"));
    assert!(stderr.contains("invalid.zmat"));
    let xyz = dir.path().join("linear.xyz");
    fs::write(&xyz, "4\nlinear\nH 0 0 0\nH 0 0 1\nH 0 0 2\nH 1 0 2\n").unwrap();
    let result = run(&[
        "geometry",
        "convert",
        "--from",
        "xyz",
        "--to",
        "z-matrix",
        xyz.to_str().unwrap(),
    ]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("collinear reference plane"));
}

#[test]
fn rejects_empty_z_matrix_but_converts_one_atom() {
    let dir = tempfile::tempdir().unwrap();
    let zmat = dir.path().join("input.zmat");
    let args = [
        "geometry",
        "convert",
        "--from",
        "z-matrix",
        "--to",
        "xyz",
        zmat.to_str().unwrap(),
    ];
    fs::write(&zmat, "# comment only\n").unwrap();
    let invalid = run(&args);
    assert!(!invalid.status.success());
    let stderr = String::from_utf8_lossy(&invalid.stderr);
    assert!(stderr.contains("rustiq::geometry::z_matrix"));
    assert!(stderr.contains("expected at least one atom"));

    fs::write(&zmat, "He\n").unwrap();
    let output = run(&args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let geometry =
        Geometry::from_source("output", &String::from_utf8(output.stdout).unwrap()).unwrap();
    assert_eq!(geometry.atoms.len(), 1);
    assert_eq!(geometry[0].element, rustiq_core::Element::He);
    assert_eq!(geometry[0].position, nalgebra::Point3::origin());
}

#[test]
fn conversion_can_set_axis_and_geometric_center() {
    let dir = tempfile::tempdir().unwrap();
    let zmat = dir.path().join("water.zmat");
    fs::write(&zmat, "O\nH 1 2\nH 1 2 2 90\n").unwrap();
    let output = run(&[
        "geometry",
        "convert",
        "--from",
        "z-matrix",
        "--to",
        "xyz",
        "--z-axis",
        "x",
        "--center",
        "3",
        "-2",
        "1",
        zmat.to_str().unwrap(),
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let g = Geometry::from_source("output", &String::from_utf8(output.stdout).unwrap()).unwrap();
    assert!((g.center() - nalgebra::Point3::new(3.0, -2.0, 1.0)).norm() < 1e-6);
    assert!((g[1].position - g[0].position - nalgebra::Vector3::new(2.0, 0.0, 0.0)).norm() < 1e-6);
    let vector = run(&[
        "geometry",
        "convert",
        "--from",
        "z-matrix",
        "--to",
        "xyz",
        "--z-axis",
        "1,0,0",
        zmat.to_str().unwrap(),
    ]);
    assert!(
        vector.status.success(),
        "{}",
        String::from_utf8_lossy(&vector.stderr)
    );
    let g = Geometry::from_source("output", &String::from_utf8(vector.stdout).unwrap()).unwrap();
    assert!((g[1].position - g[0].position - nalgebra::Vector3::new(2.0, 0.0, 0.0)).norm() < 1e-6);
    for (kind, get_center) in [
        (
            "mass",
            Geometry::mass_center as fn(&Geometry) -> nalgebra::Point3<f64>,
        ),
        ("charge", Geometry::charge_center),
    ] {
        let output = run(&[
            "geometry",
            "convert",
            "--from",
            "z-matrix",
            "--to",
            "xyz",
            "--center",
            "3",
            "-2",
            "1",
            "--center-type",
            kind,
            zmat.to_str().unwrap(),
        ]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let g =
            Geometry::from_source("output", &String::from_utf8(output.stdout).unwrap()).unwrap();
        assert!((get_center(&g) - nalgebra::Point3::new(3.0, -2.0, 1.0)).norm() < 1e-6);
    }
    let invalid = run(&[
        "geometry",
        "convert",
        "--from",
        "z-matrix",
        "--to",
        "xyz",
        "--z-axis",
        "0,0,0",
        zmat.to_str().unwrap(),
    ]);
    assert!(!invalid.status.success());
}

#[test]
fn documented_water_z_matrix_converts_to_xyz() {
    let dir = tempfile::tempdir().unwrap();
    let zmat = dir.path().join("water.zmat");
    fs::write(&zmat, include_str!("../samples/h2o/water.zmat")).unwrap();
    let output = run(&[
        "geometry",
        "convert",
        "--from",
        "z-matrix",
        "--to",
        "xyz",
        zmat.to_str().unwrap(),
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let g = Geometry::from_source("output", &String::from_utf8(output.stdout).unwrap()).unwrap();
    let first = g[1].position - g[0].position;
    let second = g[2].position - g[0].position;
    assert!((first.norm() - 1.8).abs() < 1e-6);
    assert!((second.norm() - 1.8).abs() < 1e-6);
    assert!((first.angle(&second).to_degrees() - 104.5).abs() < 1e-4);
}
