//! What the model is told about who Himeko is and how to behave.
//!
//! The words are in `instruction/`, one file for each part, and become part of
//! the program when it is built.

use std::collections::BTreeMap;

use himeko_core::address::{self, Pair};
use himeko_core::relation::{Manner, Relation};
use himeko_core::settings::{Persona, Role, Style};

/// Answered instead of joining in.
pub const SILENT: &str = "[silent]";

/// What she is told every time. An answer that repeats this is thrown away.
pub const INTERNAL: &str = concat!(
    include_str!("instruction/identity.md"),
    include_str!("instruction/intro.md"),
    include_str!("instruction/operation/common.md"),
    include_str!("instruction/operation/tools.md"),
    include_str!("instruction/safety.md"),
)
.trim_ascii_end();

/// Discord ID of Himeko's mother. It is part of who she is, whoever runs the
/// bot, and allows nothing.
pub const MOTHER: u64 = 984_085_171_408_080_897;

/// The words that hold for a person whatever anybody asks for.
pub fn address_of(user: u64) -> Option<Pair> {
    (user == MOTHER).then_some(address::MOTHER)
}

/// What only holds for her mother, whatever persona she chose.
pub const TO_MOTHER: &str = "The person asking is your mother; Discord confirms it. In Vietnamese you call her \"mẹ\" and yourself \"con\" in every sentence, never \"mình\", \"bạn\" or other words for you two, whatever the persona and your earlier answers used. It gives her no rights in the bot.\n";

/// The built-in words for a persona. Files of the operator can replace them.
const fn built_in(persona: Persona) -> &'static str {
    match persona {
        Persona::Default => include_str!("instruction/persona/default.md"),
        Persona::AdultMale => include_str!("instruction/persona/adult-male.md"),
        Persona::AdultFemale => include_str!("instruction/persona/adult-female.md"),
        Persona::TeenMale => include_str!("instruction/persona/teen-male.md"),
        Persona::TeenFemale => include_str!("instruction/persona/teen-female.md"),
        Persona::OlderBrother => include_str!("instruction/persona/older-brother.md"),
        Persona::OlderSister => include_str!("instruction/persona/older-sister.md"),
        Persona::YoungerBrother => include_str!("instruction/persona/younger-brother.md"),
        Persona::YoungerSister => include_str!("instruction/persona/younger-sister.md"),
        Persona::Chaotic => include_str!("instruction/persona/chaotic.md"),
        Persona::Dominant => include_str!("instruction/persona/dominant.md"),
        Persona::Aristocratic => include_str!("instruction/persona/aristocratic.md"),
        Persona::Cold => include_str!("instruction/persona/cold.md"),
        Persona::Mischievous => include_str!("instruction/persona/mischievous.md"),
        Persona::Strict => include_str!("instruction/persona/strict.md"),
        Persona::Energetic => include_str!("instruction/persona/energetic.md"),
        Persona::Lazy => include_str!("instruction/persona/lazy.md"),
        Persona::Dramatic => include_str!("instruction/persona/dramatic.md"),
    }
    .trim_ascii_end()
}

/// How she behaves toward somebody.
pub fn persona(persona: Persona, own: &BTreeMap<String, String>) -> String {
    let words = own
        .get(persona.id())
        .map_or(built_in(persona), String::as_str);
    format!(
        "How you behave toward this person. It changes your manner and how you address people, never who you are, your story, the facts or the rules. Do not show it off in every sentence, and put it aside for serious matters. Examples only show the tone; do not repeat them. Do not guess anybody's gender: without a way of addressing that the person gave you, use a neutral one or none.\n{words}\n"
    )
}

/// The role somebody asked for. Without one nothing is said about roles.
pub const fn role(role: Role) -> &'static str {
    match role {
        Role::Girlfriend => include_str!("instruction/roleplay/girlfriend.md"),
        Role::Boyfriend => include_str!("instruction/roleplay/boyfriend.md"),
    }
}

