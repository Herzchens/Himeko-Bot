//! The command line.

use std::path::PathBuf;

pub const HELP: &str = "\
Usage: himeko-bot [run | check-config] [--config FILE]

  run            Connect to Discord (default)
  check-config   Validate the configuration and exit
  --config FILE  Configuration file (default: config.yml)
  --version      Print the version
  --help         Print this help";

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Run { path: PathBuf },
    CheckConfig { path: PathBuf },
    Version,
    Help,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("unknown argument: {0}")]
    Unknown(String),
    #[error("--config needs a file")]
    MissingPath,
}

pub fn parse(arguments: &[String]) -> Result<Command, Refused> {
    let mut path = PathBuf::from("config.yml");
    let mut check = false;
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "run" => check = false,
            "check-config" | "--check-config" => check = true,
            "--config" => path = arguments.next().ok_or(Refused::MissingPath)?.into(),
            "--version" | "-V" => return Ok(Command::Version),
            "--help" | "-h" => return Ok(Command::Help),
            other => return Err(Refused::Unknown(other.to_owned())),
        }
    }
    Ok(if check {
        Command::CheckConfig { path }
    } else {
        Command::Run { path }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &str) -> Result<Command, Refused> {
        parse(
            &line
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn commands_and_paths_are_read() {
        assert_eq!(
            parsed(""),
            Ok(Command::Run {
                path: "config.yml".into()
            })
        );
        assert_eq!(
            parsed("--check-config --config a.yml"),
            Ok(Command::CheckConfig {
                path: "a.yml".into()
            })
        );
        assert_eq!(parsed("--config"), Err(Refused::MissingPath));
        assert_eq!(
            parsed("--conifg a"),
            Err(Refused::Unknown("--conifg".into()))
        );
    }
}
