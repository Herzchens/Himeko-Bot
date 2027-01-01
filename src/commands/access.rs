//! Rules about who may use what.

use himeko_core::policy::{Effect, Feature, Mode, Policy, Rule, Scope, Subject, Target};

use super::{FEATURES, run};
use crate::call::{Answer, Call, Failure, Reply};
use crate::registry::{self, Choice, Kind, Opt, Spec};

const SCOPES: &[Choice] = &[
    ("server", "Máy chủ này", "This server"),
    (
        "bot",
        "Toàn bot (chỉ chủ bot)",
        "The whole bot (bot owner only)",
    ),
];
const MODES: &[Choice] = &[
    (
        "whitelist",
        "Chỉ người được cho phép",
        "Only those who are allowed",
    ),
    (
        "blacklist",
        "Mọi người trừ người bị chặn",
        "Everybody who is not denied",
    ),
];

const USER: Opt = Opt::new("user", Kind::User, "Một người", "One person");
const ROLE: Opt = Opt::new("role", Kind::Role, "Một vai trò", "One role");
const FEATURE: Opt =
    Opt::new("feature", Kind::Text(20), "Một tính năng", "One feature").choices(FEATURES);
const COMMAND: Opt = Opt::new(
    "command",
    Kind::Text(65),
    "Một lệnh, ví dụ: vt add",
    "One command, such as: vt add",
)
.suggest(commands);
const SCOPE: Opt =
    Opt::new("scope", Kind::Text(6), "Áp dụng ở đâu", "Where it applies").choices(SCOPES);
const WHOLE_SERVER: Opt = Opt::new(
    "server_id",
    Kind::Text(20),
    "ID của cả một máy chủ (chỉ chủ bot)",
    "The ID of a whole server (bot owner only)",
);

const PARTS: &[Choice] = &[
    ("tts", "Chỉ giọng nói (TTS)", "Speech only (TTS)"),
    ("ai", "Chỉ AI", "AI only"),
];
const PERSON_AND_PART: &[Opt] = &[
    Opt::new("user", Kind::User, "Một người", "One person").required(),
    Opt::new(
        "feature",
        Kind::Text(3),
        "Bỏ trống là cả hai",
        "Leave empty for both",
    )
    .choices(PARTS),
];
const RULE: &[Opt] = &[USER, ROLE, FEATURE, COMMAND, SCOPE, WHOLE_SERVER];

pub const COMMANDS: &[Spec] = &[
    Spec::new(
        "access allow",
        Feature::Administration,
        "Cho phép dùng tính năng",
        "Allow a feature or command",
        run!(allow),
    )
    .options(RULE)
    .managers()
    .changes()
    .private(),
    Spec::new(
        "access deny",
        Feature::Administration,
        "Chặn dùng tính năng; luôn thắng luật cho phép",
        "Deny a feature or command; beats every allow",
        run!(deny),
    )
    .options(RULE)
    .managers()
    .changes()
    .private(),
    Spec::new(
        "access remove",
        Feature::Administration,
        "Gỡ một luật cho phép hoặc chặn",
        "Remove an allow or deny rule",
        run!(remove),
    )
    .options(RULE)
    .managers()
    .changes()
    .private(),
    Spec::new(
        "access list",
        Feature::Administration,
        "Xem các luật",
        "List the rules",
        run!(list),
    )
    .options(&[SCOPE])
    .managers()
    .private(),
    Spec::new(
        "access check",
        Feature::Administration,
        "Xem một người dùng được gì và vì sao",
        "See what a person may use, and why",
        run!(check),
    )
    .options(&[Opt::new("user", Kind::User, "Một người", "One person").required()])
    .managers()
    .private(),
    Spec::new(
        "access mode",
        Feature::Administration,
        "Chọn mặc định của tính năng: mở hay đóng",
        "Choose whether a feature is open or closed by default",
        run!(mode),
    )
    .options(&[
        Opt::new("feature", Kind::Text(20), "Tính năng", "Feature")
            .required()
            .choices(FEATURES),
        Opt::new("mode", Kind::Text(10), "Chế độ", "Mode")
            .required()
            .choices(MODES),
        SCOPE,
    ])
    .managers()
    .changes()
    .private(),
    Spec::new(
        "access reset",
        Feature::Administration,
        "Xóa mọi luật ở đây, kể cả lệnh cấm, và mở lại mọi tính năng đang giới hạn",
        "Remove every rule here, bans included, and reopen every restricted feature",
        run!(reset),
    )
    .managers()
    .destroys()
    .by_hand()
    .private(),
    // V1's names for the same thing.
    Spec::new(
        "add",
        Feature::Administration,
        "Cho một người dùng giọng nói, AI hoặc cả hai",
        "Let a person use speech, AI or both",
        run!(add),
    )
    .options(PERSON_AND_PART)
    .owner()
    .changes(),
    Spec::new(
        "mode",
        Feature::Administration,
        "Mở giọng nói và AI cho mọi người, hoặc chỉ người được cho phép",
        "Open speech and AI to everybody, or only to those who are allowed",
        run!(mode_everywhere),
    )
    .options(&[
        Opt::new("mode", Kind::Text(10), "Chế độ", "Mode")
            .required()
            .choices(MODES),
        Opt::new(
            "feature",
            Kind::Text(20),
            "Chỉ một tính năng",
            "Only one feature",
        )
        .choices(FEATURES),
    ])
    .owner()
    .changes(),
    Spec::new(
        "remove",
        Feature::Administration,
        "Thu lại quyền dùng giọng nói, AI hoặc cả hai",
        "Take access to speech, AI or both back",
        run!(revoke),
    )
    .options(PERSON_AND_PART)
    .owner()
    .changes(),
];

