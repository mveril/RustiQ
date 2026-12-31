#[cfg(test)]
use crate::runfile::RunFile;
use miette::IntoDiagnostic;
use rustiq_input::Input;

pub(crate) use rustiq_input::parse_nickel;

pub(crate) fn parse_post_scf(
    name: &str,
    toml: &str,
) -> miette::Result<super::resolved::PostScfMethods> {
    let (post_scf, locations) = rustiq_input::parse_post_scf_toml(name, toml)?;
    let mp2 = post_scf
        .mp2()
        .map(|options| {
            let mut config = rustiq_core::config::Mp2Config::try_from(options)?;
            config.frozen_orbitals.span = locations.span(&["method", "mp2", "frozen_orbitals"]);
            config.memory_limit.span = locations.span(&["method", "mp2", "memory_limit"]);
            Ok::<_, rustiq_input::config::ConversionError>(config)
        })
        .transpose()
        .into_diagnostic()?;
    Ok(super::resolved::PostScfMethods { mp2 })
}

#[derive(Debug)]
pub struct ParsedRunFile {
    #[cfg(test)]
    pub runfile: RunFile,
    pub basis_name_span: Option<miette::SourceSpan>,
    pub auxiliary_basis_span: Option<miette::SourceSpan>,
    pub resolved: Input,
    /// Scientific options with locations in the original input, not the formatted output.
    pub hf_config: Option<rustiq_core::config::HfConfig>,
    pub mp2_config: Option<rustiq_core::config::Mp2Config>,
    pub molecule_config: rustiq_core::config::MoleculeConfig,
    pub integral_config: rustiq_core::config::IntegralConfig,
}

pub fn parsed_calculation(
    calculation: super::resolved::CalculationConfig,
) -> miette::Result<ParsedRunFile> {
    if let rustiq_input::config::GeometryInput::Inline(geometry) = &calculation.molecule.geometry {
        for (index, atom) in geometry.atoms.iter().enumerate() {
            let (element, _) = atom
                .components()
                .map_err(|error| miette::miette!("molecule.geometry.atoms[{index}]: {error}"))?;
            let element = element
                .as_str()
                .map_or_else(|| element.to_string(), str::to_owned);
            rustiq_core::molecules::element_parser::parse_element(&element).map_err(|error| {
                miette::miette!(
                    code = "rustiq::runfile::invalid_geometry_element",
                    "molecule.geometry.atoms[{index}].element: {error}"
                )
            })?;
        }
    }
    let hf_config =
        rustiq_core::config::HfConfig::try_from(&calculation.method.hf).into_diagnostic()?;
    let mp2_config = calculation
        .method
        .mp2
        .as_ref()
        .map(rustiq_core::config::Mp2Config::try_from)
        .transpose()
        .into_diagnostic()?;
    #[cfg(test)]
    let runfile = {
        let hf = crate::runfile::hf::HfConfig::try_from(&hf_config).into_diagnostic()?;
        let mp2 = calculation.method.mp2;
        super::RunFile {
            molecule: super::molecule::MoleculeConfig {
                geometry: calculation.molecule.geometry.clone(),
                charge: calculation.molecule.charge,
                multiplicity: calculation.molecule.multiplicity,
                units: rustiq_core::config::MoleculeConfig::from(&calculation.molecule).units,
            },
            basis: super::basis::BasisConfig {
                name: calculation.basis.name.clone(),
            },
            method: super::method::MethodConfig { hf: Some(hf), mp2 },
            integrals: calculation.integrals.clone(),
            cache: super::cache::CacheConfig {
                enabled: calculation.cache.enabled,
            },
        }
    };
    Ok(ParsedRunFile {
        #[cfg(test)]
        runfile,
        basis_name_span: None,
        auxiliary_basis_span: None,
        hf_config: Some(hf_config),
        mp2_config,
        molecule_config: rustiq_core::config::MoleculeConfig::from(&calculation.molecule),
        integral_config: rustiq_core::config::IntegralConfig::try_from(&calculation.integrals)
            .into_diagnostic()?,
        resolved: Input::from(calculation),
    })
}

