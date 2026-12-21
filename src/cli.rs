use std::path::PathBuf;

use clap::{ArgAction, Command, CommandFactory, Parser};

use crate::render;

#[derive(Parser, Debug)]
#[command(
    name = "procprism",
    version = env!("PROCPRISM_VERSION"),
    about = "Pure userspace process inspector"
)]
pub struct Args {
    /// PID to inspect (one-shot mode). Omit for live dashboard.
    pub pid: Option<String>,

    /// Limit one-shot output to a section (repeatable or comma-separated).
    #[arg(short = 's', long = "section", value_name = "SECTION", value_delimiter = ',')]
    pub sections: Vec<String>,

    /// Print a compact one-shot report.
    #[arg(long, action = ArgAction::SetTrue)]
    pub compact: bool,

    /// Emit a stable versioned JSON document for one-shot output.
    #[arg(long, action = ArgAction::SetTrue)]
    pub json: bool,

    /// Select the UI color theme.
    #[arg(long, value_name = "THEME", value_parser = ["dark", "light", "mono"])]
    pub theme: Option<String>,

    /// Use ASCII-only terminal rendering.
    #[arg(long, action = ArgAction::SetTrue, conflicts_with = "no_ascii")]
    pub ascii: bool,

    /// Disable configured ASCII-only terminal rendering.
    #[arg(long, action = ArgAction::SetTrue)]
    pub no_ascii: bool,

    /// Persist the effective theme and ASCII setting.
    #[arg(long, action = ArgAction::SetTrue)]
    pub save_config: bool,

    /// Read and write configuration at this path.
    #[arg(long, value_name = "PATH")]
    pub config: Option<PathBuf>,
}

pub fn command() -> Command {
    Args::command()
}

pub fn parse_sections(values: &[String]) -> Result<Vec<render::Section>, String> {
    let mut sections = Vec::new();
    for value in values {
        let section =
            render::Section::parse(value).ok_or_else(|| format!("invalid section: {value}"))?;
        if !sections.contains(&section) {
            sections.push(section);
        }
    }
    Ok(sections)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_exposes_public_options_and_version() {
        let command = command();
        for option in
            ["sections", "compact", "json", "theme", "ascii", "no_ascii", "save_config", "config"]
        {
            assert!(command.get_arguments().any(|argument| argument.get_id() == option));
        }
        assert_eq!(command.get_name(), "procprism");
        assert!(command.get_version().is_some());
    }

    #[test]
    fn sections_are_deduplicated_in_user_order() {
        let values = vec!["memory".to_string(), "memory".to_string(), "io".to_string()];
        assert_eq!(
            parse_sections(&values).unwrap(),
            vec![render::Section::Memory, render::Section::Io]
        );
        assert!(parse_sections(&["bogus".to_string()]).is_err());
    }
}
