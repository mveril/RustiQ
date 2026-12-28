#[cfg(not(feature = "experimental-stored-integral"))]
mod native {
    use std::{env, path::PathBuf, time::Instant};

    use rustiq_core::bench_support::{BasisStore, EriBenchInput};

    pub fn main() {
        let mut args: Vec<_> = env::args_os().filter(|arg| arg != "--bench").collect();
        // Cargo also executes harness-free benchmarks during all-target tests.
        if args.len() == 1 {
            let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            args.extend([
                root.join("tests/data/reference/RustiQ/basis_sets")
                    .into_os_string(),
                "sto-3g".into(),
                root.join("samples/h2o/h2o.xyz").into_os_string(),
            ]);
        }
        assert_eq!(
            args.len(),
            4,
            "usage: eri_screening_estimate BASIS_DIR BASIS_NAME GEOMETRY.xyz"
        );
        let basis_dir = PathBuf::from(&args[1]);
        let basis_name = args[2].to_str().expect("basis name must be UTF-8");
        let basis = BasisStore::new(&basis_dir)
            .get(basis_name)
            .expect("basis directory must be readable")
            .expect("basis must exist");
        let input = EriBenchInput::load(basis_name, &args[3], basis).expect("valid input");
        let start = Instant::now();
        let (pairs, total, retained) = input.estimate_screened_eri().expect("valid Schwarz bounds");
        println!("pairs={pairs} quartets={total} retained={retained} screened={} dense_bytes={} sparse_values_bytes={} sparse_index_bytes={} elapsed_seconds={:.3}",
        total - retained, (total as u128) * 8, (retained as u128) * 8,
        ((pairs as u128) * 2 + 1) * (std::mem::size_of::<usize>() as u128), start.elapsed().as_secs_f64());
    }
}
#[cfg(feature = "experimental-stored-integral")]
fn main() {}
#[cfg(not(feature = "experimental-stored-integral"))]
fn main() {
    native::main();
}
