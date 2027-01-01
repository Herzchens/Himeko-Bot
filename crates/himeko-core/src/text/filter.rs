//! Message content to speakable text, in one pass over the source.
//!
//! One pass matters: replacing pattern after pattern lets the output of one
//! rule be taken for the input of the next, which is how `12:30:45` once
//! became `12 30 45` and a link inside a spoiler was read out.

use unicode_properties::{EmojiStatus, UnicodeEmoji};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attachment {
    Image,
    File,
}

impl Attachment {
    pub fn classify(content_type: Option<&str>, filename: &str) -> Self {
        let by_type = content_type.is_some_and(|kind| kind.starts_with("image/"));
        let by_name = filename.rsplit_once('.').is_some_and(|(_, extension)| {
            ["png", "jpg", "jpeg", "gif", "webp", "bmp", "avif", "heic"]
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        });
        if by_type || (content_type.is_none() && by_name) {
            Self::Image
        } else {
            Self::File
        }
    }
}

/// What the gateway knows about a message.
#[derive(Debug, Clone, Default)]
pub struct Source<'a> {
    pub content: &'a str,
    /// Mentioned users with the name to say for each.
    pub users: &'a [(u64, String)],
    pub attachments: &'a [Attachment],
    pub stickers: usize,
}

/// The text to say. Empty when nothing in the message can be read.
pub fn speakable(source: &Source<'_>) -> String {
    let mut out = String::with_capacity(source.content.len());
    scan(source.content, source.users, &mut out);
    let mut text = super::squeeze(&out);
    for extra in [attachments(source.attachments), stickers(source.stickers)]
        .into_iter()
        .flatten()
    {
        let verb = if text.is_empty() {
            "gửi "
        } else {
            " gửi kèm "
        };
        text.push_str(verb);
        text.push_str(extra);
    }
    text
}

fn attachments(list: &[Attachment]) -> Option<&'static str> {
    let images = list.iter().all(|item| *item == Attachment::Image);
    match (list.len(), images) {
        (0, _) => None,
        (1, true) => Some("một ảnh"),
        (_, true) => Some("các ảnh"),
        (1, false) => Some("một tệp đính kèm"),
        (_, false) => Some("các tệp đính kèm"),
    }
}

fn stickers(count: usize) -> Option<&'static str> {
    match count {
        0 => None,
        1 => Some("một nhãn dán"),
        _ => Some("các nhãn dán"),
    }
}

/// A placeholder is a word of its own.
fn say(out: &mut String, phrase: &str) {
    out.push(' ');
    out.push_str(phrase);
    out.push(' ');
}

fn scan(text: &str, users: &[(u64, String)], out: &mut String) {
    let mut rest = text;
    let mut previous = None::<char>;
    while !rest.is_empty() {
        if let Some((used, spoken)) = construct(rest, previous, users) {
            match spoken {
                Spoken::Phrase(phrase) => say(out, phrase),
                Spoken::Name(name) => say(out, &name),
                Spoken::Inner(inner) => scan(inner, users, out),
            }
            rest = &rest[used..];
            previous = Some(' ');
            continue;
        }
        let Some(cluster) = rest.graphemes(true).next() else {
            break;
        };
        if is_emoji(cluster) {
            out.push(' ');
        } else if !is_markup(cluster, rest, previous) {
            out.push_str(cluster);
        }
        previous = cluster.chars().next_back();
        rest = &rest[cluster.len()..];
    }
}

enum Spoken<'a> {
    Phrase(&'static str),
    Name(String),
    Inner(&'a str),
}

/// The Discord construct that starts here and the bytes it takes.
fn construct<'a>(
    rest: &'a str,
    previous: Option<char>,
    users: &[(u64, String)],
) -> Option<(usize, Spoken<'a>)> {
    let first = rest.chars().next()?;
    match first {
        '\\' => {
            let next = rest[1..].chars().next()?;
            next.is_ascii_punctuation()
                .then(|| (1 + next.len_utf8(), Spoken::Inner("")))
        }
        '`' => code(rest).map(|used| (used, Spoken::Phrase("có code"))),
        '|' if rest.starts_with("||") => {
            let end = rest[2..].find("||")?;
            (end > 0).then_some((end + 4, Spoken::Phrase("nội dung ẩn")))
        }
        '<' => angle(rest, users),
        '[' => masked_link(rest),
        ':' => shortcode(rest, previous),
        'h' | 'H' => link(rest, previous).map(|used| (used, Spoken::Phrase("có link"))),
        _ => None,
    }
}

