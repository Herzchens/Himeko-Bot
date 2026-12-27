//! Time zones, random choices and text tools.

use himeko_core::lottery;
use himeko_core::policy::Feature;
use himeko_core::settings::Locale;
use himeko_core::textutil;
use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;

use super::run;
use crate::app::{App, now};
use crate::call::{Answer, Call, Failure, Reply};
use crate::registry::{Choice, Kind, Opt, Spec};

const OPERATIONS: &[Choice] = &[
    ("upper", "CHỮ HOA", "UPPER CASE"),
    ("lower", "chữ thường", "lower case"),
    ("title", "Viết Hoa Đầu Từ", "Title Case"),
    ("clean", "Dọn khoảng trắng", "Clean up spaces"),
    ("base64_encode", "Mã hóa Base64", "Encode Base64"),
    ("base64_decode", "Giải mã Base64", "Decode Base64"),
    ("url_encode", "Mã hóa URL", "Encode for a URL"),
    ("url_decode", "Giải mã URL", "Decode from a URL"),
    ("json_format", "Trình bày JSON", "Format JSON"),
    ("json_minify", "Thu gọn JSON", "Minify JSON"),
    ("markdown_escape", "Vô hiệu Markdown", "Escape Markdown"),
    ("codepoints", "Mã ký tự Unicode", "Unicode code points"),
    ("nfc", "Unicode NFC", "Unicode NFC"),
    ("nfd", "Unicode NFD", "Unicode NFD"),
    ("nfkc", "Unicode NFKC", "Unicode NFKC"),
    ("nfkd", "Unicode NFKD", "Unicode NFKD"),
    ("sha256", "SHA-256", "SHA-256"),
    ("sha512", "SHA-512", "SHA-512"),
];
const TEXT: Opt = Opt::new("text", Kind::Text(4000), "Văn bản", "Text").required();
const ZONES: Opt = Opt::new(
    "zones",
    Kind::Text(300),
    "Ví dụ: Asia/Tokyo, Europe/London",
    "Such as: Asia/Tokyo, Europe/London",
);
const ITEMS: Opt = Opt::new(
    "items",
    Kind::Text(3000),
    "Cách nhau bằng dấu phẩy hoặc |",
    "Separated by commas or |",
)
.required();
const ZONE: Opt = Opt::new(
    "zone",
    Kind::Text(60),
    "Ví dụ: Asia/Ho_Chi_Minh; auto để về mặc định; để trống để xem",
    "Such as Asia/Ho_Chi_Minh; auto for the default; empty to look it up",
)
.suggest(zones);

const fn tool(
    path: &'static str,
    vi: &'static str,
    en: &'static str,
    run: for<'a> fn(&'a Call) -> crate::registry::Running<'a>,
) -> Spec {
    Spec::new(path, Feature::Utilities, vi, en, run)
}

