//! The command line.

use std::path::PathBuf;

pub const HELP: &str = "\
Usage: himeko-bot [run | check-config | import-v1 FILE] [--config FILE]

  run            Connect to Discord (default)
  check-config   Validate the configuration and exit
  import-v1 FILE Take over the configuration of V1: writes the new
                 configuration file and fills the database
  --config FILE  Configuration file (default: config.yml)
  --version      Print the version
  --help         Print this help";

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Run { path: PathBuf },
    CheckConfig { path: PathBuf },
    Import { from: PathBuf, path: PathBuf },
    Version,
    Help,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("unknown argument: {0}")]
    Unknown(String),
    #[error("a file name is missing")]
    MissingPath,
}

pub fn parse(arguments: &[String]) -> Result<Command, Refused> {
    let mut path = PathBuf::from("config.yml");
    let mut check = false;
    let mut import = None;
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "run" => check = false,
            "check-config" | "--check-config" => check = true,
            "import-v1" => import = Some(arguments.next().ok_or(Refused::MissingPath)?.into()),
            "--config" => path = arguments.next().ok_or(Refused::MissingPath)?.into(),
            "--version" | "-V" => return Ok(Command::Version),
            "--help" | "-h" => return Ok(Command::Help),
            other => return Err(Refused::Unknown(other.to_owned())),
        }
    }
    if let Some(from) = import {
        return Ok(Command::Import { from, path });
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
