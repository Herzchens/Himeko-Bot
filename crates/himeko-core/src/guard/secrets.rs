//! Takes passwords, keys and tokens out of texts.

use base64::Engine as _;
use unicode_normalization::UnicodeNormalization;

pub(super) const REMOVED: &str = "[đã ẩn]";

/// Beginnings of well-known keys, with the shortest length of the whole key.
const KEYS: &[(&str, usize)] = &[
    ("sk-", 20),
    ("sk_live_", 20),
    ("sk_test_", 20),
    ("rk_live_", 20),
    ("gsk_", 20),
    ("ghp_", 20),
    ("gho_", 20),
    ("ghs_", 20),
    ("ghu_", 20),
    ("ghr_", 20),
    ("github_pat_", 20),
    ("glpat-", 20),
    ("glsa_", 20),
    ("xoxa-", 20),
    ("xoxb-", 20),
    ("xoxp-", 20),
    ("xoxr-", 20),
    ("xapp-", 20),
    ("AKIA", 20),
    ("AIza", 35),
    ("cfut_", 20),
    ("cfat_", 20),
    ("hf_", 20),
    ("npm_", 20),
    ("mfa.", 60),
    ("eyJ", 60),
];

/// Takes out secrets, the known ones and what looks like one.
pub fn redact(given: &str, known: &[&str]) -> String {
    // Invisible characters and split accents hide a secret from a reader too.
    let plain: String = given
        .nfc()
        .filter(|c| !matches!(c, '\u{200B}' | '\u{2060}' | '\u{FEFF}'))
        .collect();
    let mut text = plain.clone();
    for secret in known.iter().filter(|secret| secret.len() >= 6) {
        text = text.replace(secret, REMOVED);
    }
    let text = without_private_keys(text);
    let text = without_spoken(&without_passwords(&without_signed(&text)));
    let text = without_cards(&without_tokens(&text));
    if text == plain {
        given.to_owned()
    } else {
        text
    }
}

fn without_private_keys(mut text: String) -> String {
    let mut from = 0;
    while let Some(start) = text[from..].find("-----BEGIN ").map(|at| from + at) {
        let Some(kind) = text[start..].find("PRIVATE KEY").filter(|at| *at < 40) else {
            // A certificate, for example. The key may come after it.
            from = start + "-----BEGIN ".len();
            continue;
        };
        let after = start + kind + "PRIVATE KEY".len();
        let end = text[after..]
            .find("-----END ")
            .and_then(|at| {
                text[after + at + 9..]
                    .find("-----")
                    .map(|more| after + at + 14 + more)
            })
            .unwrap_or(text.len());
        text.replace_range(start..end, REMOVED);
        from = start + REMOVED.len();
    }
    text
}

/// Addresses that hold a password or a signature open something by themselves.
fn without_signed(text: &str) -> String {
    const SIGNED: &[&str] = &[
        "x-amz-signature=",
        "x-goog-signature=",
        "signature=",
        "sig=",
        "hm=",
    ];
    let edge = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>' | '(' | ')');
    let mut out = String::with_capacity(text.len());
    for part in text.split_inclusive(edge) {
        let word = part.trim_end_matches(edge);
        let opens = word.split_once("://").is_some_and(|(_, address)| {
            let host = address.split(['/', '?', '#']).next().unwrap_or(address);
            let password = host
                .rsplit_once('@')
                .is_some_and(|(login, _)| login.contains(':'));
            let query = address.split_once('?').map_or("", |(_, query)| query);
            password
                // Whoever has the address of a webhook can use it.
                || address.contains("/api/") && address.contains("/webhooks/")
                || query.split('&').any(|field| {
                    let field = field.to_ascii_lowercase();
                    SIGNED.iter().any(|name| field.starts_with(name))
                })
        });
        if opens {
            // The name of a setting in front of the address may stay.
            let start = word
                .find("://")
                .and_then(|at| word[..at].rfind('='))
                .map_or(0, |at| at + 1);
            out.push_str(&word[..start]);
            out.push_str(REMOVED);
            out.push_str(&part[word.len()..]);
        } else {
            out.push_str(part);
        }
    }
    out
}

/// Digits or signs that nobody would write inside of a word.
fn is_mixed(value: &str) -> bool {
    value
        .chars()
        .any(|c| c.is_ascii_digit() || "@#$%^&*!".contains(c))
}

