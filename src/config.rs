//! The configuration file: what the operator decides before the bot starts.

use std::fmt;
use std::path::Path;

use serde::Deserialize;

/// A value that is never printed.
#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_empty() {
            "(empty)"
        } else {
            "(secret)"
        })
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub bot: Bot,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Bot {
    pub token: Secret,
    pub owner_id: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot read the file: {0}")]
    Read(#[from] std::io::Error),
    /// Only the place is given: the parser quotes the source, secrets included.
    #[error("invalid YAML or unknown setting{0}")]
    Parse(String),
    #[error("{0}")]
    Invalid(&'static str),
}

impl Config {
    pub fn load(path: &Path) -> Result<Self, Error> {
        Self::parse(&std::fs::read_to_string(path)?)
    }

    pub fn parse(text: &str) -> Result<Self, Error> {
        let config: Self = serde_saphyr::from_str(text).map_err(|error| {
            let place = error.location().map(|at| format!(" at line {}", at.line()));
            Error::Parse(place.unwrap_or_default())
        })?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<(), Error> {
        let token = self.bot.token.expose();
        if token.split('.').count() != 3 || token.contains(char::is_whitespace) {
            return Err(Error::Invalid("bot.token is not a Discord bot token"));
        }
        if self.bot.owner_id == 0 {
            return Err(Error::Invalid("bot.owner_id is missing"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = "bot:\n  token: aaa.bbb.ccc\n  owner_id: 42\n";

    #[test]
    fn a_valid_file_is_read_and_its_token_is_never_shown() {
        let config = Config::parse(VALID).unwrap();
        assert_eq!(config.bot.owner_id, 42);
        assert!(!format!("{config:?}").contains("aaa"));
    }

    #[test]
    fn errors_name_the_place_but_not_the_content() {
        for text in [
            "bot:\n  token: hunter2.secret.x\n  owner_id: 1\n  tokne: hunter2\n",
            "bot:\n  token: hunter2\n  owner_id: 1\n",
            "bot: [hunter2",
        ] {
            let error = Config::parse(text).unwrap_err();
            assert!(
                !format!("{error} {error:?}").contains("hunter2"),
                "{error:?}"
            );
        }
        assert!(Config::parse(&VALID.replace("42", "0")).is_err());
    }
}