pub const COMMANDS: &[Spec] = &[
    tool(
        "time now",
        "Bây giờ là mấy giờ, ở đây và nơi khác",
        "The time here and elsewhere",
        run!(time_now),
    )
    .options(&[ZONES]),
    tool(
        "time convert",
        "Đổi một thời điểm sang múi giờ khác",
        "Convert a time to other zones",
        run!(time_convert),
    )
    .options(&[
        Opt::new(
            "time",
            Kind::Text(30),
            "Ví dụ: 20:00 hoặc 2026-12-31 20:00",
            "Such as 20:00 or 2026-12-31 20:00",
        )
        .required(),
        Opt::new(
            "zones",
            Kind::Text(300),
            "Sang múi giờ nào",
            "To which zones",
        )
        .required(),
        Opt::new(
            "from",
            Kind::Text(60),
            "Từ múi giờ nào, mặc định của bạn",
            "From which zone, yours by default",
        )
        .suggest(zones),
    ]),
    tool(
        "time zone",
        "Chọn múi giờ của bạn",
        "Choose your time zone",
        run!(time_zone),
    )
    .options(&[ZONE])
    .changes()
    .private(),
    Spec::new(
        "time server",
        Feature::Administration,
        "Chọn múi giờ của máy chủ",
        "Choose the server's time zone",
        run!(time_server),
    )
    .options(&[ZONE])
    .managers()
    .changes()
    .private(),
    tool(
        "random number",
        "Một số ngẫu nhiên",
        "A random number",
        run!(number),
    )
    .options(&[
        Opt::new(
            "from",
            Kind::Integer(-1_000_000_000, 1_000_000_000),
            "Nhỏ nhất, mặc định 1",
            "Lowest, 1 by default",
        ),
        Opt::new(
            "to",
            Kind::Integer(-1_000_000_000, 1_000_000_000),
            "Lớn nhất, mặc định 100",
            "Highest, 100 by default",
        ),
    ]),
    tool(
        "random choice",
        "Chọn hộ; thêm =số để tăng tỉ lệ",
        "Choose something; add =number to weight it",
        run!(choice),
    )
    .options(&[
        ITEMS,
        Opt::new(
            "count",
            Kind::Integer(1, 50),
            "Chọn bao nhiêu mục khác nhau",
            "How many different ones",
        ),
    ]),
    tool(
        "random shuffle",
        "Xáo trộn một danh sách",
        "Shuffle a list",
        run!(shuffle),
    )
    .options(&[ITEMS]),
    tool(
        "random member",
        "Chọn người đang ở kênh thoại của bạn",
        "Choose from your voice channel",
        run!(member),
    )
    .in_server()
    .options(&[Opt::new(
        "count",
        Kind::Integer(1, 50),
        "Bao nhiêu người",
        "How many people",
    )]),
    tool(
        "text count",
        "Đếm từ, ký tự, dòng và byte",
        "Count words, characters, lines and bytes",
        run!(count),
    )
    .options(&[TEXT]),
    tool(
        "text convert",
        "Đổi kiểu chữ, mã hóa, JSON, băm",
        "Case, encodings, JSON, hashes",
        run!(convert),
    )
    .options(&[
        Opt::new("operation", Kind::Text(20), "Thao tác", "Operation")
            .required()
            .choices(OPERATIONS),
        TEXT,
    ]),
    tool(
        "text compare",
        "Hai văn bản có giống nhau không",
        "Whether two texts are the same",
        run!(compare),
    )
    .options(&[
        Opt::new("first", Kind::Text(4000), "Văn bản thứ nhất", "First text").required(),
        Opt::new("second", Kind::Text(4000), "Văn bản thứ hai", "Second text").required(),
    ]),
];

/// Names that contain what was typed.
fn zones(_: &App, typed: &str) -> Vec<String> {
    let typed = typed.replace(' ', "_");
    jiff::tz::db()
        .available()
        .map(|name| name.to_string())
        .filter(|name| name.to_lowercase().contains(&typed))
        .take(25)
        .collect()
}

fn zone(call: &Call, name: &str) -> Result<TimeZone, Failure> {
    crate::time::zone(name).ok_or_else(|| {
        Failure::refuse(format!(
            "{} `{}`. {}",
            call.say("Không có múi giờ", "There is no time zone"),
            name.trim().replace('`', "'"),
            call.say(
                "Viết như `Asia/Tokyo`, `Europe/London` hoặc `UTC+7`.",
                "Write it like `Asia/Tokyo`, `Europe/London` or `UTC+7`."
            )
        ))
    })
}

/// The person's zone, else the server's, else Vietnam.
async fn own_zone(call: &Call) -> Result<String, Failure> {
    let own = call.app.user(call.actor.user).await?.timezone.clone();
    let shared = call.settings().await?.timezone.clone();
    Ok(own.or(shared).unwrap_or_else(|| "Asia/Ho_Chi_Minh".into()))
}

fn list(text: &str) -> Vec<String> {
    crate::call::pieces(text)
}

fn table(call: &Call, at: Timestamp, names: &[String]) -> Result<String, Failure> {
    let mut lines = Vec::new();
    for name in names.iter().take(12) {
        let time = at.to_zoned_datetime(zone(call, name)?);
        lines.push(format!(
            "**{name}**: {}",
            match call.locale {
                Locale::En => time.strftime("%H:%M %a %d/%m/%Y (UTC%:z)").to_string(),
                Locale::Vi => format!(
                    "{} {} {}",
                    time.strftime("%H:%M"),
                    ["CN", "T2", "T3", "T4", "T5", "T6", "T7"]
                        [time.weekday().to_sunday_zero_offset().unsigned_abs() as usize % 7],
                    time.strftime("%d/%m/%Y (UTC%:z)")
                ),
            }
        ));
    }
    Ok(lines.join("\n"))
}

async fn time_now(call: &Call) -> Answer {
    let at = Timestamp::from_second(now()).map_err(|error| Failure::Internal(error.to_string()))?;
    let mut names = vec![own_zone(call).await?];
    names.extend(list(call.text("zones").unwrap_or_default()));
    names.dedup();
    Ok(Reply::text(table(call, at, &names)?))
}

