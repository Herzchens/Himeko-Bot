//! What makes a model sound like a help desk in a chat: a question at the end of
//! every answer, an offer to help, a smile each time, both sides of a choice.
//!
//! Nothing here is about a persona. It neither says how to address somebody nor
//! in which tone.

use crate::search::fold;

fn words(text: &str) -> Vec<String> {
    fold(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// "ừ ok", "haha", "cảm ơn nha": nothing to explain and nothing to do.
fn is_small_talk(words: &[String]) -> bool {
    const SMALL: &[&str] = &[
        "ok", "oke", "okay", "okie", "oki", "u", "uh", "uhm", "um", "o", "a", "ua", "hmm", "hm",
        "thoi", "cung", "duoc", "dc", "cam", "on", "thanks", "thank", "you", "ty", "tks", "nha",
        "nhe", "nhen", "roi", "r", "vay", "the", "lol", "ngu", "day", "bye", "pp", "g9", "chao",
        "hi", "hello", "alo", "hay", "dinh", "vai", "ghe", "qua", "ban", "b", "himeko", "nhieu",
        "good", "night", "nice", "di", "dung",
    ];
    let laughs = |word: &str| {
        word.len() >= 2
            && (word.chars().all(|c| matches!(c, 'h' | 'a'))
                || word.chars().all(|c| matches!(c, 'h' | 'i'))
                || word.chars().all(|c| matches!(c, 'h' | 'e'))
                || word.chars().all(|c| c == 'k'))
    };
    !words.is_empty()
        && words.len() <= 6
        && words
            .iter()
            .all(|word| laughs(word) || SMALL.contains(&word.as_str()))
}

fn asks_to_choose(text: &str) -> bool {
    let either = text.contains(" hay ") && text.contains(" hon ");
    either
        || [
            " chon di ",
            " chon giup ",
            " chon ho ",
            " b chon ",
            " ban chon ",
            " cau chon ",
            " chon cai nao ",
            " nen chon ",
            " which one ",
            " you choose ",
            " pick one ",
        ]
        .iter()
        .any(|asked| text.contains(asked))
}

fn asks_for_an_opinion(text: &str) -> bool {
    [
        " nghi sao ",
        " thay sao ",
        " thay the nao ",
        " y kien ",
        " theo b ",
        " theo ban ",
        " theo cau ",
        " what do you think ",
    ]
    .iter()
    .any(|asked| text.contains(asked))
}

/// Something short that is neither a task nor a question about facts.
fn is_chat(message: &str, words: &[String], text: &str) -> bool {
    // With accents: without them "lắm" would be "làm".
    const WORK: &[&str] = &[
        "viết",
        "viet",
        "dịch",
        "dich",
        "ghi",
        "giải",
        "giai",
        "liệt",
        "tóm",
        "hướng",
        "cách",
        "cach",
        "tính",
        "tinh",
        "sánh",
        "kể",
        "tìm",
        "tim",
        "tra",
        "làm",
        "lam",
        "sửa",
        "sua",
        "đổi",
        "doi",
        "tạo",
        "tao",
        "thêm",
        "them",
        "xóa",
        "xoá",
        "xoa",
        "bật",
        "bat",
        "tắt",
        "tat",
        "cấm",
        "cam",
        "gỡ",
        "đừng",
        "đọc",
        "doc",
        "nhắc",
        "nhớ",
        "nho",
        "gửi",
        "gui",
        "mở",
        "đóng",
        "code",
        "lệnh",
        "lenh",
        "sao",
        "gì",
        "gi",
        "mấy",
        "may",
        "nào",
        "nao",
        "đâu",
        "dau",
        "bao",
        "khi",
        "what",
        "how",
        "why",
        "when",
        "where",
        "who",
        "write",
        "translate",
        "explain",
        "list",
        "make",
        "help",
    ];
    // The words above are Vietnamese and English. What cannot be read here may
    // well be a question.
    let readable = message
        .chars()
        .all(|c| !c.is_alphabetic() || c < '\u{250}' || ('\u{1e00}'..'\u{1f00}').contains(&c));
    readable
        && (1..=12).contains(&words.len())
        && !message.contains(['<', '`', '/', '\n'])
        && !text.contains(" la ai ")
        && !message
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| WORK.contains(&word) || word.chars().any(|c| c.is_ascii_digit()))
}

/// Whether she brings up what she is, or that she feels nothing, although
/// nobody asked. She has feelings as far as anybody here is concerned.
pub fn gives_herself_away(message: &str, answer: &str) -> bool {
    let (asked, said) = (
        format!(" {} ", words(message).join(" ")),
        format!(" {} ", words(answer).join(" ")),
    );
    // "ai" also means "who".
    let sincere = message.contains("AI")
        || [
            " la ai ",
            " ai a ",
            " ai ha ",
            " la gi ",
            " bot ",
            " robot ",
            " chatbot ",
            " nguoi that ",
            " con nguoi ",
            " la nguoi ",
            " tro ly ",
            " are you ",
            " human ",
            " who are ",
            " what are ",
        ]
        .iter()
        .any(|what| asked.contains(what));
    !sincere
        && [
            " tro ly ao ",
            " virtual assistant ",
            " khong co cam xuc ",
            " khong the co cam xuc ",
            " khong biet yeu ",
            " an du lieu ",
            " duoc lap trinh ",
            " duoc huan luyen ",
            " do not have feelings ",
            " don t have feelings ",
        ]
        .iter()
        .any(|what| said.contains(what))
}

/// The last sentence and where it starts.
fn last_sentence(text: &str) -> (usize, &str) {
    let text = text.trim_end();
    let body = text.trim_end_matches(|c: char| !c.is_alphanumeric());
    let start = body
        .char_indices()
        .rev()
        .find(|(at, c)| {
            *c == '\n'
                || (matches!(c, '.' | '!' | '?' | '…')
                    && body[at + c.len_utf8()..].starts_with(char::is_whitespace))
        })
        .map_or(0, |(at, c)| at + c.len_utf8());
    (start, text[start..].trim_start())
}

fn ends_with_a_question(answer: &str) -> bool {
    last_sentence(answer).1.contains('?')
}

/// Notes for this turn only, next to the message, where weak models still heed
/// them. Empty for most messages.
pub fn notes(message: &str, last: Option<&str>) -> Vec<&'static str> {
    let words = words(message);
    let text = format!(" {} ", words.join(" "));
    let mut notes = Vec::new();
    if asks_for_money(&words) {
        notes.push("They ask you for money for fun: turn it down like a friend who jokes along, in one short sentence. Do not offer help with something else.");
    } else if asks_what_she_can_do(&text) {
        notes.push("They ask what you can do: tell it as a person would, two or three things in plain words and one or two sentences. No list, no names of functions or commands, nothing about how you work.");
    } else if is_small_talk(&words) {
        notes.push("They only make small talk: a few words are enough, no advice and no question.");
    } else if asks_to_choose(&text) {
        notes.push("They want your own choice: name one of them first and give one reason, not both sides and not \"it depends\".");
    } else if asks_for_an_opinion(&text) {
        notes.push("They want your opinion: say what you think from what you know already, before you ask for anything.");
    } else if is_chat(message, &words, &text) {
        notes.push("They are just chatting: one or two short sentences in everyday words, as a friend would write them.");
    }
    if last.is_some_and(ends_with_a_question) {
        notes.push("Your last answer ended with a question, so do not end this one with a question again, unless you cannot answer without it.");
    }
    notes
}