pub fn parse_runfile(
    source_name: impl Into<String>,
    toml_content: &str,
) -> miette::Result<ParsedRunFile> {
    let source_name = source_name.into();
    let (resolved, source_map) =
        rustiq_input::parse_toml_with_locations(&source_name, toml_content)?;
    let calculation = resolved.single_calculation().into_diagnostic()?;
    let mut hf_config =
        Some(rustiq_core::config::HfConfig::try_from(&calculation.method.hf).into_diagnostic()?);
    let mut mp2_config = calculation
        .method
        .mp2
        .as_ref()
        .map(rustiq_core::config::Mp2Config::try_from)
        .transpose()
        .into_diagnostic()?;
    let mut molecule_config = rustiq_core::config::MoleculeConfig::from(&calculation.molecule);
    let mut integral_config =
        rustiq_core::config::IntegralConfig::try_from(&calculation.integrals).into_diagnostic()?;

    #[cfg(test)]
    let runfile_hf_config = hf_config
        .as_ref()
        .map(crate::runfile::hf::HfConfig::try_from)
        .transpose()
        .into_diagnostic()?;
    #[cfg(test)]
    let runfile = RunFile {
        molecule: super::molecule::MoleculeConfig {
            geometry: calculation.molecule.geometry.clone(),
            charge: molecule_config.charge.value,
            multiplicity: molecule_config.multiplicity.value,
            units: molecule_config.units,
        },
        basis: super::basis::BasisConfig {
            name: calculation.basis.name.clone(),
        },
        method: super::method::MethodConfig {
            hf: source_map.span(&["method", "hf"]).and(runfile_hf_config),
            mp2: calculation.method.mp2,
        },
        integrals: calculation.integrals.clone(),
        cache: super::cache::CacheConfig {
            enabled: calculation.cache.enabled,
        },
    };
    let span = |path: &[&str]| source_map.span(path);

    if let Some(config) = &mut hf_config {
        config.method.span = span(&["method", "hf", "method"]);
        config.guess.span = span(&["method", "hf", "guess"]);
        config.diis.max_history.span = span(&["method", "hf", "diis", "max_history"]);
        config.orthogonalization.linear_dependency_threshold.span = span(&[
            "method",
            "hf",
            "orthogonalization",
            "linear_dependency_threshold",
        ]);
    }
    if let Some(config) = &mut mp2_config {
        config.frozen_orbitals.span = span(&["method", "mp2", "frozen_orbitals"]);
        config.memory_limit.span = span(&["method", "mp2", "memory_limit"]);
    }
    molecule_config.charge.span = span(&["molecule", "charge"]);
    molecule_config.multiplicity.span = span(&["molecule", "multiplicity"]);
    integral_config.strategy.span = span(&["integrals", "strategy"]);
    integral_config.representation.span = span(&["integrals", "representation"]);
    integral_config.schwarz_threshold.span = span(&["integrals", "schwarz_threshold"]);
    integral_config.memory_limit.span = span(&["integrals", "memory_limit"]);

    Ok(ParsedRunFile {
        #[cfg(test)]
        runfile,
        resolved,
        basis_name_span: source_map.span(&["basis", "name"]),
        auxiliary_basis_span: source_map.span(&["integrals", "auxiliary_basis"]),
        hf_config,
        mp2_config,
        molecule_config,
        integral_config,
    })
}

#[cfg(test)]
mod tests {
    use super::parse_runfile;

    #[test]
    fn inline_geometries_reject_unknown_elements_without_panicking() {
        for element in ["\"Xx\"", "119"] {
            let source = format!(
                "{{ basis.name = \"sto-3g\", molecule.geometry = {{ atoms = [[{element}, 0, 0, 0]] }} }}"
            );
            let input = super::parse_nickel("input.ncl", &source).unwrap();
            assert!(
                super::parsed_calculation(input[0].clone()).is_err(),
                "{element}"
            );
        }
    }

    #[test]
    fn inline_nickel_geometry_survives_cli_conversion() {
        let input = super::parse_nickel(
            "input.ncl",
            r#"{ basis.name = "sto-3g", molecule.geometry = { atoms = [["H", 0, 0, 0], ["H", 0, 0, 1]] } }"#,
        )
        .unwrap();
        let parsed = super::parsed_calculation(input[0].clone()).unwrap();
        assert_eq!(parsed.runfile.molecule.geometry, input[0].molecule.geometry);
        assert!(parsed.runfile.molecule.geometry.path().is_none());
    }

