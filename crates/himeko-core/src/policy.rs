//! Who may use what.
//!
//! The order is fixed:
//!
//! 1. The bot owner may use everything, so that a wrong rule can be repaired.
//! 2. A command that manages a server needs Discord's Manage Server there. No
//!    rule replaces that.
//! 3. Any matching deny refuses, whoever wrote it and whatever allows exist.
//! 4. Where the owner's mode is a whitelist, one of the owner's allows has to
//!    match. A server's own allows cannot open what the owner keeps closed.
//! 5. Where the server's mode is a whitelist, one of its allows has to match.
//!
//! Assistance asks the same model as Intelligence, so what closes Intelligence
//! closes it too, unless a rule allows Assistance or the command itself.

use std::collections::BTreeMap;

macro_rules! names {
    ($(#[$meta:meta])* $type:ident { $($variant:ident = $name:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum $type { $($variant),+ }

        impl $type {
            pub const ALL: &[Self] = &[$(Self::$variant),+];

            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }

            pub fn from_name(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|item| item.name() == name)
            }
        }
    };
}

names! {
    Feature {
        Speech = "speech",
        Intelligence = "intelligence",
        Assistance = "assistance",
        Receptionist = "receptionist",
        Community = "community",
        Bulletin = "bulletin",
        Gaming = "gaming",
        Utilities = "utilities",
        Administration = "administration",
    }
}

names! {
    Mode { Whitelist = "whitelist", Blacklist = "blacklist" }
}

names! {
    Effect { Allow = "allow", Deny = "deny" }
}

impl Feature {
    /// Speech and AI cost shared quota, so they start closed.
    pub const fn default_mode(self) -> Mode {
        match self {
            Self::Speech | Self::Intelligence | Self::Assistance => Mode::Whitelist,
            _ => Mode::Blacklist,
        }
    }

    /// The feature it cannot do without.
    pub const fn base(self) -> Option<Self> {
        match self {
            Self::Assistance => Some(Self::Intelligence),
            _ => None,
        }
    }
}

/// What Discord itself has to grant for a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Everyone,
    ServerManager,
    BotOwner,
}

