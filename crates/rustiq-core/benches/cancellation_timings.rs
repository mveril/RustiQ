//! Reproducible, opt-in measurement of cooperative cancellation overhead.
//! Run with `RAYON_NUM_THREADS=2 cargo bench -p rustiq-chem-core --features bench
//! --bench cancellation_timings`. Print per-round CSV; compare medians, not
//! timing assertions. The same workloads run for every token mode.
use std::{
    hint::black_box,
    time::{Duration, Instant},
};

use rustiq_core::prelude::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // All-target tests compile this executable without running the workload.
    if !std::env::args().any(|arg| arg == "--bench") {
        return Ok(());
    }

    let basis =
        BasisFile::from_reader(&include_bytes!("../tests/data/cancellation-sto-3g.json")[..])?;
    let cases: [(&str, &[u8], usize); 2] = [
        (
            "water",
            include_bytes!("../tests/data/samples/h2o/h2o.xyz"),
            40,
        ),
        (
            "benzene",
            include_bytes!("../tests/data/samples/benzene/benzene.xyz"),
            1,
        ),
    ];
    let modes = ["never", "manual", "timed"];
    println!("case,round,mode,seconds,eri_seconds,scf_iteration_seconds,total_energy,iterations");
    for (name, xyz, repetitions) in cases {
        let geometry = Geometry::from_reader(xyz)?;
        let mut molecule = MoleculeConfig::default();
        molecule.units = Units::Angstrom;
        let mut hf = HfConfig::default();
        hf.method = HfMethod::Rhf.into();
        hf.diis.enabled = true;
        let mut integral = IntegralConfig::default();
        integral.strategy = IntegralStrategy::Stored.into();
        let calculation = CalculationBuilder::new(&geometry, &basis)
            .with_molecule_config(molecule)
            .with_hf(hf)
            .with_integrals(integral)
            .prepare()?;
        let reference = calculation.execute()?;
        let expected = reference.hf.summary().scf.total_energy;
        let expected_iterations = reference.hf.summary().scf.iterations;
        if reference.hf.into_converged().is_err() {
            return Err(format!("{name}: reference did not converge").into());
        }
        for round in 0..9 {
            for offset in 0..modes.len() {
                let mode = modes[(round + offset) % modes.len()];
                let source = if mode == "timed" {
                    CancellationTokenSource::with_timeout(Duration::MAX)
                } else {
                    CancellationTokenSource::new()
                };
                let token = if mode == "never" {
                    CancellationToken::never()
                } else {
                    source.token()
                };
                let started = Instant::now();
                let mut eri_seconds = 0.0;
                let mut scf_seconds = 0.0;
                for _ in 0..repetitions {
                    let result = black_box(
                        calculation.execute_with_context(
                            ExecutionContext::builder()
                                .with_token(black_box(token))
                                .build(),
                        )?,
                    );
                    let scf = &result.hf.summary().scf;
                    if (scf.total_energy - expected).abs() >= 1e-10
                        || scf.iterations != expected_iterations
                    {
                        return Err(format!("{name}/{mode}: unexpected SCF result").into());
                    }
                    eri_seconds += scf.timings.setup.electron_repulsion_integrals.as_secs_f64();
                    scf_seconds += scf.timings.iterations.as_secs_f64();
                    if result.hf.into_converged().is_err() {
                        return Err(format!("{name}/{mode}: SCF did not converge").into());
                    }
                }
                println!("{name},{round},{mode},{:.9},{eri_seconds:.9},{scf_seconds:.9},{expected:.12},{expected_iterations}", started.elapsed().as_secs_f64());
            }
        }
    }
    Ok(())
}