async fn time_convert(call: &Call) -> Answer {
    let from = match call.text("from") {
        Some(from) => from.trim().to_owned(),
        None => own_zone(call).await?,
    };
    let source = zone(call, &from)?;
    let today = Timestamp::from_second(now())
        .map_err(|error| Failure::Internal(error.to_string()))?
        .to_zoned_datetime(source.clone())
        .date();
    let text = call.text("time").unwrap_or_default().trim().to_owned();
    let local = parse(&text, today).ok_or_else(|| {
        Failure::refuse(call.say(
            "Mình không hiểu thời gian đó. Viết như `20:00`, `9pm` hoặc `31/12 20:00`.",
            "I do not understand that time. Write `20:00`, `9pm` or `2026-12-31 20:00`.",
        ))
    })?;
    // Around a change of summer time some local times happen twice or never.
    let ambiguous = source.to_ambiguous_timestamp(local);
    let warn = ambiguous.is_ambiguous();
    let at = ambiguous.compatible().map_err(|_| {
        Failure::refuse(call.say(
            "Thời điểm đó nằm ngoài khoảng mình tính được.",
            "That time is out of range.",
        ))
    })?;
    let mut names = vec![from];
    names.extend(list(call.text("zones").unwrap_or_default()));
    let mut text = table(call, at, &names)?;
    text.push_str(&format!("\n<t:{0}:F> · <t:{0}:R>", at.as_second()));
    if warn {
        text.push_str(call.say(
            "\n-# Giờ địa phương này rơi vào lúc đổi giờ mùa hè nên có thể bị hiểu theo hai cách.",
            "\n-# This local time falls into a change of summer time and can be read in two ways.",
        ));
    }
    Ok(Reply::text(text))
}

fn parse(text: &str, today: jiff::civil::Date) -> Option<DateTime> {
    text.parse()
        .ok()
        .or_else(|| DateTime::strptime("%Y-%m-%d %H:%M", text).ok())
        .or_else(|| DateTime::strptime("%d/%m/%Y %H:%M", text).ok())
        .or_else(|| {
            let (day, time) = text.split_once(' ')?;
            let (day, month) = day.split_once('/')?;
            let day = jiff::civil::Date::new(today.year(), month.parse().ok()?, day.parse().ok()?);
            Some(day.ok()?.to_datetime(clock(time)?))
        })
        .or_else(|| Some(today.to_datetime(clock(text)?)))
}

/// `20:00`, `20h`, `20h30`, `9pm` or `9:30 am`.
fn clock(text: &str) -> Option<jiff::civil::Time> {
    let text = text.trim().to_lowercase();
    let half = |sign| text.strip_suffix(sign).map(str::trim_end);
    let (time, later) = match (half("am"), half("pm")) {
        (Some(time), _) => (time, Some(0)),
        (_, Some(time)) => (time, Some(12)),
        _ => (text.as_str(), None),
    };
    let (hour, minute) = match time.split_once([':', 'h']) {
        Some((hour, minute)) => (hour, minute),
        // A bare number is a time only with "am" or "pm".
        None => (time, later.map(|_| "")?),
    };
    let mut hour: i8 = hour.trim().parse().ok()?;
    let minute = match minute.trim() {
        "" => 0,
        minute => minute.parse().ok()?,
    };
    if let Some(later) = later {
        if !(1..=12).contains(&hour) {
            return None;
        }
        hour = hour % 12 + later;
    }
    jiff::civil::Time::new(hour, minute, 0, 0).ok()
}

async fn time_zone(call: &Call) -> Answer {
    // Only looking must not change anything.
    if let Some(name) = chosen_zone(call)? {
        call.app
            .change_user(call.actor.user, move |user| user.timezone = name)
            .await?;
    }
    Ok(Reply::text(format!(
        "{} **{}**. {}",
        call.say("Múi giờ của bạn:", "Your time zone:"),
        own_zone(call).await?,
        call.say(
            "Đổi: `/time zone zone:Asia/Tokyo`.",
            "Change it: `/time zone zone:Asia/Tokyo`."
        )
    )))
}

async fn time_server(call: &Call) -> Answer {
    let settings = match chosen_zone(call)? {
        Some(name) => {
            call.app
                .change_server(call.server()?.get(), move |settings| {
                    settings.timezone = name
                })
                .await?
        }
        None => call.settings().await?,
    };
    Ok(Reply::text(format!(
        "{} **{}**",
        call.say("Múi giờ của máy chủ:", "The server's time zone:"),
        settings.timezone.as_deref().unwrap_or("Asia/Ho_Chi_Minh")
    )))
}