/// Whose rule it is, and so where it applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Scope {
    /// The bot owner's, everywhere.
    Bot,
    Server(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Subject {
    Everyone,
    User(u64),
    Role(u64),
    /// Everybody in one server. Only the bot owner's rules use it.
    Server(u64),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Target {
    Everything,
    Feature(Feature),
    /// A full command path such as `vt add`; a parent covers what is below it.
    Command(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Rule {
    pub scope: Scope,
    pub subject: Subject,
    pub target: Target,
    pub effect: Effect,
}

/// Taken from the authenticated event, never from text or a model.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Actor {
    pub user: u64,
    pub server: Option<u64>,
    pub roles: Vec<u64>,
    pub manages_server: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request<'a> {
    pub feature: Feature,
    pub command: &'a str,
    pub level: Level,
}

/// The reason is kept, so that inspection shows what a check used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Owner,
    Allowed,
    NeedsBotOwner,
    NeedsServerManager,
    Denied(Rule),
    NotWhitelisted(Scope),
}

impl Decision {
    pub const fn is_allowed(&self) -> bool {
        matches!(self, Self::Owner | Self::Allowed)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Policy {
    owner: u64,
    rules: Vec<Rule>,
    modes: BTreeMap<(Scope, Feature), Mode>,
}

impl Policy {
    pub fn new(owner: u64, rules: Vec<Rule>, modes: BTreeMap<(Scope, Feature), Mode>) -> Self {
        Self {
            owner,
            rules,
            modes,
        }
    }

    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// The rules that concern somebody, about whatever they do.
    pub fn rules_for(&self, actor: &Actor) -> impl Iterator<Item = &Rule> {
        self.rules.iter().filter(|rule| rule.concerns(actor))
    }

    pub const fn is_owner(&self, user: u64) -> bool {
        self.owner != 0 && self.owner == user
    }

    /// The same policy with one more rule, to see what it would do.
    pub fn with_rule(&self, rule: Rule) -> Self {
        let mut other = self.clone();
        other.rules.push(rule);
        other
    }

    pub fn with_mode(&self, scope: Scope, feature: Feature, mode: Mode) -> Self {
        let mut other = self.clone();
        other.modes.insert((scope, feature), mode);
        other
    }

    /// Whether ordinary members of a server are kept out by the bot's owner,
    /// whatever the server itself allows.
    pub fn is_closed_by_owner(&self, server: u64, feature: Feature) -> bool {
        let anybody = Actor {
            server: Some(server),
            roles: vec![server],
            ..Actor::default()
        };
        let request = Request {
            feature,
            command: "",
            level: Level::Everyone,
        };
        matches!(
            self.check(&anybody, &request),
            Decision::NotWhitelisted(Scope::Bot)
        )
    }

    /// The denials that hold for one person by name.
    pub fn bans<'a>(
        &'a self,
        server: Option<u64>,
        user: u64,
        features: &'a [Feature],
    ) -> impl Iterator<Item = &'a Rule> {
        self.rules.iter().filter(move |rule| {
            rule.effect == Effect::Deny
                && rule.subject == Subject::User(user)
                && (rule.scope == Scope::Bot || server.map(Scope::Server) == Some(rule.scope))
                && match &rule.target {
                    Target::Everything => true,
                    Target::Feature(feature) => features.contains(feature),
                    Target::Command(_) => false,
                }
        })
    }

    /// A server is open to its members unless it says otherwise.
    pub fn mode(&self, scope: Scope, feature: Feature) -> Mode {
        self.modes
            .get(&(scope, feature))
            .copied()
            .unwrap_or(match scope {
                Scope::Bot => feature.default_mode(),
                Scope::Server(_) => Mode::Blacklist,
            })
    }

    pub fn check(&self, actor: &Actor, request: &Request<'_>) -> Decision {
        if self.is_owner(actor.user) {
            return Decision::Owner;
        }
        match request.level {
            Level::BotOwner => return Decision::NeedsBotOwner,
            Level::ServerManager if actor.server.is_none() || !actor.manages_server => {
                return Decision::NeedsServerManager;
            }
            _ => {}
        }
        let matching = || {
            self.rules
                .iter()
                .filter(|rule| rule.matches(actor, request))
        };
        let base = request.feature.base();
        let about_base = || {
            self.rules.iter().filter(|rule| {
                base.is_some_and(|base| rule.target == Target::Feature(base))
                    && rule.concerns(actor)
            })
        };
        if let Some(rule) = matching()
            .chain(about_base())
            .find(|rule| rule.effect == Effect::Deny)
        {
            return Decision::Denied(rule.clone());
        }
        let allows =
            |rule: &Rule, scope: Scope| rule.effect == Effect::Allow && rule.scope == scope;
        let layers = std::iter::once(Scope::Bot).chain(actor.server.map(Scope::Server));
        for scope in layers {
            let closed = |feature| self.mode(scope, feature) == Mode::Whitelist;
            if matching().any(|rule| allows(rule, scope)) {
                continue;
            }
            if closed(request.feature)
                || base.is_some_and(closed) && !about_base().any(|rule| allows(rule, scope))
            {
                return Decision::NotWhitelisted(scope);
            }
        }
        Decision::Allowed
    }
}

impl Rule {
    fn concerns(&self, actor: &Actor) -> bool {
        let here = match self.scope {
            Scope::Bot => true,
            Scope::Server(server) => actor.server == Some(server),
        };
        let them = match self.subject {
            Subject::Everyone => true,
            Subject::User(user) => user == actor.user,
            Subject::Role(role) => actor.roles.contains(&role),
            Subject::Server(server) => self.scope == Scope::Bot && actor.server == Some(server),
        };
        here && them
    }

    fn matches(&self, actor: &Actor, request: &Request<'_>) -> bool {
        let this = match &self.target {
            Target::Everything => true,
            Target::Feature(feature) => *feature == request.feature,
            Target::Command(path) => request
                .command
                .strip_prefix(path.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(' ')),
        };
        this && self.concerns(actor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: u64 = 1;
    const FRIEND: u64 = 2;
    const GUEST: u64 = 3;
    const SERVER: u64 = 100;
    const SAY: Request<'static> = Request {
        feature: Feature::Speech,
        command: "join",
        level: Level::Everyone,
    };

    fn actor(user: u64) -> Actor {
        Actor {
            user,
            server: Some(SERVER),
            roles: vec![7],
            manages_server: false,
        }
    }

    fn rule(scope: Scope, subject: Subject, target: Target, effect: Effect) -> Rule {
        Rule {
            scope,
            subject,
            target,
            effect,
        }
    }

    fn friend_may_speak() -> Rule {
        rule(
            Scope::Bot,
            Subject::User(FRIEND),
            Target::Feature(Feature::Speech),
            Effect::Allow,
        )
    }

    fn policy(rules: Vec<Rule>) -> Policy {
        Policy::new(OWNER, rules, BTreeMap::new())
    }

    #[test]
    fn speech_is_closed_and_utilities_are_open_by_default() {
        let policy = policy(vec![friend_may_speak()]);
        assert_eq!(policy.check(&actor(FRIEND), &SAY), Decision::Allowed);
        assert_eq!(
            policy.check(&actor(GUEST), &SAY),
            Decision::NotWhitelisted(Scope::Bot)
        );
        let count = Request {
            feature: Feature::Utilities,
            command: "text count",
            level: Level::Everyone,
        };
        assert_eq!(policy.check(&actor(GUEST), &count), Decision::Allowed);
    }

    #[test]
    fn a_deny_beats_every_allow_in_any_order() {
        let deny = rule(
            Scope::Server(SERVER),
            Subject::Role(7),
            Target::Everything,
            Effect::Deny,
        );
        for rules in [
            vec![deny.clone(), friend_may_speak()],
            vec![friend_may_speak(), deny.clone()],
        ] {
            assert_eq!(
                policy(rules).check(&actor(FRIEND), &SAY),
                Decision::Denied(deny.clone())
            );
        }
    }

    #[test]
    fn a_server_cannot_open_what_the_owner_keeps_closed() {
        let local = rule(
            Scope::Server(SERVER),
            Subject::Everyone,
            Target::Everything,
            Effect::Allow,
        );
        assert_eq!(
            policy(vec![local]).check(&actor(GUEST), &SAY),
            Decision::NotWhitelisted(Scope::Bot)
        );
        let whole = rule(
            Scope::Bot,
            Subject::Server(SERVER),
            Target::Feature(Feature::Speech),
            Effect::Allow,
        );
        assert_eq!(
            policy(vec![whole]).check(&actor(GUEST), &SAY),
            Decision::Allowed
        );
        // A server's rule that names another server has no meaning.
        let forged = rule(
            Scope::Server(SERVER),
            Subject::Server(SERVER),
            Target::Everything,
            Effect::Deny,
        );
        assert_eq!(
            policy(vec![friend_may_speak(), forged]).check(&actor(FRIEND), &SAY),
            Decision::Allowed
        );
    }

    #[test]
    fn a_server_can_narrow_further() {
        let modes = BTreeMap::from([((Scope::Server(SERVER), Feature::Speech), Mode::Whitelist)]);
        let closed = Policy::new(OWNER, vec![friend_may_speak()], modes.clone());
        assert_eq!(
            closed.check(&actor(FRIEND), &SAY),
            Decision::NotWhitelisted(Scope::Server(SERVER))
        );
        let elsewhere = Actor {
            server: Some(200),
            ..actor(FRIEND)
        };
        assert_eq!(closed.check(&elsewhere, &SAY), Decision::Allowed);
        let local = rule(
            Scope::Server(SERVER),
            Subject::Role(7),
            Target::Feature(Feature::Speech),
            Effect::Allow,
        );
        let open = Policy::new(OWNER, vec![friend_may_speak(), local], modes);
        assert_eq!(open.check(&actor(FRIEND), &SAY), Decision::Allowed);
    }

    /// `/explain` and `/summarize` ask the same model as a conversation.
    #[test]
    fn closing_ai_closes_what_is_built_on_it() {
        let explain = Request {
            feature: Feature::Assistance,
            command: "explain",
            level: Level::Everyone,
        };
        let here = Scope::Server(SERVER);
        let modes = |assistance| {
            BTreeMap::from([
                ((Scope::Bot, Feature::Intelligence), Mode::Blacklist),
                ((Scope::Bot, Feature::Assistance), Mode::Blacklist),
                ((here, Feature::Intelligence), Mode::Whitelist),
                ((here, Feature::Assistance), assistance),
            ])
        };
        let allow = |feature| {
            let subject = Subject::User(FRIEND);
            vec![rule(here, subject, Target::Feature(feature), Effect::Allow)]
        };
        let check =
            |rules, modes, user| Policy::new(OWNER, rules, modes).check(&actor(user), &explain);

        let closed = Decision::NotWhitelisted(here);
        assert_eq!(check(vec![], modes(Mode::Blacklist), GUEST), closed);
        for feature in [Feature::Intelligence, Feature::Assistance] {
            let rules = allow(feature);
            assert_eq!(
                check(rules.clone(), modes(Mode::Blacklist), FRIEND),
                Decision::Allowed
            );
            assert_eq!(check(rules, modes(Mode::Blacklist), GUEST), closed);
        }
        // Where assistance is closed itself, AI alone does not open it.
        let rules = allow(Feature::Intelligence);
        assert_eq!(check(rules, modes(Mode::Whitelist), FRIEND), closed);

        let deny = rule(
            here,
            Subject::User(GUEST),
            Target::Feature(Feature::Intelligence),
            Effect::Deny,
        );
        let open = BTreeMap::from([
            ((Scope::Bot, Feature::Intelligence), Mode::Blacklist),
            ((Scope::Bot, Feature::Assistance), Mode::Blacklist),
        ]);
        assert_eq!(
            check(vec![deny.clone()], open.clone(), GUEST),
            Decision::Denied(deny)
        );
        assert_eq!(check(vec![], open, GUEST), Decision::Allowed);
    }

    #[test]
    fn rules_never_replace_discord_permissions() {
        let all = rule(
            Scope::Bot,
            Subject::User(FRIEND),
            Target::Everything,
            Effect::Allow,
        );
        let policy = policy(vec![all]);
        let manage = Request {
            feature: Feature::Administration,
            command: "settings",
            level: Level::ServerManager,
        };
        assert_eq!(
            policy.check(&actor(FRIEND), &manage),
            Decision::NeedsServerManager
        );
        let manager = Actor {
            manages_server: true,
            ..actor(FRIEND)
        };
        assert_eq!(policy.check(&manager, &manage), Decision::Allowed);
        assert_eq!(
            policy.check(
                &Actor {
                    server: None,
                    ..manager.clone()
                },
                &manage
            ),
            Decision::NeedsServerManager
        );
        let own = Request {
            level: Level::BotOwner,
            ..manage
        };
        assert_eq!(policy.check(&manager, &own), Decision::NeedsBotOwner);
    }

    #[test]
    fn the_owner_can_always_repair() {
        let lockout = rule(
            Scope::Bot,
            Subject::Everyone,
            Target::Everything,
            Effect::Deny,
        );
        let policy = policy(vec![lockout]);
        assert_eq!(policy.check(&actor(OWNER), &SAY), Decision::Owner);
        assert!(!policy.check(&actor(FRIEND), &SAY).is_allowed());
        // An unset owner is nobody, not user 0.
        assert!(!Policy::default().is_owner(0));
    }

    #[test]
    fn a_command_rule_covers_its_subcommands_only() {
        let deny = |path: &str| {
            rule(
                Scope::Bot,
                Subject::Everyone,
                Target::Command(path.into()),
                Effect::Deny,
            )
        };
        let add = Request {
            feature: Feature::Utilities,
            command: "vt add",
            level: Level::Everyone,
        };
        assert!(
            !policy(vec![deny("vt")])
                .check(&actor(GUEST), &add)
                .is_allowed()
        );
        assert!(
            !policy(vec![deny("vt add")])
                .check(&actor(GUEST), &add)
                .is_allowed()
        );
        assert!(
            policy(vec![deny("v")])
                .check(&actor(GUEST), &add)
                .is_allowed()
        );
        assert!(
            policy(vec![deny("vt list")])
                .check(&actor(GUEST), &add)
                .is_allowed()
        );
    }

    #[test]
    fn names_round_trip() {
        for feature in Feature::ALL {
            assert_eq!(Feature::from_name(feature.name()), Some(*feature));
        }
        assert_eq!(Mode::from_name("other"), None);
    }

    #[test]
    fn what_the_owner_closed_and_who_is_still_banned() {
        let ban = |scope, target| Rule {
            scope,
            subject: Subject::User(GUEST),
            target,
            effect: Effect::Deny,
        };
        let speech = Target::Feature(Feature::Speech);
        let policy = Policy::new(OWNER, Vec::new(), BTreeMap::new());
        assert!(policy.is_closed_by_owner(SERVER, Feature::Speech));
        assert!(!policy.is_closed_by_owner(SERVER, Feature::Utilities));
        let open = policy.with_mode(Scope::Bot, Feature::Speech, Mode::Blacklist);
        assert!(!open.is_closed_by_owner(SERVER, Feature::Speech));
        let banned = open
            .with_rule(ban(Scope::Bot, speech.clone()))
            .with_rule(ban(Scope::Server(SERVER + 1), speech))
            .with_rule(ban(Scope::Server(SERVER), Target::Everything));
        let count = |server, features| banned.bans(server, GUEST, features).count();
        assert_eq!(count(Some(SERVER), &[Feature::Speech]), 2);
        assert_eq!(count(Some(SERVER), &[Feature::Gaming]), 1);
        assert_eq!(count(None, &[Feature::Speech]), 1);
        assert_eq!(banned.bans(None, FRIEND, &[Feature::Speech]).count(), 0);
    }
}