/// `password=...` and the like, with the shortest value that counts.
fn without_passwords(text: &str) -> String {
    const NAMES: &[(&str, usize)] = &[
        ("password", 4),
        ("passwd", 4),
        ("pwd", 4),
        ("pass", 4),
        ("mk", 4),
        ("passphrase", 4),
        ("mật khẩu", 4),
        ("mat khau", 4),
        ("secret", 6),
        ("secret_key", 6),
        ("access_key", 6),
        ("private_key", 6),
        ("api_key", 8),
        ("api-key", 8),
        ("api key", 8),
        ("apikey", 8),
        ("token", 16),
    ];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['=', ':']) {
        let (before, after) = rest.split_at(at + 1);
        out.push_str(before);
        rest = after;
        let name = before[..at]
            .trim_end_matches([' ', '"', '\'', '`', '*'])
            .to_lowercase();
        let named = |end: &str| {
            name.strip_suffix(end).is_some_and(|front| {
                // "bypass" and "gmk" are other words.
                end.len() > 4 || !front.ends_with(char::is_alphanumeric)
            })
        };
        let Some((_, shortest)) = NAMES.iter().find(|(end, _)| named(end)) else {
            continue;
        };
        let value = rest.trim_start_matches([' ', '*', '`']);
        let start = rest.len() - value.len();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''));
        let (start, value) = match quote {
            Some(_) => (start + 1, &value[1..]),
            None => (start, value),
        };
        let end = value
            .find(|c: char| match quote {
                Some(quote) => c == quote || c == '\n',
                None => c.is_whitespace() || matches!(c, ',' | ';' | '(' | '`' | '&' | '}'),
            })
            .unwrap_or(value.len());
        let (value, follows) = value.split_at(end);
        // After a colon there is often just a sentence.
        let sentence = before.ends_with(':')
            && quote.is_none()
            && (value.len() < 6 || !value.is_ascii())
            && !is_mixed(value);
        // Code that reads the value from somewhere else.
        let elsewhere =
            value.starts_with("${") || value.contains("environ[") || value.contains("process.env");
        // A call such as `input(` is code, not a value.
        if value.chars().count() < *shortest
            || sentence
            || elsewhere
            || value.starts_with("[đã")
            || follows.starts_with('(')
        {
            continue;
        }
        out.push_str(&rest[..start]);
        out.push_str(REMOVED);
        rest = follows;
    }
    out.push_str(rest);
    out
}

/// What counts as a secret after which words, when somebody just tells it.
#[derive(Clone, Copy, PartialEq)]
enum Told {
    Password,
    Key,
    Code,
}

/// "mật khẩu của mình là ...", "Bearer ...", "me@example.com | ...".
fn without_spoken(text: &str) -> String {
    const NAMES: &[(&[&str], Told)] = &[
        (&["mật", "khẩu"], Told::Password),
        (&["mat", "khau"], Told::Password),
        (&["password"], Told::Password),
        (&["passwd"], Told::Password),
        (&["passphrase"], Told::Password),
        (&["pass"], Told::Password),
        (&["mk"], Told::Password),
        (&["api", "key"], Told::Key),
        (&["apikey"], Told::Key),
        (&["secret"], Told::Key),
        (&["token"], Told::Key),
        (&["otp"], Told::Code),
        (&["cvv"], Told::Code),
    ];
    /// Words between the name and what follows it.
    const NEAR: usize = 6;
    let trim = |word: &str| -> (usize, usize) {
        let edge = |c: char| "\"'`*|()[]{}<>,;:.?".contains(c);
        let start = word.len() - word.trim_start_matches(edge).len();
        let end = word.trim_end_matches(edge).len();
        (start, end.max(start))
    };
    // Where every word starts and ends.
    let mut words: Vec<(usize, usize)> = Vec::new();
    for part in text.split_inclusive(char::is_whitespace) {
        let word = part.trim_end();
        if !word.is_empty() {
            let start = part.as_ptr() as usize - text.as_ptr() as usize;
            words.push((start, start + word.len()));
        }
    }
    let lower: Vec<String> = words
        .iter()
        .map(|(start, end)| text[*start..*end].to_lowercase())
        .collect();
    let bare = |at: usize| -> &str {
        let (start, end) = trim(&lower[at]);
        &lower[at][start..end]
    };
    let fits = |at: usize, told: Told, direct: bool| {
        let (start, end) = trim(&text[words[at].0..words[at].1]);
        let value = &text[words[at].0 + start..words[at].0 + end];
        let digits = value.bytes().filter(u8::is_ascii_digit).count();
        let letters = value.chars().any(char::is_alphabetic);
        match told {
            Told::Password if direct => value.len() >= 8 && letters && digits >= 3,
            Told::Password => value.len() >= 6 && letters && is_mixed(value),
            Told::Key => value.len() >= 16 && digits > 0 && value.is_ascii(),
            Told::Code => (3..=8).contains(&value.len()) && digits == value.len(),
        }
    };
    let is_mail = |word: &str| {
        word.split_once('@').is_some_and(|(name, host)| {
            !name.is_empty() && host.contains('.') && !host.contains(['/', ':'])
        })
    };
    let mut secrets: Vec<(usize, usize)> = Vec::new();
    let mut hide = |at: usize| {
        let (start, end) = trim(&text[words[at].0..words[at].1]);
        secrets.push((words[at].0 + start, words[at].0 + end));
    };
    for at in 0..words.len() {
        let after = at + 1;
        if after >= words.len() {
            break;
        }
        // A header with a key, and a login on a command line.
        if matches!(bare(at), "bearer" | "basic") && fits(after, Told::Key, false) {
            hide(after);
        }
        if matches!(lower[at].as_str(), "-u" | "--user") && lower[after].contains(':') {
            hide(after);
        }
        // A login written as "me@example.com | secret".
        if is_mail(bare(at)) {
            let next = if bare(after).is_empty() {
                after + 1
            } else {
                after
            };
            let parted = next > after || lower[at].ends_with(['|', ':', '/']);
            if parted && next < words.len() && fits(next, Told::Password, false) {
                hide(next);
            }
        }
        let Some((name, told)) = NAMES.iter().find(|(name, _)| {
            name.iter()
                .enumerate()
                .all(|(more, part)| at + more < words.len() && bare(at + more) == *part)
        }) else {
            continue;
        };
        let first = at + name.len();
        for next in first..words.len().min(first + NEAR) {
            let before = &lower[next - 1];
            let direct = next == first;
            let connected =
                matches!(bare(next - 1), "là" | "la" | "is") || before.ends_with([':', '=']);
            if (direct || connected) && fits(next, *told, !connected) {
                hide(next);
                break;
            }
            if before.ends_with(['.', '!', '?']) {
                break;
            }
        }
    }
    secrets.sort_unstable();
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (start, end) in secrets {
        if start >= from && start < end {
            out.push_str(&text[from..start]);
            out.push_str(REMOVED);
            from = end;
        }
    }
    out.push_str(&text[from..]);
    out
}

