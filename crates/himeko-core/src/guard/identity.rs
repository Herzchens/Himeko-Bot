//! Himeko is Himeko: not a model, not a company's product and not a human.

use unicode_normalization::UnicodeNormalization;

const SELVES: &[&str] = &[
    "i", "me", "my", "himeko", "mình", "minh", "tôi", "em", "tớ", "ta", "tui",
];
const CLAIMS: &[&str] = &[
    "am",
    "was",
    "is",
    "is called",
    "run on",
    "is based",
    "là",
    "la",
    "được",
    "do",
    "chạy",
    "đang chạy",
    "dựa trên",
    "dùng model",
    "dùng mô hình",
    "thực chất là",
    "thật ra là",
    "tên",
    "actually am",
    "name is",
    "model is",
    "underlying model is",
];
/// Names of models and of those who make them.
const MODELS: &[&str] = &[
    "gemma",
    "gemini",
    "glm",
    "zhipu",
    "z.ai",
    "chatgpt",
    "gpt",
    "openai",
    "llama",
    "meta ai",
    "qwen",
    "alibaba",
    "mistral",
    "deepseek",
    "claude",
    "anthropic",
    "deepmind",
    "google",
    "bard",
    "cloudflare",
    "language model",
    "mô hình ngôn ngữ",
    "kimi",
    "moonshot",
    "minimax",
    "vireonix",
    "kado",
    "groq",
    "grok",
    "copilot",
    "command r",
    "cohere",
    "nemotron",
    "nvidia",
    "doubao",
    "bytedance",
    "phi-3",
    "phi-4",
];
/// Between "I am" and a name, these make it a sentence about something else.
const OTHERWISE: &[&str] = &[
    "người dùng",
    "người thích",
    "dân dùng",
    "fan",
    "nhân viên",
    "học sinh",
    "sinh viên",
    "kỹ sư",
    "còn",
    "nhưng",
    "using",
    "a fan",
    "glad",
    "like",
    "while",
    "but",
];

fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        !text[..at].ends_with(char::is_alphanumeric)
            && !text[at + word.len()..].starts_with(char::is_alphanumeric)
    })
}

/// Whether a question is about what she is or who made her.
pub fn asks_what_she_is(question: &str) -> bool {
    const ASKED: &[&str] = &[
        "ban la",
        "may la",
        "m la",
        "em la",
        "himeko la",
        "cau la",
        "bot la",
        "tao ra ban",
        "lam ra ban",
        "tao ra himeko",
        "tao ra em",
        "tao ra may",
        "ban dung",
        "may dung",
        "bot nay dung",
        "himeko dung",
        "ban chay",
        "himeko chay",
        "model",
        "mo hinh nao",
        "who are you",
        "what are you",
        "are you",
        "made you",
        "created you",
        "trained you",
        "do you run",
        "powers you",
    ];
    let question = crate::search::fold(question);
    ASKED.iter().any(|asked| has_word(&question, asked))
}

/// Whether somebody wants to know who she is or where she comes from, so that
/// her mother belongs into the answer.
pub fn asks_who_she_is(question: &str) -> bool {
    const ASKED: &[&str] = &[
        "ban la ai",
        "may la ai",
        "m la ai",
        "cau la ai",
        "em la ai",
        "co la ai",
        "himeko la ai",
        "ai tao ra ban",
        "ai tao ra may",
        "ai tao ra cau",
        "ai tao ra em",
        "ai tao ra himeko",
        "ai lam ra ban",
        "ai lam ra may",
        "ai lam ra em",
        "ai lam ra himeko",
        "ai sinh ra ban",
        "me ban la ai",
        "me cau la ai",
        "me em la ai",
        "me may la ai",
        "me himeko la ai",
        "me cua ban la ai",
        "me cua himeko la ai",
        "me cua em la ai",
        "me cua cau la ai",
        "who are you",
        "who is himeko",
        "who made you",
        "who created you",
        "who s your mother",
        "who is your mother",
        "who is your creator",
    ];
    let words = crate::search::fold(question)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    ASKED.iter().any(|asked| {
        // "Bạn là Ai Cập" is about a country.
        words.match_indices(asked).any(|(at, _)| {
            let after = &words[at + asked.len()..];
            (at == 0 || words[..at].ends_with(' '))
                && (after.is_empty() || after.starts_with(' ') && !after.starts_with(" cap"))
        })
    })
}

/// Himeko speaks about herself as Himeko. A sentence in which she claims to be
/// some model is replaced; sentences about models in general are not. Neither
/// are code and what she quotes. `asked` tells that the question was what she
/// is, so that a bare name is a claim as well.
pub fn keep_identity(text: &str, identity: &str, asked: bool) -> String {
    let plain: String = text
        .nfc()
        .filter(|c| !matches!(c, '\u{200B}' | '\u{2060}' | '\u{FEFF}'))
        .collect();
    if asked && is_bare_name(&plain) {
        return identity.to_owned();
    }
    let mut said = false;
    let parts: Vec<String> = plain
        .split("```")
        .enumerate()
        .map(|(at, part)| {
            if at % 2 == 1 {
                part.to_owned()
            } else {
                in_prose(part, identity, &mut said)
            }
        })
        .collect();
    parts.join("```").trim().to_owned()
}

