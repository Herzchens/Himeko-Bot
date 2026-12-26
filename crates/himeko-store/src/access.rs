//! Permission rules and modes.

use std::collections::BTreeMap;

use himeko_core::policy::{Effect, Feature, Mode, Rule, Scope, Subject, Target};
use rusqlite::{Transaction, params};

use crate::{Error, Result, Store};

type Row = (u64, &'static str, u64, &'static str, String, &'static str);

fn row(rule: &Rule) -> Row {
    let (subject_kind, subject) = match rule.subject {
        Subject::Everyone => ("everyone", 0),
        Subject::User(id) => ("user", id),
        Subject::Role(id) => ("role", id),
        Subject::Server(id) => ("server", id),
    };
    let (target_kind, target) = match &rule.target {
        Target::Everything => ("everything", String::new()),
        Target::Feature(feature) => ("feature", feature.name().to_owned()),
        Target::Command(path) => ("command", path.clone()),
    };
    (
        server(rule.scope),
        subject_kind,
        subject,
        target_kind,
        target,
        rule.effect.name(),
    )
}

const fn server(scope: Scope) -> u64 {
    match scope {
        Scope::Bot => 0,
        Scope::Server(id) => id,
    }
}

const fn scope(server: u64) -> Scope {
    if server == 0 {
        Scope::Bot
    } else {
        Scope::Server(server)
    }
}

/// A rule that cannot be understood must not be skipped: it may be a deny.
fn unknown(what: &str) -> Error {
    Error::Damaged(format!("unknown value in a permission rule: {what}"))
}

pub(crate) fn insert(tx: &Transaction<'_>, rule: &Rule) -> Result<bool> {
    Ok(tx.execute(
        "INSERT OR IGNORE INTO rule VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        row(rule),
    )? > 0)
}

impl Store {
    pub async fn rules(&self) -> Result<Vec<Rule>> {
        self.call(|connection| {
            let mut query = connection.prepare("SELECT * FROM rule")?;
            let mut rows = query.query([])?;
            let mut rules = Vec::new();
            while let Some(row) = rows.next()? {
                let (kind, id): (String, u64) = (row.get(1)?, row.get(2)?);
                let subject = match kind.as_str() {
                    "everyone" => Subject::Everyone,
                    "user" => Subject::User(id),
                    "role" => Subject::Role(id),
                    "server" => Subject::Server(id),
                    other => return Err(unknown(other)),
                };
                let (kind, name): (String, String) = (row.get(3)?, row.get(4)?);
                let target = match kind.as_str() {
                    "everything" => Target::Everything,
                    "feature" => {
                        Target::Feature(Feature::from_name(&name).ok_or_else(|| unknown(&name))?)
                    }
                    "command" => Target::Command(name),
                    other => return Err(unknown(other)),
                };
                let effect: String = row.get(5)?;
                let effect = Effect::from_name(&effect).ok_or_else(|| unknown(&effect))?;
                rules.push(Rule {
                    scope: scope(row.get(0)?),
                    subject,
                    target,
                    effect,
                });
            }
            Ok(rules)
        })
        .await
    }

    pub async fn modes(&self) -> Result<BTreeMap<(Scope, Feature), Mode>> {
        self.call(|connection| {
            let mut query = connection.prepare("SELECT server, feature, mode FROM mode")?;
            let mut rows = query.query([])?;
            let mut modes = BTreeMap::new();
            while let Some(row) = rows.next()? {
                let (feature, mode): (String, String) = (row.get(1)?, row.get(2)?);
                let feature = Feature::from_name(&feature).ok_or_else(|| unknown(&feature))?;
                let mode = Mode::from_name(&mode).ok_or_else(|| unknown(&mode))?;
                modes.insert((scope(row.get(0)?), feature), mode);
            }
            Ok(modes)
        })
        .await
    }

    /// Whether the rule is new.
    pub async fn add_rule(&self, rule: Rule) -> Result<bool> {
        self.write(move |tx| insert(tx, &rule)).await
    }

    pub async fn remove_rule(&self, rule: Rule) -> Result<bool> {
        self.write(move |tx| {
            Ok(tx.execute(
                "DELETE FROM rule WHERE server = ?1 AND subject_kind = ?2 AND subject = ?3
                 AND target_kind = ?4 AND target = ?5 AND effect = ?6",
                row(&rule),
            )? > 0)
        })
        .await
    }

    /// Changing the mode keeps every rule.
    pub async fn set_mode(&self, scope: Scope, feature: Feature, mode: Mode) -> Result<()> {
        self.write(move |tx| {
            tx.execute(
                "INSERT INTO mode VALUES (?1, ?2, ?3) ON CONFLICT DO UPDATE SET mode = excluded.mode",
                params![server(scope), feature.name(), mode.name()],
            )?;
            Ok(())
        })
        .await
    }

    /// Removes the rules and modes of one scope and nothing else.
    pub async fn reset_access(&self, scope: Scope) -> Result<usize> {
        self.write(move |tx| {
            tx.execute("DELETE FROM mode WHERE server = ?1", [server(scope)])?;
            Ok(tx.execute("DELETE FROM rule WHERE server = ?1", [server(scope)])?)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rules_and_modes_round_trip_and_reset_by_scope() {
        let store = Store::in_memory().await.unwrap();
        let rules = [
            Rule {
                scope: Scope::Bot,
                subject: Subject::User(1),
                target: Target::Everything,
                effect: Effect::Allow,
            },
            Rule {
                scope: Scope::Bot,
                subject: Subject::Server(9),
                target: Target::Feature(Feature::Speech),
                effect: Effect::Allow,
            },
            Rule {
                scope: Scope::Server(9),
                subject: Subject::Role(3),
                target: Target::Command("vt add".into()),
                effect: Effect::Deny,
            },
            Rule {
                scope: Scope::Server(9),
                subject: Subject::Everyone,
                target: Target::Everything,
                effect: Effect::Deny,
            },
        ];
        for rule in &rules {
            assert!(store.add_rule(rule.clone()).await.unwrap());
            assert!(!store.add_rule(rule.clone()).await.unwrap());
        }
        let stored = store.rules().await.unwrap();
        assert!(stored.len() == 4 && rules.iter().all(|rule| stored.contains(rule)));

        store
            .set_mode(Scope::Server(9), Feature::Speech, Mode::Whitelist)
            .await
            .unwrap();
        store
            .set_mode(Scope::Bot, Feature::Speech, Mode::Blacklist)
            .await
            .unwrap();
        store
            .set_mode(Scope::Bot, Feature::Speech, Mode::Whitelist)
            .await
            .unwrap();
        assert_eq!(store.rules().await.unwrap().len(), 4);

        assert_eq!(store.reset_access(Scope::Server(9)).await.unwrap(), 2);
        assert_eq!(
            store.modes().await.unwrap(),
            BTreeMap::from([((Scope::Bot, Feature::Speech), Mode::Whitelist)])
        );
        assert!(store.remove_rule(rules[0].clone()).await.unwrap());
        assert_eq!(store.rules().await.unwrap(), [rules[1].clone()]);
    }

    #[tokio::test]
    async fn an_unreadable_rule_is_an_error_and_not_an_allow() {
        let store = Store::in_memory().await.unwrap();
        store
            .write(|tx| {
                Ok(tx.execute(
                    "INSERT INTO rule VALUES (0, 'user', 1, 'feature', 'gone', 'deny')",
                    [],
                )?)
            })
            .await
            .unwrap();
        assert!(matches!(store.rules().await, Err(Error::Damaged(_))));
    }
}
