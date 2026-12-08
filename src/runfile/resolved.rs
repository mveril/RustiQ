pub use rustiq_input::resolved::*;

pub(crate) struct PostScfMethods {
    pub mp2: Option<rustiq_core::config::Mp2Config>,
}
#[cfg(test)]
mod tests {
    use super::*;
    use rustiq_input::{Editable, ParsedInput};

    fn resolved() -> ResolvedCalculationConfig<Editable> {
        super::super::parser::parse_runfile("input.toml", "[basis]\nname = \"sto-3g\"\n")
            .unwrap()
            .resolved[0]
            .clone()
            .into_editable()
    }

    #[test]
    fn empty_inputs_cannot_cross_boundary() {
        assert!(ParsedInput::<Editable>::new(vec![]).is_err());
        assert!(serde_json::from_str::<ParsedInput<Editable>>(r#"{"calculations":[]}"#).is_err());
    }

    #[test]
    fn core_conversion_reports_contract_drift() {
        let mut calculation = resolved();
        calculation.method.hf.convergence_threshold = f64::NAN;
        assert!(rustiq_core::config::HfConfig::try_from(&calculation.method.hf).is_err());
        calculation = resolved();
        calculation.method.hf.diis.max_history = 1;
        assert!(rustiq_core::config::HfConfig::try_from(&calculation.method.hf).is_err());
        calculation.integrals.schwarz_threshold = -1.0;
        assert!(rustiq_core::config::IntegralConfig::try_from(&calculation.integrals).is_err());
        calculation = resolved();
        calculation.method.hf.guess = Guess::Random {
            distribution: Distribution::Uniform {
                min: 1.0,
                max: 0.0,
                seed: None,
            },
        };
        assert!(rustiq_core::config::HfConfig::try_from(&calculation.method.hf).is_err());
    }

    #[test]
    fn resource_paths_follow_input_without_changing_working_directory() {
        let cwd = std::env::current_dir().unwrap();
        let mut calculation = resolved();
        calculation.molecule.geometry = "../molecule.xyz".into();
        let temporary = tempfile::tempdir().unwrap();
        let directory = temporary.path().join("inputs");
        std::fs::create_dir(&directory).unwrap();
        std::fs::write(temporary.path().join("molecule.xyz"), "geometry").unwrap();
        let path = calculation.resource_path(Some(&directory.join("calculation.toml")));
        assert_eq!(std::fs::read_to_string(path).unwrap(), "geometry");
        assert_eq!(
            calculation.resource_path(None),
            std::path::Path::new(".").join("../molecule.xyz")
        );
        assert_eq!(std::env::current_dir().unwrap(), cwd);
    }

    #[test]
    fn unsupported_batches_are_rejected_without_selecting_the_first_entry() {
        let parsed =
            super::super::parser::parse_runfile("input.toml", "[basis]\nname = 'sto-3g'\n")
                .unwrap();
        let calculation = parsed.resolved.single_calculation().unwrap().clone();
        let batch = ParsedInput::new(vec![calculation.clone(), calculation]).unwrap();
        assert!(matches!(
            batch.single_calculation(),
            Err(ResolutionError::UnsupportedBatch { count: 2 })
        ));
        assert_eq!(batch.len(), 2);
    }

    #[cfg(windows)]
    #[test]
    fn windows_absolute_geometry_ignores_input_drive() {
        use std::path::PathBuf;
        let mut calculation = resolved();
        for geometry in [
            r"D:\data\molecule.xyz",
            "D:/data/molecule.xyz",
            r"\\server\share\molecule.xyz",
        ] {
            calculation.molecule.geometry = geometry.into();
            assert_eq!(
                calculation.resource_path(Some(std::path::Path::new(r"C:\runs\input.toml"))),
                PathBuf::from(geometry)
            );
        }
    }

    #[test]
    fn absolute_geometry_is_not_rebased() {
        let mut calculation = resolved();
        let temp = tempfile::tempdir().unwrap();
        let geometry = temp.path().join("molecule.xyz");
        calculation.molecule.geometry = geometry.clone();
        assert_eq!(
            calculation.resource_path(Some(std::path::Path::new("other/input.toml"))),
            geometry
        );
        assert_eq!(calculation.resource_path(None), geometry);
    }

    #[test]
    fn required_resolved_fields_do_not_receive_serde_defaults() {
        let parsed =
            super::super::parser::parse_runfile("input.toml", "[basis]\nname = 'sto-3g'\n")
                .unwrap();
        let value = serde_json::to_value(parsed.resolved.single_calculation().unwrap()).unwrap();
        for (section, field) in [
            ("molecule", "units"),
            ("method", "hf"),
            ("integrals", "schwarz_threshold"),
            ("cache", "enabled"),
        ] {
            let mut incomplete = value.clone();
            incomplete[section].as_object_mut().unwrap().remove(field);
            assert!(
                serde_json::from_value::<ResolvedCalculationConfig<Editable>>(incomplete).is_err(),
                "{section}.{field}"
            );
        }
    }
}