fn commands(_: &crate::app::App, typed: &str) -> Vec<String> {
    registry::all()
        .map(|spec| spec.path)
        .filter(|path| path.contains(typed))
        .map(str::to_owned)
        .collect()
}

/// The bot's scope belongs to the owner; servers decide for themselves only.
fn scope(call: &Call) -> Result<Scope, Failure> {
    match call.text("scope") {
        Some("bot") if call.is_owner() => Ok(Scope::Bot),
        Some("bot") => Err(Failure::refuse(call.say(
            "Chỉ chủ bot đặt được luật toàn bot.",
            "Only the bot owner sets rules for the whole bot.",
        ))),
        _ => Ok(Scope::Server(call.server()?.get())),
    }
}

fn rule(call: &Call, effect: Effect) -> Result<Rule, Failure> {
    let scope = scope(call)?;
    let refuse = |vi: &str, en: &str| Err(Failure::refuse(call.say(vi, en)));
    let subject = match (
        call.user_arg("user"),
        call.role("role"),
        call.text("server_id"),
    ) {
        (Some(user), None, None) => Subject::User(user),
        (None, Some(role), None) => Subject::Role(role),
        (None, None, Some(id)) => match id.trim().parse() {
            Ok(id) if scope == Scope::Bot && (1..=i64::MAX as u64).contains(&id) => {
                Subject::Server(id)
            }
            _ => {
                return refuse(
                    "Cả máy chủ chỉ dùng với phạm vi toàn bot và một ID đúng.",
                    "A whole server needs the bot scope and a valid ID.",
                );
            }
        },
        (None, None, None) => Subject::Everyone,
        _ => {
            return refuse(
                "Chỉ chọn một đối tượng thôi nhé.",
                "Please choose one subject only.",
            );
        }
    };
    let target = match (
        call.text("feature").and_then(Feature::from_name),
        call.text("command"),
    ) {
        (Some(feature), None) => Target::Feature(feature),
        (None, Some(command)) => {
            let path = command.trim().trim_start_matches('/').to_owned();
            let known = registry::all()
                .any(|spec| spec.path == path || spec.path.starts_with(&format!("{path} ")));
            if !known {
                return refuse("Mình không có lệnh đó.", "There is no such command.");
            }
            Target::Command(path)
        }
        (None, None) if subject != Subject::Everyone => Target::Everything,
        (None, None) => {
            return refuse(
                "Hãy chọn người, vai trò, tính năng hoặc lệnh.",
                "Please choose a person, role, feature or command.",
            );
        }
        _ => {
            return refuse(
                "Chỉ chọn tính năng hoặc lệnh, không chọn cả hai.",
                "Please choose a feature or a command, not both.",
            );
        }
    };
    Ok(Rule {
        scope,
        subject,
        target,
        effect,
    })
}