/// Nothing if none was given, and an inner nothing for the default.
fn chosen_zone(call: &Call) -> Result<Option<Option<String>>, Failure> {
    let name = call
        .text("zone")
        .map(str::trim)
        .filter(|name| !name.is_empty());
    let Some(name) = name else {
        return Ok(None);
    };
    if name.eq_ignore_ascii_case("auto") {
        return Ok(Some(None));
    }
    let zone = zone(call, name)?;
    // `Tokyo` is kept as `Asia/Tokyo`.
    let name = zone.iana_name().unwrap_or(name);
    Ok(Some(Some(name.to_owned())))
}

fn refused(call: &Call, error: &lottery::Refused) -> Failure {
    use lottery::Refused;
    Failure::refuse(match (error, call.locale) {
        (Refused::Empty, Locale::Vi) => "Chưa có gì để chọn.".to_owned(),
        (Refused::TooMany(most), Locale::Vi) => format!("Chỉ chọn được tối đa {most}."),
        (Refused::Reversed, Locale::Vi) => "Số đầu phải nhỏ hơn hoặc bằng số cuối.".to_owned(),
        (Refused::Weight, Locale::Vi) => "Tỉ lệ phải là số nguyên dương.".to_owned(),
        (error, Locale::En) => format!("That is not possible: {error}."),
    })
}

async fn number(call: &Call) -> Answer {
    let (low, high) = (
        call.integer("from").unwrap_or(1),
        call.integer("to").unwrap_or(100),
    );
    let number =
        lottery::number(&mut rand::rng(), low, high).map_err(|error| refused(call, &error))?;
    Ok(Reply::text(format!("🎲 **{number}** ({low} – {high})")))
}

fn plain(text: &str) -> String {
    himeko_core::greeting::escape(text)
}

/// Each item and its weight, if somebody gave any. One without a weight counts
/// once.
fn weights(items: &[String]) -> Option<Vec<(String, u32)>> {
    let weight = |text: &str| {
        let text = text.trim();
        let whole = text.parse().ok();
        whole.or_else(|| text.parse::<f64>().is_ok().then_some(0))
    };
    let mut any = false;
    let read = items
        .iter()
        .map(|item| {
            let given = item
                .rsplit_once('=')
                .and_then(|(name, given)| Some((name.trim().to_owned(), weight(given)?)));
            any |= given.is_some();
            given.unwrap_or_else(|| (item.clone(), 1))
        })
        .collect();
    any.then_some(read)
}

async fn choice(call: &Call) -> Answer {
    let items = list(call.text("items").unwrap_or_default());
    let count = usize::try_from(call.integer("count").unwrap_or(1)).unwrap_or(1);
    let chosen = match weights(&items) {
        Some(items) if count == 1 => vec![
            lottery::weighted(&mut rand::rng(), &items)
                .map_err(|error| refused(call, &error))?
                .clone(),
        ],
        Some(_) => {
            return Err(Failure::refuse(call.say(
                "Khi có tỉ lệ thì mỗi lần chỉ chọn được một mục.",
                "With weights, only one item can be chosen at a time.",
            )));
        }
        None => {
            lottery::draw(&mut rand::rng(), &items, count).map_err(|error| refused(call, &error))?
        }
    };
    Ok(Reply::text(format!(
        "🎲 **{}**",
        chosen
            .iter()
            .map(|item| plain(item))
            .collect::<Vec<_>>()
            .join("**, **")
    )))
}

async fn shuffle(call: &Call) -> Answer {
    let mut items = list(call.text("items").unwrap_or_default());
    if items.is_empty() {
        return Err(Failure::refuse(
            call.say("Danh sách đang trống.", "The list is empty."),
        ));
    }
    lottery::shuffle(&mut rand::rng(), &mut items);
    let lines: Vec<String> = items
        .iter()
        .enumerate()
        .map(|(at, item)| format!("{}\\. {}", at + 1, plain(item)))
        .collect();
    let text = lines.join("\n");
    if text.chars().count() > 2000 {
        let title = call.say("Thứ tự sau khi xáo:", "The new order:");
        let plain: Vec<String> = (1..)
            .zip(&items)
            .map(|(at, item)| format!("{at}. {item}"))
            .collect();
        return Ok(Reply::text(title).file("shuffle.txt", plain.join("\n")));
    }
    Ok(Reply::text(text))
}