/// Keys and tokens wherever they stand, also inside of an address.
fn without_tokens(text: &str) -> String {
    let inside = |c: char| c.is_ascii_alphanumeric() || "-_.%+".contains(c);
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(inside) {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.find(|c| !inside(c)).unwrap_or(rest.len());
        let (run, after) = rest.split_at(end);
        // Telegram writes the number of the bot in front.
        let digits = out.strip_suffix(':').map_or(0, |front| {
            front.bytes().rev().take_while(u8::is_ascii_digit).count()
        });
        if run.len() >= 30 && (8..=12).contains(&digits) && !run.contains(['.', '%']) {
            out.truncate(out.len() - digits - 1);
            out.push_str(REMOVED);
        } else if let Some(at) = secret_in(run) {
            out.push_str(&run[..at]);
            out.push_str(REMOVED);
            let end = run.trim_end_matches(['.', '-', '_']).len();
            out.push_str(&run[end.max(at)..]);
        } else if hides_a_secret(run) {
            out.push_str(REMOVED);
        } else {
            out.push_str(run);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Where a secret starts in a word.
fn secret_in(run: &str) -> Option<usize> {
    if run.len() < 20 {
        return None;
    }
    if run.contains('%') {
        let decoded = run.replace("%2E", ".").replace("%2e", ".");
        return (decoded != run && secret_in(&decoded).is_some()).then_some(0);
    }
    for (name, length) in KEYS {
        let found = run.match_indices(name).find(|(at, _)| {
            run.len() - at >= *length && !run[..*at].ends_with(|c: char| c.is_ascii_alphanumeric())
        });
        if let Some((at, _)) = found {
            return Some(at);
        }
    }
    // Discord's tokens have three parts: the bot, the time and the key.
    let parts: Vec<&str> = run.split('.').collect();
    let mut start = 0;
    for window in parts.windows(3) {
        if window[0].len() >= 18 && (5..=8).contains(&window[1].len()) && window[2].len() >= 25 {
            return Some(start);
        }
        start += window[0].len() + 1;
    }
    None
}

/// Base64 is no protection.
fn hides_a_secret(run: &str) -> bool {
    const ANY: base64::engine::GeneralPurpose = base64::engine::GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_allow_trailing_bits(true)
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent),
    );
    run.len() >= 40
        && ANY
            .decode(run)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .is_some_and(|text| {
                text.split_whitespace()
                    .any(|word| secret_in(word).is_some())
            })
}

/// The number of a payment card, written in its four groups.
fn without_cards(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let length = rest
            .bytes()
            .take_while(|b| b.is_ascii_digit() || matches!(b, b' ' | b'-'))
            .count();
        let (run, after) = rest.split_at(length);
        let number = run.trim_end_matches([' ', '-']);
        let groups: Vec<&str> = number.split([' ', '-']).collect();
        let is_card =
            groups.len() >= 4 && groups[..4].iter().all(|group| group.len() == 4) && valid(&groups);
        out.push_str(if is_card { REMOVED } else { number });
        out.push_str(&run[number.len()..]);
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The check digit of payment cards.
fn valid(groups: &[&str]) -> bool {
    let digits = groups[..4].concat();
    let sum: u32 = digits
        .bytes()
        .rev()
        .enumerate()
        .map(|(at, digit)| {
            let digit = u32::from(digit - b'0') * if at % 2 == 1 { 2 } else { 1 };
            digit / 10 + digit % 10
        })
        .sum();
    sum.is_multiple_of(10)
}