fn shown(call: &Call, rule: &Rule) -> String {
    let who = match rule.subject {
        Subject::Everyone => call.say("mọi người", "everybody").to_owned(),
        Subject::User(id) => format!("<@{id}>"),
        Subject::Role(id) => format!("<@&{id}>"),
        Subject::Server(id) => format!("{} `{id}`", call.say("máy chủ", "server")),
    };
    let what = match &rule.target {
        Target::Everything => call.say("mọi thứ", "everything").to_owned(),
        Target::Feature(feature) => format!("`{}`", feature.name()),
        Target::Command(path) => format!("`/{path}`"),
    };
    let sign = if rule.effect == Effect::Allow {
        "✅"
    } else {
        "⛔"
    };
    let place = if rule.scope == Scope::Bot {
        " (bot)"
    } else {
        ""
    };
    format!("{sign} {who} → {what}{place}")
}

/// Refuses a change after which whoever makes it, or the owner of the server,
/// could no longer undo it.
async fn keeps_managers(call: &Call, now: &Policy, then: &Policy) -> Result<(), Failure> {
    let Some(server) = call.actor.server.filter(|_| !call.is_owner()) else {
        return Ok(());
    };
    let mut managers = vec![call.actor.clone()];
    let owner = call
        .context
        .cache
        .guild(server)
        .map(|guild| guild.owner_id.get());
    if let Some(owner) = owner
        && let Ok(member) = serenity::all::GuildId::new(server)
            .member(&call.context, owner)
            .await
    {
        managers.push(crate::gateway::actor_of(&call.context, &member));
    }
    let undo = himeko_core::policy::Request {
        feature: Feature::Administration,
        command: "access reset",
        level: himeko_core::policy::Level::ServerManager,
    };
    let locked_out = managers
        .iter()
        .any(|one| now.check(one, &undo).is_allowed() && !then.check(one, &undo).is_allowed());
    if locked_out {
        return Err(Failure::refuse(call.say(
            "Mình không làm vậy được: bạn hoặc chủ máy chủ sẽ mất luôn lệnh quản trị và không tự sửa lại được.",
            "I will not do that: you or the server's owner would lose the commands for managers, with no way to undo it.",
        )));
    }
    Ok(())
}

/// Says that a server's own rules have no effect while the bot owner keeps a
/// feature closed.
fn closed_by_owner(
    call: &Call,
    policy: &Policy,
    server: u64,
    features: &[Feature],
) -> Option<String> {
    let mut closed: Vec<String> = features
        .iter()
        .filter(|feature| policy.is_closed_by_owner(server, **feature))
        .map(|feature| format!("`{}`", feature.name()))
        .collect();
    closed.sort();
    closed.dedup();
    (!closed.is_empty()).then(|| {
        format!(
            "⚠️ {} {}",
            call.say(
                "Chưa có tác dụng, vì chủ bot <@{}> đang đóng:",
                "No effect yet, because the bot owner <@{}> keeps this closed:",
            )
            .replace("{}", &call.app.config.get().bot.owner_id.to_string()),
            closed.join(", ")
        )
    })
}

fn mode_name(call: &Call, mode: Mode) -> &'static str {
    MODES
        .iter()
        .find(|(name, ..)| *name == mode.name())
        .map_or(mode.name(), |(_, vi, en)| call.locale.pick(vi, en))
}

async fn allow(call: &Call) -> Answer {
    add_rule(call, Effect::Allow).await
}

async fn deny(call: &Call) -> Answer {
    add_rule(call, Effect::Deny).await
}