    #[test]
    fn computed_nickel_configuration_has_no_scientific_spans() {
        let input = super::parse_nickel(
            "input.ncl",
            r#"
            let iterations = 50 + 50 in {
                basis.name = "sto-3g",
                method.hf.max_iterations = iterations,
                method.hf.method = "Rhf",
                method.mp2 = {},
                molecule.charge = 0,
            }
        "#,
        )
        .unwrap();
        let parsed = super::parsed_calculation(input[0].clone()).unwrap();
        let hf = parsed.hf_config.as_ref().unwrap();
        assert!(hf.method.span.is_none());
        assert!(hf.guess.span.is_none());
        assert!(hf.diis.max_history.span.is_none());
        assert!(parsed.molecule_config.charge.span.is_none());
        assert!(parsed.integral_config.schwarz_threshold.span.is_none());
        assert!(parsed
            .mp2_config
            .as_ref()
            .unwrap()
            .frozen_orbitals
            .span
            .is_none());
        let canonical = parsed
            .resolved
            .to_toml_with_defaults(super::super::output::Defaults::Include)
            .unwrap();
        let replay = parse_runfile("canonical.toml", &canonical).unwrap();
        assert_eq!(parsed.resolved, replay.resolved);
    }

    #[test]
    fn integral_strategy_is_converted_with_its_source_span() {
        let source = "[basis]\nname = 'sto-3g'\n[integrals]\nstrategy = 'direct'\n";
        let parsed = parse_runfile("input.toml", source).unwrap();
        assert_eq!(
            parsed.integral_config.strategy.value,
            rustiq_core::config::IntegralStrategy::Direct
        );
        assert!(parsed.integral_config.strategy.span.is_some());
        let rendered = parsed
            .resolved
            .to_toml_with_defaults(super::super::output::Defaults::Omit)
            .unwrap();
        assert!(rendered.contains("direct"));
        let restored = parse_runfile("rendered.toml", &rendered).unwrap();
        assert_eq!(
            restored.integral_config.strategy.value,
            rustiq_core::config::IntegralStrategy::Direct
        );
    }

    #[test]
    fn parser_preserves_nested_configuration_spans() {
        let source = r#"
[molecule]
charge = 1
multiplicity = 2

[basis]
name = "sto-3g"

[method.hf]
method = "Rhf"

[method.hf.guess]
type = "CoreHamiltonian"

[method.hf.orthogonalization]
linear_dependency_threshold = 1.0

[method.hf.diis]
enabled = true
max_history = 8

[method.mp2]
frozen_orbitals = 1
memory_limit = "auto"

[integrals]
schwarz_threshold = 1e-10
"#;
        let parsed = parse_runfile("calculation.toml", source).unwrap();
        let hf = parsed.hf_config.unwrap();

        let method_span = hf.method.span.unwrap();
        assert_eq!(
            source
                .get(method_span.offset()..method_span.offset() + method_span.len())
                .unwrap(),
            "\"Rhf\""
        );
        assert!(hf.guess.span.is_some());
        assert!(hf
            .orthogonalization
            .linear_dependency_threshold
            .span
            .is_some());
        assert!(hf.diis.max_history.span.is_some());
        assert!(parsed.integral_config.schwarz_threshold.span.is_some());
        assert!(parsed.molecule_config.charge.span.is_some());
        assert!(parsed.molecule_config.multiplicity.span.is_some());
        let mp2 = parsed.mp2_config.unwrap();
        assert!(mp2.frozen_orbitals.span.is_some());
        assert!(mp2.memory_limit.span.is_some());
    }

    #[test]
    fn omitted_defaults_have_no_source_span() {
        let parsed = parse_runfile(
            "defaults.toml",
            "[molecule]\n[basis]\nname = \"sto-3g\"\n[method.hf]\n[method.mp2]\n",
        )
        .unwrap();
        let hf = parsed.hf_config.unwrap();
        assert!(hf.method.span.is_none());
        assert!(hf.guess.span.is_none());
        assert!(hf.diis.max_history.span.is_none());
        assert!(hf
            .orthogonalization
            .linear_dependency_threshold
            .span
            .is_none());
        assert!(parsed.integral_config.schwarz_threshold.span.is_none());
        let mp2 = parsed.mp2_config.unwrap();
        assert!(mp2.frozen_orbitals.span.is_none());
        assert!(mp2.memory_limit.span.is_none());
    }
}
