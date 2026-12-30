use std::io::{self, Write};

use rustiq_core::calculation::{Mp2Result, ScfResult};

pub(crate) struct Mp2Reporter<'a, W> {
    writer: W,
    label: &'a str,
}

impl<'a, W> Mp2Reporter<'a, W>
where
    W: Write,
{
    pub(crate) fn new(writer: W, label: &'a str) -> Self {
        Self { writer, label }
    }

    pub(crate) fn write_summary(
        &mut self,
        result: &Mp2Result,
        scf_result: &ScfResult,
    ) -> io::Result<()> {
        let total_energy = result.electronic_energy + scf_result.nuclear_repulsion_energy;
        writeln!(
            self.writer,
            "{} correlation energy: {} Hartree",
            crate::cli::color::title(self.label),
            crate::cli::color::value(format!("{:.6}", result.correlation_energy))
        )?;
        writeln!(
            self.writer,
            "{} {} Hartree",
            crate::cli::color::title(format!(
                "{} total energy (without nuclear repulsion):",
                self.label
            )),
            crate::cli::color::value(format!("{:.6}", result.electronic_energy))
        )?;
        writeln!(
            self.writer,
            "{} total energy (including nuclear repulsion): {} Hartree",
            crate::cli::color::title(self.label),
            crate::cli::color::value(format!("{total_energy:.6}"))
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mp2_reporter_writes_summary() {
        let mut output = Vec::new();
        crate::cli::color::with_test_color(clap::ColorChoice::Never, || {
            let mut reporter = Mp2Reporter::new(&mut output, "RHF MP2");
            reporter
                .write_summary(
                    &Mp2Result {
                        correlation_energy: -0.1,
                        electronic_energy: -1.2,
                    },
                    &crate::cli::ux::test_support::scf_result(),
                )
                .unwrap();
        });

        let output = String::from_utf8(output).unwrap();
        assert!(output.contains("RHF MP2 correlation energy"));
        assert!(output.contains("RHF MP2 total energy (including nuclear repulsion)"));
    }

    #[test]
    fn mp2_summary_colors_all_energy_values() {
        let mut output = Vec::new();
        crate::cli::color::with_test_color(clap::ColorChoice::Always, || {
            Mp2Reporter::new(&mut output, "RHF MP2")
                .write_summary(
                    &Mp2Result {
                        correlation_energy: -0.1,
                        electronic_energy: -1.2,
                    },
                    &crate::cli::ux::test_support::scf_result(),
                )
                .unwrap();
        });

        let output = String::from_utf8(output).unwrap();
        assert_eq!(output.matches("\x1b[1m\x1b[33m").count(), 3);
        assert!(output
            .contains("\x1b[1m\x1b[36mRHF MP2 total energy (without nuclear repulsion):\x1b[0m"));
    }
}