async fn add_rule(call: &Call, effect: Effect) -> Answer {
    let rule = rule(call, effect)?;
    let mut line = shown(call, &rule);
    let _one_at_a_time = call.app.changing.lock().await;
    let policy = call.app.policy.get();
    keeps_managers(call, &policy, &policy.with_rule(rule.clone())).await?;
    if let (Effect::Allow, Scope::Server(server)) = (effect, rule.scope) {
        let features: Vec<Feature> = match &rule.target {
            Target::Everything => Feature::ALL.to_vec(),
            Target::Feature(feature) => vec![*feature],
            Target::Command(path) => registry::all()
                .filter(|spec| spec.path.starts_with(path.as_str()))
                .map(|spec| spec.feature)
                .collect(),
        };
        if let Some(closed) = closed_by_owner(call, &policy, server, &features) {
            line.push_str(&format!("\n{closed}"));
        }
    }
    if !call.app.store.add_rule(rule).await? {
        return Ok(Reply::text(
            call.say("Luật này đã có rồi.", "That rule exists already."),
        ));
    }
    call.app.refresh_policy().await?;
    Ok(Reply::text(line))
}

async fn remove(call: &Call) -> Answer {
    let _one_at_a_time = call.app.changing.lock().await;
    let mut gone = Vec::new();
    for effect in [Effect::Allow, Effect::Deny] {
        let rule = rule(call, effect)?;
        let line = shown(call, &rule);
        if call.app.store.remove_rule(rule).await? {
            gone.push(line);
        }
    }
    if gone.is_empty() {
        return Ok(Reply::text(
            call.say("Không có luật nào như vậy.", "There is no such rule."),
        ));
    }
    call.app.refresh_policy().await?;
    Ok(Reply::text(format!(
        "{}\n{}",
        call.say("Đã gỡ:", "Removed:"),
        gone.join("\n")
    )))
}

async fn list(call: &Call) -> Answer {
    let scope = scope(call)?;
    let policy = call.app.policy.get();
    let modes: Vec<String> = Feature::ALL
        .iter()
        .map(|feature| {
            format!(
                "`{}`: {}",
                feature.name(),
                mode_name(call, policy.mode(scope, *feature))
            )
        })
        .collect();
    let closed = match scope {
        Scope::Server(server) => closed_by_owner(call, &policy, server, Feature::ALL),
        Scope::Bot => None,
    };
    let closed = closed.map(|text| format!("\n{text}")).unwrap_or_default();
    let rules: Vec<String> = policy
        .rules()
        .iter()
        .filter(|rule| rule.scope == scope)
        .map(|rule| shown(call, rule))
        .collect();
    let rules = if rules.is_empty() {
        call.say("Chưa có luật nào.", "No rules yet.").to_owned()
    } else {
        rules.join("\n")
    };
    let text = format!("{}{closed}\n\n{rules}", modes.join("\n"));
    if text.chars().count() > 1900 {
        return Ok(Reply::text(call.say(
            "Danh sách dài nên mình gửi thành tệp.",
            "The list is long, so here is a file.",
        ))
        .file("access.txt", text));
    }
    Ok(Reply::text(text))
}

async fn check(call: &Call) -> Answer {
    let server = call.server()?;
    let user = call.user_arg("user").unwrap_or(call.actor.user);
    let member = server.member(&call.context, user).await.map_err(|_| {
        Failure::refuse(call.say(
            "Người này không ở trong máy chủ.",
            "They are not in this server.",
        ))
    })?;
    let actor = crate::gateway::actor_of(&call.context, &member);
    let policy = call.app.policy.get();
    let settings = call.settings().await?;
    let mut lines = vec![format!("<@{user}>")];
    for feature in Feature::ALL {
        let request = himeko_core::policy::Request {
            feature: *feature,
            command: "",
            level: himeko_core::policy::Level::Everyone,
        };
        let decision = policy.check(&actor, &request);
        let on = settings.is_enabled(*feature);
        let mut managers = false;
        let why = match &decision {
            himeko_core::policy::Decision::Denied(rule) => shown(call, rule),
            _ if !on => call
                .say("máy chủ đã tắt", "switched off by this server")
                .to_owned(),
            // Its commands also need a permission.
            _ if *feature == Feature::Administration
                && !actor.manages_server
                && !policy.is_owner(user) =>
            {
                managers = true;
                call.say(
                    "cần quyền Quản lý máy chủ",
                    "needs the Manage Server permission",
                )
                .to_owned()
            }
            other => registry::explain(other, call.locale).to_owned(),
        };
        lines.push(format!(
            "{} `{}` — {why}",
            if decision.is_allowed() && on && !managers {
                "✅"
            } else {
                "⛔"
            },
            feature.name()
        ));
    }
    // Rules about single commands go beyond the lines above.
    let single: Vec<String> = policy
        .rules_for(&actor)
        .filter(|rule| matches!(rule.target, Target::Command(_)))
        .map(|rule| shown(call, rule))
        .collect();
    if !single.is_empty() {
        lines.push(format!(
            "\n{}\n{}",
            call.say("Luật riêng cho từng lệnh:", "Rules about single commands:"),
            single.join("\n")
        ));
    }
    if !actor.manages_server && !policy.is_owner(user) {
        lines.push(
            call.say(
                "Lệnh quản trị còn cần quyền Quản lý máy chủ.",
                "Commands for managers also need the Manage Server permission.",
            )
            .to_owned(),
        );
    }
    Ok(Reply::text(lines.join("\n")))
}