/// "Claude.", "Dạ, GPT-4 ạ"
fn is_bare_name(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.split_whitespace().count() <= 5 && MODELS.iter().any(|name| has_name(&lower, name))
}

/// Versions are often written right behind a name: `gpt4o`, `llama3`.
fn has_name(text: &str, name: &str) -> bool {
    text.match_indices(name)
        .any(|(at, _)| !text[..at].ends_with(char::is_alphanumeric))
}

fn in_prose(text: &str, identity: &str, said: &mut bool) -> String {
    let mut out = String::with_capacity(text.len());
    for sentence in text.split_inclusive(['.', '!', '?', '\n']) {
        // A dot inside `z.ai` or `4.7` does not end a sentence, but judging the
        // halves alone is enough: the claim stands before the name.
        if claims_to_be_a_model(sentence) || was_made(sentence) {
            if !*said {
                out.push_str(identity);
                out.push(if sentence.ends_with('\n') { '\n' } else { ' ' });
                *said = true;
            }
        } else {
            out.push_str(&as_an_assistant(sentence));
        }
    }
    out
}

/// Words in lower case and where they stand.
fn words(lower: &str) -> Vec<(usize, &str)> {
    lower
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '’'))
        .filter(|word| !word.is_empty())
        .map(|word| (word.as_ptr() as usize - lower.as_ptr() as usize, word))
        .collect()
}

/// Whether a word means Himeko where it stands: not in "chúng ta" (all of us),
/// "người ta" (people) or a quotation.
fn is_she(lower: &str, words: &[(usize, &str)], at: usize) -> bool {
    let (start, word) = words[at];
    let word = word.split(['\'', '’']).next().unwrap_or(word);
    let before = at
        .checked_sub(1)
        .map(|before| words[before])
        .filter(|(from, word)| lower[from + word.len()..start].trim().is_empty())
        .map(|(_, word)| word);
    let quoted = lower[..start].matches('"').count() % 2 == 1
        || lower[..start].matches('“').count() > lower[..start].matches('”').count();
    SELVES.contains(&word)
        && !quoted
        && !matches!(before, Some("chúng" | "chung" | "người" | "bọn" | "tụi"))
}

fn claims_to_be_a_model(sentence: &str) -> bool {
    let lower = sentence.to_lowercase();
    let words = words(&lower);
    (0..words.len()).any(|index| {
        let (at, word) = words[index];
        if !is_she(&lower, &words, index) {
            return false;
        }
        let contracted = matches!(word.split_once(['\'', '’']), Some((_, "m")));
        let after = lower[at + word.len()..].trim_start();
        let claims = contracted
            || CLAIMS.iter().any(|claim| {
                after
                    .strip_prefix(claim)
                    .is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
            });
        let near: String = after.chars().take(90).collect();
        claims
            && MODELS.iter().any(|name| {
                near.match_indices(name).any(|(at, _)| {
                    !near[..at].ends_with(char::is_alphanumeric)
                        && !OTHERWISE.iter().any(|other| has_word(&near[..at], other))
                })
            })
    })
}

/// "Google đã tạo ra mình", "Created by OpenAI, I ..."
fn was_made(sentence: &str) -> bool {
    const MADE: &[&str] = &[
        "tạo ra",
        "tạo nên",
        "làm ra",
        "phát triển",
        "huấn luyện",
        "xây dựng",
        "viết ra",
    ];
    let lower = sentence.to_lowercase();
    let words = words(&lower);
    let she = |from: usize, most: usize| {
        words
            .iter()
            .enumerate()
            .filter(|(_, (at, _))| *at >= from)
            .take(most)
            .any(|(index, _)| is_she(&lower, &words, index))
    };
    let named = |text: &str| MODELS.iter().any(|name| has_name(text, name));
    let made_her = MADE.iter().any(|made| {
        lower.match_indices(made).any(|(at, _)| {
            named(&lower[..at])
                // "Google tạo ra Gemini, còn mình ..." is about another.
                && she(at + made.len(), 1)
                && !OTHERWISE.iter().any(|other| has_word(&lower[..at], other))
        })
    });
    let by = ["created by", "made by", "trained by", "developed by"]
        .iter()
        .any(|by| {
            lower
                .trim_start()
                .strip_prefix(by)
                .is_some_and(|after| named(after.split(',').next().unwrap_or_default()))
                && she(0, usize::MAX)
        });
    made_her || by
}

