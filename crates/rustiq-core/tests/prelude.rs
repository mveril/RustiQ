use rustiq_core::prelude::*;
use rustiq_core::{calculation::Mp2Result, cancellation::NeverCancellationToken};

fn run_mp2<S: Mp2Calculation>(solution: &S) -> Result<Mp2Result, CalculationExecutionError> {
    solution.mp2(Mp2Config::default())
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn explicit_import_exposes_infallible_zero_sized_token() {
    let token = NeverCancellationToken::new();
    let checked: Result<(), std::convert::Infallible> = token.check();
    assert_eq!(checked, Ok(()));
    assert_eq!(std::mem::size_of_val(&token), 0);
}

#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn prelude_supports_cancellation() {
    assert_eq!(CancellationToken::never().check(), Ok(()));
    assert_eq!(CancellationToken::default().check(), Ok(()));
    let token = CancellationTokenSource::new();
    let mut context = ExecutionContext::builder()
        .with_token(token.token())
        .build();
    let reference = context.split().0;
    assert_eq!(reference.check(), Ok(()));
    token.cancel();
    assert_eq!(reference.check(), Err(Cancelled));
}

#[cfg_attr(
    target_family = "wasm",
    ignore = "Calculation or filesystem workflow not yet qualified (#336)"
)]
#[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
fn prelude_supports_builder_and_prepared_execution() {
    let geometry =
        Geometry::from_reader(&include_bytes!("data/samples/h2/molecule.xyz")[..]).unwrap();
    let basis = BasisFile::from_reader(&include_bytes!("data/sto-3g.json")[..]).unwrap();
    let builder = CalculationBuilder::new(&geometry, &basis)
        .with_molecule_config({
            let mut updated_config = MoleculeConfig::default();
            updated_config.units = Units::Angstrom;
            updated_config
        })
        .with_hf({
            let mut updated_config = HfConfig::default();
            updated_config.method = HfMethod::Rhf.into();
            updated_config
        })
        .with_mp2(Mp2Config::default());
    let direct: Result<CalculationResult, CalculationExecutionError> = builder.execute();
    let direct = direct.unwrap();
    let mut mutable = CalculationBuilder::new(&geometry, &basis);
    mutable
        .molecule_config(*builder.get_molecule_config())
        .hf(builder.get_hf().clone())
        .integrals(IntegralConfig::default())
        .mp2(*builder.get_mp2().unwrap());
    let mutable_result = mutable.execute().unwrap();
    assert_eq!(direct.mp2, mutable_result.mp2);
    let prepared: PreparedCalculation = builder.prepare().unwrap();
    let result = prepared.execute().unwrap();
    let hf: AnyHfSolution<Converged> = result.hf.into_converged().unwrap();
    let typed = hf.as_restricted().unwrap();
    let typed: &RhfSolution = typed;
    let coefficients: &MoCoefficients<Restricted> = typed.mo_coefficients();
    let energies: &OrbitalEnergies<Restricted> = typed.orbital_energies();
    let occupied: &Occupations<Restricted> = typed.occupied_orbitals();
    assert_eq!(coefficients.ncols(), energies.len());
    assert!(*occupied <= coefficients.ncols());
    assert_eq!(direct.mp2, result.mp2);
    assert_eq!(Some(run_mp2(typed).unwrap()), result.mp2);
}