async fn mode(call: &Call) -> Answer {
    let scope = scope(call)?;
    let (Some(feature), Some(mode)) = (
        call.text("feature").and_then(Feature::from_name),
        call.text("mode").and_then(Mode::from_name),
    ) else {
        return Err(Failure::Internal(
            "access mode without its arguments".into(),
        ));
    };
    let _one_at_a_time = call.app.changing.lock().await;
    let policy = call.app.policy.get();
    keeps_managers(call, &policy, &policy.with_mode(scope, feature, mode)).await?;
    call.app.store.set_mode(scope, feature, mode).await?;
    call.app.refresh_policy().await?;
    let mut text = format!(
        "`{}`: **{}** ({}). {}",
        feature.name(),
        mode_name(call, mode),
        match scope {
            Scope::Bot => call.say("mọi máy chủ", "every server"),
            Scope::Server(_) => call.say("máy chủ này", "this server"),
        },
        call.say("Các luật cũ vẫn được giữ.", "Existing rules were kept.")
    );
    if mode == Mode::Whitelist {
        text.push_str(call.say(
            " Cho phép từng người hoặc vai trò bằng `/access allow`.",
            " Let people or roles in with `/access allow`.",
        ));
        if feature == Feature::Intelligence {
            text.push_str(call.say(
                "\n`/explain`, `/summarize` cũng dùng AI nên đóng theo.",
                "\n`/explain` and `/summarize` use AI too, so they are closed as well.",
            ));
        }
    }
    text.push_str(still_closed(call, scope, &[feature]));
    if let Scope::Server(server) = scope
        && let Some(closed) = closed_by_owner(call, &policy, server, &[feature])
    {
        text.push_str(&format!("\n{closed}"));
    }
    Ok(Reply::text(text))
}

/// Opening assistance alone does not help while AI is closed.
fn still_closed(call: &Call, scope: Scope, features: &[Feature]) -> &'static str {
    let policy = call.app.policy.get();
    let closed = |feature| policy.mode(scope, feature) == Mode::Whitelist;
    if features.contains(&Feature::Assistance)
        && !closed(Feature::Assistance)
        && closed(Feature::Intelligence)
    {
        call.say(
            "\n⚠️ `intelligence` đang là whitelist nên `/explain`, `/summarize` vẫn chỉ dành cho người được phép.",
            "\n⚠️ `intelligence` is a whitelist, so `/explain` and `/summarize` stay open to allowed people only.",
        )
    } else {
        ""
    }
}

/// For the whole bot. In a server, `access` is only shown to its managers.
async fn mode_everywhere(call: &Call) -> Answer {
    let mode = call
        .text("mode")
        .and_then(Mode::from_name)
        .ok_or_else(|| Failure::Internal("mode without its argument".into()))?;
    let features = call
        .text("feature")
        .and_then(Feature::from_name)
        .map_or_else(|| LEGACY.to_vec(), |feature| vec![feature]);
    let _one_at_a_time = call.app.changing.lock().await;
    for feature in &features {
        call.app.store.set_mode(Scope::Bot, *feature, mode).await?;
    }
    call.app.refresh_policy().await?;
    let names: Vec<String> = features
        .iter()
        .map(|feature| format!("`{}`", feature.name()))
        .collect();
    Ok(Reply::text(format!(
        "{}: **{}**. {}{}",
        names.join(", "),
        mode_name(call, mode),
        call.say(
            "Áp dụng cho toàn bot. Các luật cũ vẫn được giữ.",
            "This holds for the whole bot. Existing rules were kept."
        ),
        still_closed(call, Scope::Bot, &features)
    )))
}