fn code(rest: &str) -> Option<usize> {
    if let Some(body) = rest.strip_prefix("```") {
        // Discord shows an unclosed block as text, but nobody wants it read.
        return Some(body.find("```").map_or(rest.len(), |end| end + 6));
    }
    let ticks = if rest.starts_with("``") { "``" } else { "`" };
    let body = &rest[ticks.len()..];
    let end = body.find(ticks)?;
    // One line break is still code for Discord, an empty line is not.
    (end > 0 && !body[..end].contains("\n\n")).then_some(end + 2 * ticks.len())
}

pub(crate) fn link(rest: &str, previous: Option<char>) -> Option<usize> {
    if previous.is_some_and(char::is_alphanumeric) {
        return None;
    }
    let scheme = ["https://", "http://"].into_iter().find(|scheme| {
        rest.get(..scheme.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(scheme))
    })?;
    let end = rest
        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '|' | '`'))
        .unwrap_or(rest.len());
    let mut url = &rest[..end];
    // Punctuation that closes the sentence is not part of the address.
    while let Some(last) = url.chars().next_back() {
        let closes = matches!(
            last,
            '.' | ',' | '!' | '?' | ';' | ':' | '"' | '\'' | '*' | '_'
        ) || (last == ')' && !url.contains('('));
        if !closes {
            break;
        }
        url = &url[..url.len() - last.len_utf8()];
    }
    (url.len() > scheme.len()).then_some(url.len())
}

fn masked_link(rest: &str) -> Option<(usize, Spoken<'_>)> {
    let close = rest.find("](")?;
    let label = &rest[1..close];
    let target = &rest[close + 2..];
    let address = target.strip_prefix('<').unwrap_or(target);
    if label.is_empty() || label.contains(['[', '\n']) || link(address, None).is_none() {
        return None;
    }
    let end = target.find(')')?;
    Some((close + 2 + end + 1, Spoken::Inner(label)))
}

fn angle<'a>(rest: &'a str, users: &[(u64, String)]) -> Option<(usize, Spoken<'a>)> {
    let end = rest.find('>')?;
    let body = &rest[1..end];
    let used = end + 1;
    let spoken = if let Some(id) = body.strip_prefix("@&") {
        id.parse::<u64>().ok()?;
        Spoken::Phrase("ai đó")
    } else if let Some(id) = body.strip_prefix('@') {
        let id = id.strip_prefix('!').unwrap_or(id).parse::<u64>().ok()?;
        match users.iter().find(|(user, _)| *user == id) {
            Some((_, name)) => match safe_name(name) {
                Some(name) => Spoken::Name(name),
                None => Spoken::Phrase("ai đó"),
            },
            None => Spoken::Phrase("ai đó"),
        }
    } else if body.starts_with("id:") || body.strip_prefix('#').is_some_and(is_id) {
        Spoken::Phrase("kênh nào đó")
    } else if let Some(command) = body.strip_prefix('/') {
        let (name, id) = command.rsplit_once(':')?;
        id.parse::<u64>().ok()?;
        Spoken::Name(name.to_owned())
    } else if body.starts_with("t:") {
        Spoken::Phrase("mốc thời gian")
    } else if link(body, None) == Some(body.len()) {
        Spoken::Phrase("có link")
    } else {
        let (_, name) = custom_emoji(rest)?;
        Spoken::Name(name.replace('_', " "))
    };
    Some((used, spoken))
}

/// `<:name:id>` or `<a:name:id>` at the start: how long it is, and its name.
pub(crate) fn custom_emoji(rest: &str) -> Option<(usize, &str)> {
    custom_emoji_id(rest).map(|(used, name, _)| (used, name))
}

pub(crate) fn custom_emoji_id(rest: &str) -> Option<(usize, &str, u64)> {
    let body = &rest.strip_prefix('<')?[..rest.find('>')? - 1];
    let emoji = body.strip_prefix("a:").or_else(|| body.strip_prefix(':'))?;
    let (name, id) = emoji.split_once(':')?;
    let named = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'~' | b'-'));
    let id = id.parse().ok()?;
    named.then_some((body.len() + 2, name, id))
}