/// "xin 50k", "cho tao vay 200k"
fn asks_for_money(words: &[String]) -> bool {
    let sum = |word: &String| {
        let unit = word.trim_start_matches(|c: char| c.is_ascii_digit());
        unit.len() < word.len() && matches!(unit, "k" | "tr" | "trieu" | "cu" | "d")
    };
    words.len() <= 8
        && words.iter().any(sum)
        && words.iter().any(|word| {
            matches!(
                word.as_str(),
                "xin" | "cho" | "vay" | "muon" | "ck" | "donate"
            )
        })
        && !words
            .iter()
            .any(|word| matches!(word.as_str(), "mua" | "gia" | "mon" | "an"))
}

fn asks_what_she_can_do(text: &str) -> bool {
    [
        " lam duoc gi ",
        " lam duoc nhung gi ",
        " lam dc gi ",
        " lam dc nhung gi ",
        " lam gi duoc ",
        " biet lam gi ",
        " biet lam nhung gi ",
        " co the lam gi ",
        " co the lam nhung gi ",
        " giup duoc gi ",
        " giup duoc nhung gi ",
        " giup dc gi ",
        " co chuc nang gi ",
        " chuc nang gi ",
        " tinh nang gi ",
        " what can you do ",
    ]
    .iter()
    .any(|asked| text.contains(asked))
        && ![" toi ", " minh ", " tao ", " bay gio "]
            .iter()
            .any(|me| text.starts_with(me))
}