async fn member(call: &Call) -> Answer {
    let people = super::voice::companions(call)?;
    let count = usize::try_from(call.integer("count").unwrap_or(1)).unwrap_or(1);
    let chosen =
        lottery::draw(&mut rand::rng(), &people, count).map_err(|error| refused(call, &error))?;
    Ok(Reply::text(format!(
        "🎲 {}",
        chosen
            .iter()
            .map(|user| format!("<@{user}>"))
            .collect::<Vec<_>>()
            .join(", ")
    )))
}

async fn count(call: &Call) -> Answer {
    let counts = textutil::count(call.text("text").unwrap_or_default());
    Ok(Reply::text(format!(
        "{}: **{}**\n{}: **{}**\n{}: **{}**\n{}: **{}**\n{}: **{}**",
        call.say("Từ", "Words"),
        counts.words,
        call.say("Ký tự nhìn thấy", "Visible characters"),
        counts.graphemes,
        call.say("Mã Unicode", "Code points"),
        counts.characters,
        call.say("Dòng", "Lines"),
        counts.lines,
        call.say("Byte UTF-8", "UTF-8 bytes"),
        counts.bytes
    )))
}

async fn convert(call: &Call) -> Answer {
    let result = textutil::convert(
        call.text("operation").unwrap_or_default(),
        call.text("text").unwrap_or_default(),
    );
    match result {
        Some(Ok(text)) if text.contains("```") || text.chars().count() > 1800 => {
            Ok(Reply::text("").file("result.txt", text))
        }
        Some(Ok(text)) => Ok(Reply::text(format!("```\n{text}\n```"))),
        Some(Err(why)) => Err(Failure::refuse(match call.locale {
            Locale::En => format!("This text cannot be converted: {why}."),
            Locale::Vi => match call.text("operation") {
                Some("base64_decode") => "Văn bản này không phải Base64 hợp lệ.".to_owned(),
                Some("url_decode") => "Văn bản này không phải mã URL hợp lệ.".to_owned(),
                _ => format!("Văn bản này không phải JSON hợp lệ (`{why}`)."),
            },
        })),
        None => Err(Failure::refuse(
            call.say("Không có thao tác đó.", "There is no such operation."),
        )),
    }
}

async fn compare(call: &Call) -> Answer {
    let (first, second) = (
        call.text("first").unwrap_or_default(),
        call.text("second").unwrap_or_default(),
    );
    Ok(Reply::text(match textutil::difference(first, second) {
        None => call
            .say("Hai văn bản giống hệt nhau.", "The texts are identical.")
            .to_owned(),
        Some((line, column)) => {
            let same_look = textutil::convert("nfkc", first) == textutil::convert("nfkc", second);
            let note = if same_look {
                call.say(
                    " Nhìn giống nhau nhưng mã Unicode khác nhau.",
                    " They look the same but use different code points.",
                )
            } else {
                ""
            };
            format!(
                "{} {line}, {} {column}.{note}",
                call.say("Khác nhau từ dòng", "They differ from line"),
                call.say("ký tự", "character")
            )
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_as_people_write_them() {
        let today = jiff::civil::date(2026, 12, 26);
        for (text, expected) in [
            ("20:00", "2026-12-26T20:00:00"),
            ("8h", "2026-12-26T08:00:00"),
            ("8h30", "2026-12-26T08:30:00"),
            ("2026-12-31 20:15", "2026-12-31T20:15:00"),
            ("31/12/2026 20:15", "2026-12-31T20:15:00"),
        ] {
            assert_eq!(
                parse(text, today).map(|time| time.to_string()).as_deref(),
                Some(expected),
                "{text}"
            );
        }
        for wrong in ["", "25:00", "tối nay", "12:60", "2026-02-30 10:00"] {
            assert!(parse(wrong, today).is_none(), "{wrong}");
        }
    }

    #[test]
    fn a_weight_may_be_left_out() {
        let read = |items: &[&str]| {
            let items: Vec<String> = items.iter().map(|item| (*item).to_owned()).collect();
            weights(&items).map(|items| {
                items
                    .into_iter()
                    .map(|(name, weight)| format!("{name}*{weight}"))
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(
            read(&["pizza = 3", "bún", "phở=2"]).unwrap(),
            ["pizza*3", "bún*1", "phở*2"]
        );
        assert_eq!(read(&["bún", "a=b"]), None, "nothing is weighted");
        // Refused when it is drawn, because a weight is a whole number.
        assert_eq!(read(&["a=1.5", "b=-1"]).unwrap(), ["a*0", "b*0"]);
    }

    #[test]
    fn lists_have_no_empty_items() {
        assert_eq!(list("a, b;;c\n , d "), ["a", "b", "c", "d"]);
    }
}