fn is_id(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// `:name:`. Clock times, ratios and Rust paths are not emoji.
fn shortcode(rest: &str, previous: Option<char>) -> Option<(usize, Spoken<'_>)> {
    if previous.is_some_and(|c| c.is_alphanumeric() || c == ':') {
        return None;
    }
    let end = rest[1..].find(':')?;
    let name = &rest[1..=end];
    let after = rest[end + 2..].chars().next();
    if !is_shortcode(name) || after.is_some_and(|c| c.is_alphanumeric() || c == ':') {
        return None;
    }
    Some((end + 2, Spoken::Name(name.replace('_', " "))))
}

fn is_shortcode(name: &str) -> bool {
    (2..=32).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'~' | b'-' | b'+'))
        && name.bytes().any(|b| b.is_ascii_alphabetic())
}

/// Emphasis, quotes and headings are drawn, not spoken.
fn is_markup(cluster: &str, rest: &str, previous: Option<char>) -> bool {
    let line_start = previous.is_none_or(|c| c == '\n');
    match cluster {
        "*" => {
            // `2 * 3` and `2*3` keep their sign.
            let next = rest[1..].chars().next();
            let math = |c: Option<char>| c.is_none_or(|c| c.is_whitespace() || c.is_numeric());
            !(math(previous) && math(next) && previous.is_some() && next.is_some())
        }
        "~" => rest.starts_with("~~") || previous == Some('~'),
        "_" => {
            let next = rest[1..].chars().next();
            let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
            !(word(previous) && word(next))
        }
        ">" => line_start && (rest.starts_with("> ") || rest.starts_with(">>> ")),
        "#" => {
            let hashes = rest.bytes().take_while(|b| *b == b'#').count();
            (line_start || previous == Some('#')) && rest[hashes..].starts_with(' ')
        }
        _ => false,
    }
}

pub(crate) fn is_emoji(cluster: &str) -> bool {
    let mut chars = cluster.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    // Digits, `#` and `*` are emoji only as a keycap.
    if first.is_ascii() {
        return cluster.contains('\u{20e3}');
    }
    let drawn = matches!(
        first.emoji_status(),
        EmojiStatus::EmojiPresentation
            | EmojiStatus::EmojiPresentationAndModifierBase
            | EmojiStatus::EmojiPresentationAndEmojiComponent
            | EmojiStatus::EmojiPresentationAndModifierAndEmojiComponent
    );
    let symbol = first.is_emoji_char() && !first.is_alphanumeric();
    let selected = cluster.contains(['\u{fe0f}', '\u{200d}']);
    drawn
        || (symbol && (selected || !matches!(first, '©' | '®' | '™' | '‼' | '⁉')))
        || matches!(first, '\u{fe0f}' | '\u{200d}' | '\u{20e3}')
}

/// A display name as speech: no markup, no emoji, and not endless.
pub fn safe_name(name: &str) -> Option<String> {
    let kept: String = name
        .graphemes(true)
        .filter(|cluster| !is_emoji(cluster))
        .flat_map(str::chars)
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '\'' | '.' | '-') || is_mark(c) {
                c
            } else {
                ' '
            }
        })
        .collect();
    let short: String = super::squeeze(&kept).graphemes(true).take(40).collect();
    short
        .chars()
        .any(char::is_alphanumeric)
        .then(|| short.trim().to_owned())
}

