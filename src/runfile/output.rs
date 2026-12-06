pub use rustiq_input::output::*;
impl super::RunFile {
    pub fn output(&self, defaults: Defaults) -> TomlOutput<'_, Self> {
        TomlOutput::new(self, defaults)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runfile::parser::parse_runfile;

    #[test]
    fn scientific_notation_preserves_toml_layout_and_non_float_values() {
        let source = r#"# Keep decimal-looking text intact.
text = "0.00000001"
multiline = """
threshold = 0.00000001
"""
iterations = 1000000
zero = 0.0
negative_zero = -0.0
ordinary = 0.01
threshold = 0.00000001 # convergence
values = [0.000000000001, -0.00000001, { threshold = 0.000001 }]

[nested]
threshold = 0.000000000001

[[calculations]]
threshold = 0.00000001
"#;
        let expected = source
            .replace("threshold = 0.00000001 #", "threshold = 1e-8 #")
            .replace(
                "[0.000000000001, -0.00000001, { threshold = 0.000001 }]",
                "[1e-12, -1e-8, { threshold = 1e-6 }]",
            )
            .replace(
                "[nested]\nthreshold = 0.000000000001",
                "[nested]\nthreshold = 1e-12",
            )
            .replace(
                "[[calculations]]\nthreshold = 0.00000001",
                "[[calculations]]\nthreshold = 1e-8",
            );
        assert_eq!(format_floats(source).unwrap(), expected);
    }

    #[test]
    fn scientific_notation_preserves_float_bits() {
        for number in [
            f64::MIN_POSITIVE,
            f64::from_bits(1),
            f64::MAX,
            1e-12,
            -1e-8,
            1.234_567_890_123_456_7e-12,
            1.234_567_890_123_456_7e20,
            0.01,
            0.0,
            -0.0,
        ] {
            let source = format!("number = {}\n", toml_edit::Value::from(number));
            let output = format_floats(&source).unwrap();
            let parsed = output.parse::<toml_edit::DocumentMut>().unwrap();
            assert_eq!(
                parsed["number"].as_float().unwrap().to_bits(),
                number.to_bits()
            );
        }
    }

    #[test]
    fn output_context_controls_defaults_without_changing_the_model() {
        let source = "[molecule]\n[basis]\nname = \"sto-3g\"\n[method.hf]\n[method.mp2]\n";
        let parsed = parse_runfile("test", source).unwrap();
        let full = parsed.runfile.output(Defaults::Include).render().unwrap();
        let compact = parsed.runfile.output(Defaults::Omit).render().unwrap();
        assert!(full.contains("convergence_threshold = 1e-8"));
        assert!(full.contains("schwarz_threshold = 1e-12"));
        for field in [
            "charge =",
            "multiplicity =",
            "units =",
            "method =",
            "max_iterations =",
            "convergence_threshold =",
            "linear_dependency_threshold =",
            "schwarz_threshold =",
            "enabled =",
            "max_history =",
            "type =",
            "frozen_orbitals =",
            "memory_limit =",
        ] {
            assert!(full.contains(field), "missing {field}");
            assert!(!compact.contains(field), "unexpected {field}");
        }
        assert!(full.contains("[method.hf.guess]"));
        assert!(!compact.contains("[method.hf.guess]"));
        assert!(compact.contains("[method.hf]"));
        assert!(compact.contains("[method.mp2]"));
        let restored = parse_runfile("compact", &compact).unwrap();
        assert_eq!(
            full,
            restored.runfile.output(Defaults::Include).render().unwrap()
        );
        assert_eq!(
            full,
            parsed.runfile.output(Defaults::Include).render().unwrap()
        );
    }

    #[test]
    fn compact_output_preserves_non_default_and_tagged_configuration() {
        let source = r#"
[molecule]
charge = -1
multiplicity = 2
units = "Bohr"

[basis]
name = "cc-pvdz"

[method.hf]
method = "Uhf"
max_iterations = 42

[method.hf.diis]
enabled = true
max_history = 8

[method.hf.guess]
type = "OneElectron"

[method.hf.guess.perturbation]
distribution = "Normal"
mean = 0.0
std_dev = 0.01

[method.mp2]
frozen_orbitals = 1
"#;
        let parsed = parse_runfile("test", source).unwrap();
        let compact = parsed.runfile.output(Defaults::Omit).render().unwrap();
        let restored = parse_runfile("compact", &compact).unwrap();
        assert_eq!(
            to_string(&parsed.runfile).unwrap(),
            to_string(&restored.runfile).unwrap()
        );
        assert!(compact.contains("OneElectron"));
        assert!(!compact.contains("linear_dependency_threshold"));
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "Configuration and portable round trips must preserve literal values and identical execution results exactly"
    )]
    fn schwarz_threshold_zero_survives_compaction_and_omission_restores_default() {
        let parsed = parse_runfile(
            "zero.toml",
            "[molecule]\n[basis]\nname = \"sto-3g\"\n[integrals]\nschwarz_threshold = 0\n",
        )
        .unwrap();
        assert!(parsed.integral_config.schwarz_threshold.value.is_none());
        let compact = parsed.runfile.output(Defaults::Omit).render().unwrap();
        assert!(compact.contains("schwarz_threshold = 0"));
        let restored = parse_runfile("compact.toml", &compact).unwrap();
        assert!(restored.integral_config.schwarz_threshold.value.is_none());

        let omitted = parse_runfile(
            "omitted.toml",
            "[molecule]\n[basis]\nname = \"sto-3g\"\n[integrals]\n",
        )
        .unwrap();
        assert_eq!(
            omitted
                .integral_config
                .schwarz_threshold
                .value
                .unwrap()
                .into_inner(),
            rustiq_core::config::DEFAULT_ERI_SCHWARZ_THRESHOLD
        );
        assert!(omitted.integral_config.schwarz_threshold.span.is_none());
    }
}