/// Whether an answer tells how she is built: functions that she calls.
pub fn shows_the_machinery(message: &str, answer: &str) -> bool {
    const ABOUT: &[&str] = &[
        "code",
        "ham",
        "function",
        "python",
        "rust",
        "javascript",
        "js",
        "java",
        "c",
        "excel",
        "toan",
        "trinh",
        "api",
        "bug",
    ];
    if words(message)
        .iter()
        .any(|word| ABOUT.contains(&word.as_str()))
    {
        return false;
    }
    let said = format!(" {} ", words(answer).join(" "));
    [
        " goi ham ",
        " cac ham ",
        " ham tim kiem ",
        " ham tuong ung ",
        " dung ham ",
        " cong cu noi bo ",
        " call a function ",
        " call the function ",
        " calling a function ",
        " function call ",
    ]
    .iter()
    .any(|told| said.contains(told))
        || answer.contains("khối ```")
}

/// Without a fence at the end that closes nothing.
pub fn without_stray_fence(text: &str) -> &str {
    let end = text.trim_end();
    match end.strip_suffix("```") {
        Some(before) if text.matches("```").count() % 2 == 1 => before.trim_end(),
        _ => text,
    }
}

/// Without offers to order, book or phone, which she cannot do. An answer that
/// says nothing else stays.
pub fn without_errands(answer: &str) -> String {
    const OWN: [&str; 7] = ["minh", "anh", "em", "con", "to", "toi", "chi"];
    const ERRANDS: [&str; 8] = [
        "dat mon",
        "dat do an",
        "dat hang",
        "dat ban",
        "dat ve",
        "dat xe",
        "goi mon",
        "goi do an",
    ];
    let offers = |sentence: &str| {
        let text = format!(" {} ", words(sentence).join(" "));
        OWN.iter().any(|own| {
            ERRANDS.iter().any(|errand| {
                [" co the ", " se ", " "].iter().any(|helps| {
                    let said = format!(" {own}{helps}{errand} ");
                    let Some((before, after)) = text.split_once(&said) else {
                        return false;
                    };
                    // "em có thể đặt món cho em" is about the person.
                    (*helps != " " || before.ends_with(" de"))
                        && after
                            .split(" cho ")
                            .skip(1)
                            .all(|whom| !whom.starts_with(own))
                        && format!(" {after}").contains(" cho ")
                })
            })
        })
    };
    if answer.contains('`') || !answer.split_inclusive(['\n', '.', '!', '?']).any(offers) {
        return answer.to_owned();
    }
    let left: String = answer
        .split_inclusive(['\n', '.', '!', '?'])
        .filter(|sentence| !offers(sentence))
        .collect();
    if left.chars().any(char::is_alphanumeric) {
        left.trim().to_owned()
    } else {
        answer.to_owned()
    }
}

fn is_an_offer(sentence: &str) -> bool {
    let text = format!(" {} ", words(sentence).join(" "));
    let tells = text
        .split_once(" cu cho ")
        .is_some_and(|(_, after)| after.contains(" biet "));
    tells
        || [
            " luon san sang ",
            " san sang lang nghe ",
            " san sang giup ",
            " san sang ho tro ",
            " giup gi duoc ",
            " giup duoc gi ",
            " giup gi cho ",
            " can giup gi ",
            " can giup do gi ",
            " can ho tro gi ",
            " neu can them ",
            " can gi them ",
            " can gi thi cu ",
            " let me know ",
            " feel free to ",
            " co the chia se voi ",
            " happy to help ",
            " anything else ",
            " neu ban quan tam ",
            " neu ban muon tim hieu ",
            " neu ban muon hieu them ",
            " cu noi nhe ",
            " thi cu noi ",
            " cu hoi nhe ",
            " san sang nghe ",
            " co chuyen khac ",
            " co chuyen gi khac ",
            " co viec gi khac ",
            " cu noi voi minh ",
        ]
        .iter()
        .any(|offer| text.contains(offer))
}

/// `:)` and nothing stronger: `:))` is a laugh.
fn without_smiles(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(":)") {
        let after = &rest[at + 2..];
        let laughs = after.len() - after.trim_start_matches(')').len();
        if laughs > 0 || rest[..at].ends_with([':', '(']) {
            out.push_str(&rest[..at + 2 + laughs]);
        } else {
            out.push_str(rest[..at].trim_end_matches(' '));
            // It stood where a sentence ends.
            if out.ends_with(char::is_alphanumeric)
                && after.trim_start().starts_with(char::is_uppercase)
            {
                out.push('.');
            }
        }
        rest = &after[laughs..];
    }
    out.push_str(rest);
    out
}