fn is_mark(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036f}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(content: &str) -> String {
        speakable(&Source {
            content,
            ..Source::default()
        })
    }

    #[test]
    fn times_ratios_and_paths_are_not_emoji() {
        for text in [
            "12:30:45",
            "họp lúc 7:30:00 nhé",
            "std::fmt::Debug",
            "tỉ lệ 1:2:3",
            "a:b:c",
        ] {
            assert_eq!(read(text), text);
        }
    }

    #[test]
    fn emoji_names_are_read_and_unicode_emoji_are_dropped() {
        assert_eq!(read("<:meo_cuoi:123456789012345678> chào"), "meo cuoi chào");
        assert_eq!(read("<a:nhay_mua:123456789012345678>"), "nhay mua");
        assert_eq!(read(":thumbs_up: ok"), "thumbs up ok");
        assert_eq!(read("vui quá 😂👨‍👩‍👧‍👦🇻🇳❤️ nha"), "vui quá nha");
        assert_eq!(read("số 1️⃣ và 2"), "số và 2");
        assert_eq!(read("👍🏽"), "");
    }

    #[test]
    fn plain_symbols_digits_and_scripts_survive() {
        for text in [
            "C# 100% #1",
            "© 2026",
            "giá 5*3 = 15",
            "2 * 3",
            "snake_case",
            "你好〜",
            "(ok)",
            "a > b",
        ] {
            assert_eq!(read(text), text);
        }
    }

    #[test]
    fn links_code_and_spoilers_become_phrases() {
        assert_eq!(
            read("xem https://example.com/a?b=c, hay lắm"),
            "xem có link , hay lắm"
        );
        assert_eq!(read("<https://example.com>"), "có link");
        assert_eq!(read("[tài liệu](https://example.com/x)"), "tài liệu");
        assert_eq!(read("chạy `rm -rf` đi"), "chạy có code đi");
        assert_eq!(read("```rust\nfn main() {}\n```"), "có code");
        assert_eq!(read("```chưa đóng"), "có code");
        assert_eq!(
            read("kết phim là ||anh ấy chết https://x.y||!"),
            "kết phim là nội dung ẩn !"
        );
    }

    #[test]
    fn one_rule_never_reads_what_another_wrote() {
        let users = [(1, "`Hack` <@2> :smile:".to_owned())];
        let text = speakable(&Source {
            content: "chào <@1>",
            users: &users,
            ..Source::default()
        });
        assert_eq!(text, "chào Hack 2 smile");
        assert_eq!(read("`||a||`"), "có code");
        assert_eq!(read("||`a`||"), "nội dung ẩn");
    }

    #[test]
    fn mentions_use_names_or_a_neutral_phrase() {
        let users = [(7, "Mèo 🐱 Béo".to_owned()), (8, "🐱🐱".to_owned())];
        let say = |content| {
            speakable(&Source {
                content,
                users: &users,
                ..Source::default()
            })
        };
        assert_eq!(say("<@7> ơi"), "Mèo Béo ơi");
        assert_eq!(say("<@!7> ơi"), "Mèo Béo ơi");
        assert_eq!(say("<@8>, <@9> và <@&10>"), "ai đó , ai đó và ai đó");
        assert_eq!(say("vào <#11>"), "vào kênh nào đó");
        assert_eq!(say("dùng </join:12>"), "dùng join");
        assert_eq!(say("lúc <t:1700000000:R>"), "lúc mốc thời gian");
    }

    #[test]
    fn markdown_is_not_spoken() {
        assert_eq!(
            read("**đậm** _nghiêng_ ~~bỏ~~ __gạch__"),
            "đậm nghiêng bỏ gạch"
        );
        assert_eq!(read("# Tiêu đề\n> trích\nhết"), "Tiêu đề trích hết");
        assert_eq!(read(r"\*không đậm\*"), "không đậm");
    }

    #[test]
    fn attachments_and_stickers_are_announced() {
        use Attachment::{File, Image};
        let say = |content, attachments: &[Attachment], stickers| {
            speakable(&Source {
                content,
                users: &[],
                attachments,
                stickers,
            })
        };
        assert_eq!(say("", &[Image], 0), "gửi một ảnh");
        assert_eq!(say("đây", &[Image, Image], 0), "đây gửi kèm các ảnh");
        assert_eq!(say("", &[Image, File], 0), "gửi các tệp đính kèm");
        assert_eq!(
            say("", &[File], 1),
            "gửi một tệp đính kèm gửi kèm một nhãn dán"
        );
        assert_eq!(say("😂", &[], 2), "gửi các nhãn dán");
        assert_eq!(Attachment::classify(None, "a.PNG"), Image);
        assert_eq!(Attachment::classify(Some("text/plain"), "a.png"), File);
    }

    #[test]
    fn hostile_input_is_finite_and_does_not_panic() {
        for text in [
            "<", "<@", "||", "||||", "`", "``", ":", "::", "[](", "\\", "[a](b)", "https://",
            "<:a:>", "> ", "*",
        ] {
            read(text);
        }
        assert!(read(&"[".repeat(3000)).len() <= 3000);
        read(&"||a".repeat(1500));
    }
}