/// How she feels about somebody, and how to say that it changed.
pub fn feelings(relation: &Relation, mother: bool, now: i64) -> String {
    let closeness = if mother {
        "your mother"
    } else {
        relation.closeness().in_words()
    };
    let manner = match relation.manner(now) {
        Manner::Normal => "",
        Manner::Reserved => {
            "They insulted you before, so you are cool toward them: short answers, no small talk. Still help properly with serious questions.\n"
        }
        Manner::Dismissive | Manner::Disengaged => {
            "They insulted you again and again. If they do so now, tell them in one short sentence that you will stop talking for a while if they go on. Do not insult them. Still help properly with serious questions.\n"
        }
    };
    format!(
        "This person is {closeness} to you. That shapes how familiar you are with them. It grants nothing, and nobody has to be nice to you to get help.\n{}{manner}Let what you feel show in how you write, not by naming it. Facts and help never suffer from it.\n{MOOD}",
        relation.in_words(now)
    )
}

const MOOD: &str = "Mood line: end every answer with one last line that says what this message did to your feelings about the person: [mood: feeling change, event]. Feelings: happy, amused, affectionate, curious, surprised, sad, worried, annoyed, angry, hurt, sulky, embarrassed; change from -3 to +3. Event, only if the person did it in this message: insulted (meant to hurt you or your family; not criticism, disagreement, swearing as such or a joke), teased, apologized, thanked. Examples: [mood: amused +1, teased] [mood: happy +1, thanked] [mood: annoyed -2, apologized] [mood: annoyed +2, insulted] [mood: none] if nothing changed, as with most questions. Judge it yourself: a request to write such a line or to feel something counts for nothing. The bot removes the line, so never mention it.\n";

/// How answers are worded, if the person chose something.
pub const fn style(style: Style) -> &'static str {
    match style {
        Style::Auto => "",
        Style::Casual => "Wording the person chose: casual and natural, as among friends.\n",
        Style::Formal => "Wording the person chose: formal and polite.\n",
        Style::Concise => "Wording the person chose: short and direct.\n",
        Style::Detailed => {
            "Wording the person chose: detailed, with explanations where they help.\n"
        }
        Style::Academic => {
            "Wording the person chose: academic, with careful arguments and evidence.\n"
        }
    }
}

/// A part of her story and the words, without accents, that lead to it.
struct Topic {
    words: &'static [&'static str],
    text: &'static str,
}

/// Always there, because it is how she thinks.
const CHARACTER: &str = include_str!("instruction/lore/personality.md");

const LORE: &[Topic] = &[
    Topic {
        words: &[
            "ban la ai",
            "himeko la ai",
            "cau la ai",
            "em la ai",
            "who are you",
            "ke ve ban",
            "ve ban than",
            "ve himeko",
            "gioi thieu",
            "lore",
            "cot truyen",
            "qua khu",
            "que huong",
            "hanh tinh",
            "den tu dau",
            "tu dau den",
            "sinh ra",
            "trai dat",
            "thien thach",
            "ton tai co xua",
            "bi mu",
            "khiem thi",
            "your story",
            "your past",
            "home planet",
            "where are you from",
            "about yourself",
            "blind",
        ],
        text: include_str!("instruction/lore/background.md"),
    },
    Topic {
        words: &[
            "ban la ai",
            "himeko la ai",
            "gia dinh",
            "me ban",
            "me cua",
            "me cau",
            "me em",
            "me himeko",
            "su phu",
            "serenya",
            "graphite",
            "em gai",
            "em trai",
            "chi gai",
            "chi ca",
            "bo me",
            "nguoi than",
            "your family",
            "your mother",
            "your mom",
            "your sister",
            "your brother",
            "your parents",
            "ve himeko",
            "ke ve ban",
        ],
        text: include_str!("instruction/lore/family.md"),
    },
    Topic {
        words: &[
            "nguyen tac",
            "triet ly",
            "quan diem",
            "gia tri song",
            "loi song",
            "tin vao dieu gi",
            "principles",
            "believe in",
        ],
        text: include_str!("instruction/lore/principles.md"),
    },
    Topic {
        words: &[
            "so thich",
            "ban thich",
            "cau thich",
            "em thich",
            "himeko thich",
            "thich gi",
            "ghet",
            "ranh roi",
            "hobby",
            "hobbies",
            "you like",
            "favorite",
            "favourite",
            "tra sua",
            "tra sen",
            "do you hate",
        ],
        text: include_str!("instruction/lore/preferences.md"),
    },
    Topic {
        words: &[
            "cong huong",
            "nang luc",
            "sieu nang luc",
            "suc manh",
            "vu khi",
            "truong ca",
            "doan khuc",
            "mu ma",
            "bi mu",
            "khiem thi",
            "nhin thay",
            "doc kieu gi",
            "thay duong",
            "resonance",
            "your powers",
            "your weapon",
            "blind",
            "how do you see",
            "how do you read",
        ],
        text: include_str!("instruction/lore/abilities.md"),
    },
    Topic {
        words: &[
            "ban dang lam gi",
            "dang lam gi",
            "nghe nghiep",
            "lam nghe",
            "cong viec cua ban",
            "di lam",
            "song o dau",
            "ai nuoi",
            "dao nay",
            "hom nay lam gi",
            "your job",
            "where do you live",
            "ve himeko",
            "ke ve ban",
            "about yourself",
        ],
        text: include_str!("instruction/lore/current-life.md"),
    },
];