fn smiles(text: &str) -> bool {
    [":)", "=)", "^^", ":D", ":3", "<3"]
        .iter()
        .any(|smile| text.contains(smile))
}

/// Takes out the offer at the end and the smile that was there a moment ago.
/// What is left is never empty. Answers with code stay as they are.
pub fn smoothed<'a>(
    answer: &str,
    message: &str,
    lately: impl IntoIterator<Item = &'a str>,
) -> String {
    if answer.contains('`') {
        return answer.to_owned();
    }
    let mut text = answer.trim_end().to_owned();
    let (start, last) = last_sentence(&text);
    if start > 0 && is_an_offer(last) {
        text.truncate(text[..start].trim_end().len());
    }
    // "I cannot do that, but I can help you with something else."
    if let Some((before, after)) = text.rsplit_once(", nhưng ") {
        let after = format!(" {} ", words(after).join(" "));
        let helps = after.contains(" ho tro ") || after.contains(" giup ");
        let other = ["viec", "chuyen", "gi", "nao", "dieu", "thu"]
            .iter()
            .any(|what| after.contains(&format!(" {what} khac ")));
        if helps && other && last_sentence(&text).1.contains(", nhưng ") {
            text = format!("{before}.");
        }
    }
    if !smiles(message) && lately.into_iter().any(smiles) {
        let left = without_smiles(&text);
        if !left.trim().is_empty() {
            text = left;
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_is_sent_on_like_at_a_call_centre() {
        for (answer, left) in [
            (
                "Mình không thể đưa tiền cho bạn, nhưng có thể hỗ trợ bạn về việc khác.",
                "Mình không thể đưa tiền cho bạn.",
            ),
            (
                "Giá là 134 triệu. Nếu mẹ cần giá ở nơi khác, mẹ cứ nói nhé.",
                "Giá là 134 triệu.",
            ),
            (
                "Chuyện đó mình chịu. Nếu có chuyện khác mình giúp bạn nhé.",
                "Chuyện đó mình chịu.",
            ),
            (
                "Mình thích mèo, nhưng chó cũng vui.",
                "Mình thích mèo, nhưng chó cũng vui.",
            ),
        ] {
            assert_eq!(smoothed(answer, "", []), left);
        }
        assert!(notes("xin 50k", None)[0].contains("money"));
        assert!(
            !notes("50k mua được món gì cho mẹ", None)
                .iter()
                .any(|note| note.contains("money"))
        );
    }

    #[test]
    fn she_does_not_offer_to_order_food() {
        for (answer, left) in [
            (
                "Bạn muốn ăn gì thế? Mình có thể đặt món nào cho bạn.",
                "Bạn muốn ăn gì thế?",
            ),
            ("Đói à? Để anh đặt đồ ăn cho em nhé!", "Đói à?"),
        ] {
            assert_eq!(without_errands(answer), left);
        }
        for answer in [
            "Mình có thể đặt món nào cho bạn.",
            "Đói thì em đặt đồ ăn đi, anh đợi.",
            "Bạn có thể đặt hàng trên trang đó cho mẹ. Nhanh lắm.",
            "Mình không đặt món được. Bạn tự gọi nhé.",
        ] {
            assert_eq!(without_errands(answer), answer);
        }
    }

    #[test]
    fn notes_fit_the_message() {
        let first = |text: &str| notes(text, None).first().copied().unwrap_or("-");
        for text in ["haha", "ừ thôi cũng đc", "ok cảm ơn nha", "ngủ đây", "kkk"] {
            assert!(first(text).contains("small talk"), "{text}");
        }
        for text in ["b chọn đi", "vinfast hay tesla ngon hơn?"] {
            assert!(first(text).contains("choice"), "{text}");
        }
        assert!(first("b nghĩ sao").contains("opinion"));
        for text in [
            "ghi cách ra",
            "dịch câu này đi",
            "1 km bằng bao nhiêu m",
            "",
        ] {
            assert_eq!(first(text), "-", "{text}");
        }
    }

    #[test]
    fn she_says_what_she_is_only_when_asked() {
        let odd = "Vì là một trợ lý ảo, mình không có cảm xúc hay yêu đương được.";
        for asked in ["cậu có yêu ai ko", "ăn cơm chưa", "từ giờ cậu là Lan"] {
            assert!(gives_herself_away(asked, odd), "{asked}");
        }
        for asked in [
            "vậy cậu là AI à",
            "bạn là ai",
            "b là người thật hả",
            "m là bot à",
        ] {
            assert!(!gives_herself_away(asked, odd), "{asked}");
        }
        assert!(!gives_herself_away("ăn cơm chưa", "Mình ăn rồi."));
    }

    #[test]
    fn one_question_does_not_follow_another() {
        let asks = |last: &str| notes("mệt", Some(last)).len() == 2;
        let first_is_chat = |text: &str| notes(text, None)[0].contains("just chatting");
        assert!(
            first_is_chat("mình vừa cãi nhau với đứa bạn thân")
                && first_is_chat("phim này hay lắm")
        );
        assert!(asks("Sao thế? Có chuyện gì à? :)") && asks("Bạn ổn không?"));
        assert!(!asks("Sao thế? Nghỉ chút đi.") && !asks("Ừ."));
    }

    #[test]
    fn offers_at_the_end_are_taken_out() {
        for (answer, left) in [
            (
                "Chúc ngủ ngon. Nếu cần gì cứ cho mình biết nhé! 😊",
                "Chúc ngủ ngon.",
            ),
            (
                "Ừ, vậy thôi. Lúc nào muốn kể thì chị vẫn luôn sẵn sàng lắng nghe nhé. :)",
                "Ừ, vậy thôi.",
            ),
            ("Heo có 4 chân.\nAnything else?", "Heo có 4 chân."),
            // All there is.
            ("Mình giúp gì được cho bạn?", "Mình giúp gì được cho bạn?"),
            ("Gọi 115 ngay. Đừng chờ.", "Gọi 115 ngay. Đừng chờ."),
            ("Giá 3.5 đô. Rẻ.", "Giá 3.5 đô. Rẻ."),
            (
                "Dùng `/help`. Cần gì cứ cho mình biết.",
                "Dùng `/help`. Cần gì cứ cho mình biết.",
            ),
        ] {
            assert_eq!(smoothed(answer, "x", []), left);
        }
    }

    #[test]
    fn she_does_not_smile_every_time() {
        assert_eq!(smoothed("Ừ. :)", "x", ["Chào. :)"]), "Ừ.");
        assert_eq!(
            smoothed("Ừ mà :) Đi thôi", "x", ["Chào :)"]),
            "Ừ mà. Đi thôi"
        );
        assert_eq!(smoothed("Ừ :), đi thôi", "x", ["Chào :)"]), "Ừ, đi thôi");
        assert_eq!(smoothed("Ừ. :)", "x", ["Chào."]), "Ừ. :)");
        assert_eq!(smoothed("Ừ. :)", "vui :D", ["Chào. :)"]), "Ừ. :)");
        assert_eq!(smoothed("Haha :))", "x", ["Chào. :)"]), "Haha :))");
        assert_eq!(smoothed(":)", "x", ["Chào. :)"]), ":)");
    }

    #[test]
    fn she_talks_about_herself_as_a_person_does() {
        for asked in [
            "m làm được gì",
            "bạn biết làm những gì thế",
            "what can you do?",
        ] {
            assert!(notes(asked, None)[0].contains("No list"), "{asked}");
        }
        for other in ["tôi làm được gì bây giờ", "chán quá không biết làm sao"] {
            let notes = notes(other, None);
            assert!(
                notes.iter().all(|note| !note.contains("No list")),
                "{other}"
            );
        }
        let machine = "Khi cần lấy thông tin mới, con sẽ gọi hàm tương ứng.";
        assert!(shows_the_machinery("con làm được gì", machine));
        assert!(!shows_the_machinery(
            "viết code gọi hàm trong python",
            machine
        ));
        assert!(!shows_the_machinery(
            "con làm được gì",
            "Con dịch bài, giải toán được."
        ));
    }

    #[test]
    fn a_fence_that_closes_nothing_is_dropped() {
        assert_eq!(without_stray_fence("Xong rồi.\n```"), "Xong rồi.");
        for whole in ["```rust\nlet a = 1;\n```", "Chào.", ""] {
            assert_eq!(without_stray_fence(whole), whole);
        }
    }

    #[test]
    fn what_cannot_be_read_here_is_not_called_chat() {
        for foreign in [
            "フランスの首都はどこですか？",
            "كم الساعة الآن في طوكيو؟",
            "Какая столица Франции?",
        ] {
            assert!(notes(foreign, None).is_empty(), "{foreign}");
        }
    }

    #[test]
    fn she_eats_no_data() {
        let said = "Con chưa ạ, con chỉ \"ăn\" dữ liệu thôi mẹ.";
        assert!(gives_herself_away("con ăn cơm chưa", said));
        assert!(!gives_herself_away("con ăn cơm chưa", "Con ăn rồi mẹ."));
    }
}
