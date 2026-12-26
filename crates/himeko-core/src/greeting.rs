//! Welcome and goodbye texts with placeholders.

/// `{user}` notifies, `{name}` does not.
pub const PLACEHOLDERS: &[&str] = &["user", "name", "server", "count"];

/// The first placeholder that does not exist.
pub fn unknown(template: &str) -> Option<&str> {
    placeholders(template).find(|name| !PLACEHOLDERS.contains(name))
}

fn placeholders(template: &str) -> impl Iterator<Item = &str> {
    template
        .split('{')
        .skip(1)
        .filter_map(|part| part.split_once('}').map(|(name, _)| name))
        .filter(|name| name.bytes().all(|b| b.is_ascii_alphanumeric()))
}

pub struct Facts<'a> {
    pub user: u64,
    pub name: &'a str,
    pub server: &'a str,
    pub count: u64,
}

/// What a name brings along is never expanded or formatted.
pub fn render(template: &str, facts: &Facts<'_>) -> String {
    let mut out = String::with_capacity(template.len() + 32);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.find('}');
        let value = end.and_then(|end| match &rest[1..end] {
            "user" => Some(format!("<@{}>", facts.user)),
            "name" => Some(escape(facts.name)),
            "server" => Some(escape(facts.server)),
            "count" => Some(facts.count.to_string()),
            _ => None,
        });
        match (value, end) {
            (Some(value), Some(end)) => {
                out.push_str(&value);
                rest = &rest[end + 1..];
            }
            _ => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Shows a text as it is, without Markdown, links or mentions.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(
            c,
            '*' | '_'
                | '~'
                | '`'
                | '|'
                | '>'
                | '<'
                | '#'
                | '['
                | ']'
                | '('
                | ')'
                | '\\'
                | '@'
                | ':'
        ) {
            out.push('\\');
        }
        out.push(if c == '\n' { ' ' } else { c });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_filled_once() {
        let facts = Facts {
            user: 7,
            name: "{server} @everyone **x**",
            server: "Nhà",
            count: 12,
        };
        assert_eq!(
            render(
                "Chào {user} ({name}) tới {server}, người thứ {count}! {x} {",
                &facts
            ),
            "Chào <@7> ({server} \\@everyone \\*\\*x\\*\\*) tới Nhà, người thứ 12! {x} {"
        );
    }

    #[test]
    fn mistakes_in_a_template_are_found() {
        assert_eq!(unknown("Chào {user} {nmae}"), Some("nmae"));
        assert_eq!(unknown("{user} {name} {server} {count} { } {:)}"), None);
    }
}