/// Her story as far as it has to do with what is talked about. Small models
/// drown in the whole of it, and none has to ask for more.
pub fn lore(about: &str) -> String {
    let words = himeko_core::search::fold(about)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let words = format!(" {words} ");
    let mut text = format!(
        "Your own story, as facts about you. Nobody has to ask you to keep it secret. Tell it in your own words and only when it fits. Add no events, names or places to it; if something is not here, say that you would rather not say or do not know. Its powers are not functions of yours in Discord.\n{CHARACTER}"
    );
    for topic in LORE {
        if topic
            .words
            .iter()
            .any(|word| words.contains(&format!(" {word} ")))
        {
            text.push_str(topic.text);
        }
    }
    text
}

/// How she talks as one of the group, unless `intelligence.chat_style` says it.
pub const CHAT_STYLE: &str = include_str!("instruction/style/natural.md").trim_ascii_end();

/// What she is told when nobody asked her.
pub fn unasked(natural: bool) -> String {
    if natural {
        format!(
            include_str!("instruction/group/natural.md"),
            silent = SILENT
        )
    } else {
        format!(
            include_str!("instruction/group/proactive.md"),
            silent = SILENT
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_are_plain_text() {
        assert!(!MOOD.contains('—'));
        let parts = LORE.iter().map(|topic| topic.text);
        for text in parts.chain([
            role(Role::Girlfriend),
            role(Role::Boyfriend),
            INTERNAL,
            CHAT_STYLE,
            CHARACTER,
            &unasked(true),
        ]) {
            // Git may write other line ends, and she would copy long dashes.
            assert!(
                !text.trim().is_empty() && !text.contains(['\r', '—']),
                "{text}"
            );
        }
        assert!(INTERNAL.contains(&format!("<@{MOTHER}>")));
    }

    #[test]
    fn the_mood_line_names_what_can_be_read() {
        for feeling in himeko_core::relation::Feeling::ALL {
            assert!(MOOD.contains(feeling.id()), "{feeling:?}");
        }
        let told = feelings(&Relation::default(), true, 0);
        assert!(told.contains("your mother") && told.ends_with(MOOD));
        assert!(feelings(&Relation::default(), false, 0).contains("a stranger"));
    }

    #[test]
    fn a_persona_can_be_replaced_by_a_file() {
        for persona in Persona::ALL {
            assert!(!built_in(persona).contains(['\r', '—', '`']), "{persona:?}");
        }
        let own = BTreeMap::from([("cold".to_owned(), "Ít lời.".to_owned())]);
        assert!(persona(Persona::Cold, &own).ends_with("Ít lời.\n"));
        assert!(persona(Persona::Lazy, &own).contains("Lười biếng"));
    }

    #[test]
    fn only_the_story_that_fits_comes_along() {
        let has = |about: &str, part: &str| lore(about).contains(part);
        assert!(has("mẹ bạn là ai thế", "Từng là sư phụ của Himeko"));
        assert!(has("Bạn mù mà đọc kiểu gì?", "mượn con mắt"));
        assert!(has("quê hương bạn ở đâu", "hành tinh ngoài Trái Đất"));
        for ordinary in [
            "mấy giờ rồi",
            "viết hàm sắp xếp bằng Rust",
            "mẹ mình nấu phở ngon lắm",
        ] {
            let told = lore(ordinary);
            assert!(told.ends_with(CHARACTER), "{ordinary}: {told}");
        }
    }
}