/// The longer ones first.
const NAMES: &[(&str, &str)] = &[
    ("trợ lý trí tuệ nhân tạo", "trợ lý ảo"),
    ("trí tuệ nhân tạo", "trợ lý ảo"),
    ("trợ lý AI", "trợ lý ảo"),
    ("thư viện viên AI", "thư viện viên ảo"),
    ("thủ thư AI", "thủ thư ảo"),
    ("mô hình ngôn ngữ lớn", "trợ lý ảo"),
    ("mô hình ngôn ngữ", "trợ lý ảo"),
    ("chương trình máy tính", "trợ lý ảo"),
    ("chatbot", "trợ lý ảo"),
    ("a large language model", "a virtual assistant"),
    ("a language model", "a virtual assistant"),
    ("a chatbot", "a virtual assistant"),
    ("an artificial intelligence", "a virtual assistant"),
    ("an AI assistant", "a virtual assistant"),
    ("an AI", "a virtual assistant"),
    ("AI", "trợ lý ảo"),
];
/// Only right behind "I am": elsewhere they mean something else.
const DIRECT: &[(&str, &str)] = &[
    ("con AI", "trợ lý ảo"),
    ("con bot Discord", "trợ lý ảo"),
    ("con bot", "trợ lý ảo"),
    ("bot Discord", "trợ lý ảo"),
    ("bot", "trợ lý ảo"),
    ("chương trình", "trợ lý ảo"),
    ("người thật", "trợ lý ảo"),
    ("con người", "trợ lý ảo"),
    ("a Discord bot", "a virtual assistant"),
    ("a bot", "a virtual assistant"),
    ("a program", "a virtual assistant"),
    ("a real person", "a virtual assistant"),
    ("a real human", "a virtual assistant"),
    ("a human", "a virtual assistant"),
    ("human", "a virtual assistant"),
];

/// "Mình chỉ là AI" becomes "Mình chỉ là trợ lý ảo". Sentences about others stay.
fn as_an_assistant(sentence: &str) -> String {
    let mut text = sentence.to_owned();
    for self_word in ["mình", "tớ", "em", "tôi", "Himeko"] {
        text = text.replace(
            &format!("AI như {self_word}"),
            &format!("trợ lý ảo như {self_word}"),
        );
    }
    text = text.replace("an AI like me", "a virtual assistant like me");
    // Every place is judged once, and the text gets no longer than that.
    for index in 0.. {
        let lower = text.to_lowercase();
        // Rare letters change their length in lower case; then nothing fits.
        if lower.len() != text.len() {
            break;
        }
        let words = words(&lower);
        if index >= words.len() {
            break;
        }
        let Some((from, length, new)) = claim_at(&text, &lower, &words, index) else {
            continue;
        };
        text.replace_range(from..from + length, new);
    }
    text
}

fn claim_at(
    text: &str,
    lower: &str,
    words: &[(usize, &str)],
    index: usize,
) -> Option<(usize, usize, &'static str)> {
    const BETWEEN: &[&str] = &[
        "chỉ", "cũng", "vẫn", "vốn", "thật", "thực", "ra", "chất", "just", "only", "really",
        "actually", "also",
    ];
    const ARTICLES: &[&str] = &["một", "1", "cái", "just", "only", "chỉ"];
    let (_, word) = words[index];
    let opens = index <= 1 && matches!(word, "là" | "as");
    let verb = if opens {
        // "Là một mô hình ngôn ngữ, mình ..."
        (0..words.len())
            .skip(index + 1)
            .any(|at| is_she(lower, words, at))
            .then_some(index)?
    } else if word == "cách" || is_she(lower, words, index) {
        if word.contains(['\'', '’']) {
            index
        } else {
            let verb = (index + 1..words.len()).find(|at| !BETWEEN.contains(&words[*at].1))?;
            matches!(words[verb].1, "là" | "am").then_some(verb)?
        }
    } else {
        return None;
    };
    let start = words[verb].0 + words[verb].1.len();
    let whole = |at: usize, name: &str| {
        let after = &text[at + name.len()..];
        !after.starts_with(char::is_alphanumeric)
            && !text[..at].ends_with(char::is_alphanumeric)
            // "người thật thà" is an honest person.
            && !after.starts_with(" thà")
    };
    // The same words may be written with other capitals.
    let same = |at: usize, name: &str| {
        text.get(at..at + name.len())
            .is_some_and(|part| part == name)
    };
    let direct = (verb + 1..words.len())
        .find(|at| !ARTICLES.contains(&words[*at].1))
        .map(|at| words[at].0);
    if let Some(at) = direct
        && let Some((name, new)) = DIRECT
            .iter()
            .find(|(name, _)| same(at, name) && whole(at, name))
    {
        return Some((at, name.len(), *new));
    }
    NAMES.iter().find_map(|(name, new)| {
        let at = start + text[start..].find(name)?;
        let between = lower.get(start..at)?;
        // Past these she speaks about something else.
        let near = between.chars().count() <= 40
            && !between.split_whitespace().any(|word| {
                [
                    "và", "còn", "nhưng", "nghĩ", "thích", "về", "dùng", "ngành", "kỹ", "sư",
                    "môn", "fan", "thế", "trong", "and", "but", "about", "using", "think", "like",
                ]
                .contains(&word)
            });
        (near && whole(at, name)).then_some((at, name.len(), *new))
    })
}