async fn reset(call: &Call) -> Answer {
    let _one_at_a_time = call.app.changing.lock().await;
    let removed = call
        .app
        .store
        .reset_access(Scope::Server(call.server()?.get()))
        .await?;
    call.app.refresh_policy().await?;
    Ok(Reply::text(format!(
        "{} {removed}",
        call.say("Số luật đã xóa:", "Rules removed:")
    )))
}

const LEGACY: [Feature; 3] = [Feature::Speech, Feature::Intelligence, Feature::Assistance];

/// The features of one part, or of both. `/explain` and `/summarize` need AI,
/// so assistance goes with it.
fn part(call: &Call) -> (&'static [Feature], &'static str) {
    match call.text("feature") {
        Some("tts") => (&LEGACY[..1], call.say("giọng nói", "speech")),
        Some("ai") => (&LEGACY[1..], "AI"),
        _ => (&LEGACY, call.say("giọng nói và AI", "speech and AI")),
    }
}

fn legacy(user: u64, features: &'static [Feature]) -> impl Iterator<Item = Rule> {
    features.iter().map(move |feature| Rule {
        scope: Scope::Bot,
        subject: Subject::User(user),
        target: Target::Feature(*feature),
        effect: Effect::Allow,
    })
}

async fn add(call: &Call) -> Answer {
    let user = call.user_arg("user").unwrap_or_default();
    let _one_at_a_time = call.app.changing.lock().await;
    let (features, name) = part(call);
    let mut added = false;
    for rule in legacy(user, features) {
        added |= call.app.store.add_rule(rule).await?;
    }
    call.app.refresh_policy().await?;
    let text = if added {
        call.say("giờ dùng được {}.", "can use {} now.")
    } else {
        call.say("đã có quyền dùng {} từ trước.", "had access to {} already.")
    }
    .replace("{}", name);
    let banned = call
        .app
        .policy
        .get()
        .bans(call.actor.server, user, features)
        .next()
        .is_some();
    let banned = if banned {
        call.say(
            "\n⚠️ Nhưng họ đang bị cấm nên vẫn chưa dùng được. Gỡ bằng `/unbantts` và `/unbanai`.",
            "\n⚠️ But they are banned, so it has no effect yet. Lift it with `/unbantts` and `/unbanai`.",
        )
    } else {
        ""
    };
    Ok(Reply::text(format!("<@{user}> {text}{banned}")))
}

async fn revoke(call: &Call) -> Answer {
    let user = call.user_arg("user").unwrap_or_default();
    let _one_at_a_time = call.app.changing.lock().await;
    let (features, name) = part(call);
    let mut removed = false;
    for rule in legacy(user, features) {
        removed |= call.app.store.remove_rule(rule).await?;
    }
    call.app.refresh_policy().await?;
    let text = if removed {
        call.say("không còn quyền dùng {}.", "cannot use {} any more.")
    } else {
        call.say("vốn không có quyền dùng {}.", "had no access to {}.")
    }
    .replace("{}", name);
    let policy = call.app.policy.get();
    let open = features
        .iter()
        .any(|feature| policy.mode(Scope::Bot, *feature) == Mode::Blacklist);
    let open = if open {
        call.say(
            "\n⚠️ Bot đang mở cho mọi người nên họ vẫn dùng được. Muốn chặn thì dùng `/bantts`, `/banai`.",
            "\n⚠️ The bot is open to everybody, so they can still use it. To stop them, use `/bantts` and `/banai`.",
        )
    } else {
        ""
    };
    Ok(Reply::text(format!("<@{user}> {text}{open}")))
}
