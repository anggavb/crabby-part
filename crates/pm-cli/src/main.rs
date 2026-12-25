//! CLI utility for development, automated VHDX testing, and recovery.

mod inspect;

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(name = "pm-cli", about = "CrabbyPart diagnostic and recovery CLI")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand, PartialEq, Eq)]
enum Command {
    /// Read-only inspection of physical disks, partitions, volumes, and safety flags.
    Inspect {
        /// Output structured JSON instead of a table.
        #[arg(long)]
        json: bool,
        /// Redact Windows usernames, personal paths, and sensitive volume/partition labels.
        #[arg(long)]
        sanitized: bool,
    },
}

fn main() -> Result<()> {
    if let Ok(paths) = pm_engine::AppPaths::resolve() {
        pm_engine::install_panic_hook(paths, pm_engine::IssueContext::default);
    }

    let cli = Cli::parse();
    let sanitizer = pm_engine::Sanitizer::from_env();

    match cli.command {
        Command::Inspect { json, sanitized } => {
            let report = pm_platform::enumerate_disks_full()?;
            let output = if json {
                inspect::format_json(&report, sanitized, &sanitizer)?
            } else {
                inspect::format_table(&report, sanitized, &sanitizer)
            };
            print!("{output}");
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_inspect_flags() {
        let cli = Cli::try_parse_from(["pm-cli", "inspect", "--json", "--sanitized"])
            .expect("parse flags");
        assert_eq!(
            cli.command,
            Command::Inspect {
                json: true,
                sanitized: true,
            }
        );

        let default_cli = Cli::try_parse_from(["pm-cli", "inspect"]).expect("parse default");
        assert_eq!(
            default_cli.command,
            Command::Inspect {
                json: false,
                sanitized: false,
            }
        );
    }
}
