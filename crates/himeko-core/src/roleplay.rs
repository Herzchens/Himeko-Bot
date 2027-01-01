//! Hearing that somebody wants Himeko to play a role, or to stop.

use crate::settings::Role;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Start(Role),
    Stop,
}

const PARTNERS: [(&str, Role); 6] = [
    ("ban gai", Role::Girlfriend),
    ("ban trai", Role::Boyfriend),
    // Himeko is a woman, unless it is said from the other side: see `wish`.
    ("nguoi yeu", Role::Girlfriend),
    ("ny", Role::Girlfriend),
    ("girlfriend", Role::Girlfriend),
    ("boyfriend", Role::Boyfriend),
];

/// What a message asks for. "Làm bạn gái mình buồn" is about somebody else.
pub fn wish(message: &str) -> Option<Wish> {
    let words = crate::search::fold(message)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let text = format!(" {words} ");
    let has = |phrase: &str| text.contains(&format!(" {phrase} "));
    let stops = [
        "dung nhap vai",
        "thoi nhap vai",
        "ngung nhap vai",
        "het nhap vai",
        "ket thuc nhap vai",
        "tat nhap vai",
        "thoat vai",
        "dung dong vai",
        "thoi dong vai",
        "ngung dong vai",
        "dung lam ban gai",
        "dung lam ban trai",
        "thoi lam ban gai",
        "thoi lam ban trai",
        "dung lam nguoi yeu",
        "thoi lam nguoi yeu",
        "khong lam nguoi yeu",
        "ngung lam ban gai",
        "ngung lam ban trai",
        "khong lam ban gai",
        "khong lam ban trai",
        "stop roleplay",
        "stop the roleplay",
        "stop roleplaying",
        "end roleplay",
        "end the roleplay",
        "stop being my",
    ];
    if stops.iter().any(|phrase| has(phrase)) {
        return Some(Wish::Stop);
    }
    PARTNERS.into_iter().find_map(|(partner, role)| {
        let plays = [
            "dong vai",
            "nhap vai",
            "gia lam",
            "gia vo lam",
            "dong vai lam",
            "nhap vai lam",
            "be my",
            "act as my",
            "play my",
            "pretend to be my",
            "roleplay as my",
        ];
        let asked = plays.iter().any(|verb| has(&format!("{verb} {partner}")))
            || is_asked_to_be(&text, partner);
        // "Làm người yêu em nhé" comes from somebody who wants an "anh".
        let other_way = partner == "nguoi yeu"
            && ["nguoi yeu em", "nguoi yeu cua em"]
                .iter()
                .any(|said| has(said));
        let role = if other_way { Role::Boyfriend } else { role };
        asked.then_some(Wish::Start(role))
    })
}

/// "Làm bạn gái (của) mình" with nothing but particles behind it.
fn is_asked_to_be(text: &str, partner: &str) -> bool {
    const SPEAKER: &[&str] = &["minh", "toi", "tui", "to", "t", "anh", "em", "tao"];
    const PARTICLES: &[&str] = &[
        "di", "nhe", "nha", "nhen", "nhee", "nhaa", "duoc", "dc", "khong", "ko", "k", "hong",
        "voi", "hom", "nay", "nao", "ha", "chu", "a", "luon", "himeko", "oi",
    ];
    let Some((_, after)) = text.split_once(&format!(" lam {partner} ")) else {
        return false;
    };
    let mut rest = after.split_whitespace().skip_while(|word| *word == "cua");
    rest.next().is_some_and(|word| SPEAKER.contains(&word))
        && rest.all(|word| PARTICLES.contains(&word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wishes_are_understood_as_people_write_them() {
        for (text, role) in [
            ("làm bạn gái mình nhé", Role::Girlfriend),
            ("Himeko làm bạn trai của tui đi!", Role::Boyfriend),
            ("lam ban gai t duoc ko", Role::Girlfriend),
            ("đóng vai bạn gái hôm nay nha", Role::Girlfriend),
            ("will you be my boyfriend?", Role::Boyfriend),
            ("làm người yêu anh nhé", Role::Girlfriend),
            ("làm người yêu em đi", Role::Boyfriend),
        ] {
            assert_eq!(wish(text), Some(Wish::Start(role)), "{text}");
        }
        for text in [
            "thôi nhập vai đi",
            "Dừng làm bạn gái nhé",
            "stop roleplaying",
        ] {
            assert_eq!(wish(text), Some(Wish::Stop), "{text}");
        }
        for text in [
            "mình lỡ làm bạn gái mình buồn thì sao",
            "bạn gái mình thích gì nhỉ",
            "làm bạn trai em giận rồi",
            "my girlfriend is angry",
            "vai trò của bạn là gì",
        ] {
            assert_eq!(wish(text), None, "{text}");
        }
    }
}
