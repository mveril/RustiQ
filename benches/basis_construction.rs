use criterion::{criterion_group, criterion_main, BatchSize, Criterion};
use rustiq_core::bench_support::BasisBenchInput;

fn basis_construction(criterion: &mut Criterion) {
    let molecular = BasisBenchInput::load(
        "samples/benzene/benzene.xyz",
        &serde_json::from_str(include_str!(
            "../tests/data/reference/RustiQ/basis_sets/def2-tzvpd.json"
        ))
        .expect("valid basis fixture"),
    )
    .expect("valid molecular basis");
    let cases = [
        ("spd", BasisBenchInput::spherical(&[0, 1, 2])),
        ("single_f", BasisBenchInput::spherical(&[3])),
        (
            "repeated_fg",
            BasisBenchInput::spherical(&[3, 4, 3, 4, 3, 4]),
        ),
        ("high_l", BasisBenchInput::spherical(&[8, 9, 10])),
        ("benzene_def2_tzvpd", molecular),
    ];
    let mut group = criterion.benchmark_group("basis_construction");
    for (name, input) in cases {
        group.bench_function(name, |b| {
            b.iter_batched(
                || input.clone(),
                BasisBenchInput::build,
                BatchSize::SmallInput,
            );
        });
    }
    group.finish();
}

criterion_group!(benches, basis_construction);
criterion_main!(benches);
