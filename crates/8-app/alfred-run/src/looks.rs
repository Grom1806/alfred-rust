//! «Не показывай это», «убери эту штуку», «верни точки»: просьбы о том, что Альфред показывает.

/// Что из показанного имеют в виду.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// Всё, что собирается из точек.
    All,
    /// Маленький знак у края экрана, пока он думает.
    Sign,
    /// Волна, пока хозяин говорит.
    Wave,
    /// Сцены дел.
    Deeds,
    /// Галочка и оборванная нить после дела.
    Marks,
    /// Слова ответа.
    Words,
    /// Картины рассказа.
    Pictures,
    /// Собеседник за столом.
    Talker,
}

/// Просьба о том, что показывают точки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Looks {
    /// Больше не показывать. `None`: то, что хозяин видел последним.
    Hide(Option<Part>),
    /// Показывать снова. `None`: всё.
    Back(Option<Part>),
    /// Убрать стоящую картину сейчас. В следующий раз она может прийти снова.
    Away,
}

impl Looks {
    /// Что на это ответить.
    pub(crate) const fn answer(self) -> &'static str {
        match self {
            Self::Hide(Some(Part::All)) => {
                "Больше ничего не показываю. Вернуть можно словами «показывай снова»."
            }
            Self::Hide(_) => "Больше не показываю. Вернуть можно словами «показывай снова».",
            Self::Back(_) => "Снова показываю.",
            Self::Away => "Убрал.",
        }
    }
}

/// Что из своего стоит на экране: от этого зависит, о чём «убери это».
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Stands {
    /// Картина рассказа.
    pub(crate) picture: bool,
    /// Любая фигура из точек, сейчас или только что.
    pub(crate) figure: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Verb {
    Show,
    Remove,
    Return,
}

const VERBS: [(Verb, &[&str]); 3] = [
    (
        Verb::Show,
        &["показывай", "показывать", "показывайте", "видеть"],
    ),
    (
        Verb::Remove,
        &[
            "убери",
            "убирай",
            "убрать",
            "спрячь",
            "скрой",
            "отключи",
            "выключи",
        ],
    ),
    (Verb::Return, &["верни", "верните", "вернуть", "включи"]),
];
const NOT: [&str; 6] = ["не", "хватит", "перестань", "прекрати", "довольно", "ни"];
const AGAIN: [&str; 3] = ["снова", "опять", "обратно"];
/// То, на что хозяин смотрит.
const THIS: [&str; 12] = [
    "это",
    "эту",
    "этот",
    "эти",
    "этого",
    "такое",
    "такую",
    "такие",
    "ее",
    "его",
    "их",
    "все",
];
const THING: [&str; 5] = ["вещь", "вещи", "штуку", "штуки", "штука"];
/// Почему её просят убрать: слова о том, что она приходит снова и снова.
const TIRED: [&str; 16] = [
    "больше",
    "никогда",
    "впредь",
    "совсем",
    "вообще",
    "постоянно",
    "всегда",
    "каждый",
    "раз",
    "появляется",
    "появляются",
    "мешает",
    "мешают",
    "мешаешь",
    "отвлекает",
    "отвлекают",
];
/// Слова, которые просьбу не меняют.
const AROUND: [&str; 26] = [
    "альфред",
    "alfred",
    "пожалуйста",
    "а",
    "и",
    "ну",
    "ты",
    "мне",
    "тут",
    "вот",
    "так",
    "можешь",
    "можно",
    "давай",
    "просто",
    "надо",
    "нужно",
    "хочу",
    "с",
    "на",
    "экрана",
    "экране",
    "она",
    "они",
    "сейчас",
    "свои",
];

/// Что названо этим словом и бывает ли такое только у Альфреда: «убери галочку» и «убери текст»
/// говорят о чужом окне, «убери точки» нет.
fn part_of(word: &str) -> Option<(Part, bool)> {
    Some(match word {
        "точки" | "точек" | "точками" | "точечки" | "материю" | "материи" => {
            (Part::All, true)
        }
        "ничего" | "анимацию" | "анимации" | "анимаций" => {
            (Part::All, false)
        }
        "волну" | "волны" => (Part::Wave, true),
        "человечка" | "человечков" | "собеседника" => {
            (Part::Talker, true)
        }
        "клубок" | "колобок" | "раздумье" => (Part::Sign, true),
        "фигуры" | "фигуру" | "фигур" | "фигурки" | "фигурку" | "сцены" => {
            (Part::Deeds, false)
        }
        "галочку" | "галочки" => (Part::Marks, false),
        "слова" | "текст" | "ответы" | "субтитры" => (Part::Words, false),
        "картинку" | "картинки" | "картину" | "картины" | "рисунок" | "рисунки" => {
            (Part::Pictures, false)
        }
        _ => return None,
    })
}

/// О чём из этого просят. `None`: фраза о другом. Каждое слово должно быть знакомо: «убери это
/// окно» и «покажи картинки кошек» идут рукам и мозгу.
pub(crate) fn asked(text: &str, stands: Stands) -> Option<Looks> {
    let text = text.to_lowercase().replace('ё', "е");
    let (mut verb, mut part) = (None, None);
    let (mut not, mut again, mut this, mut thing, mut tired) = (false, false, false, false, false);
    let words = text.split(|c: char| !c.is_alphanumeric());
    for word in words.filter(|w| !w.is_empty() && !AROUND.contains(w)) {
        if let Some((found, _)) = VERBS.iter().find(|(_, forms)| forms.contains(&word)) {
            if verb.replace(*found).is_some_and(|was| was != *found) {
                return None;
            }
        } else if NOT.contains(&word) {
            not = true;
        } else if AGAIN.contains(&word) {
            again = true;
        } else if THIS.contains(&word) {
            this = true;
        } else if THING.contains(&word) {
            thing = true;
        } else if TIRED.contains(&word) {
            tired = true;
        } else if part.replace(part_of(word)?).is_some() {
            return None;
        }
    }
    let is_own = part.is_some_and(|(_, own)| own);
    let part = part.map(|(part, _)| part);
    match verb? {
        Verb::Show if not => Some(Looks::Hide(part)),
        // «Показывай» без «снова» просит и о чужом.
        Verb::Show => (again || is_own).then_some(Looks::Back(part)),
        Verb::Return => {
            (!not && is_own || again && part == Some(Part::Deeds)).then_some(Looks::Back(part))
        }
        Verb::Remove if not || again => None,
        Verb::Remove if is_own => Some(Looks::Hide(part)),
        Verb::Remove => match part {
            None | Some(Part::Pictures) if stands.picture && (this || part.is_some()) => {
                let forever = Looks::Hide(Some(Part::Pictures));
                Some(if tired { forever } else { Looks::Away })
            }
            Some(Part::Deeds) if stands.figure => Some(Looks::Hide(part)),
            // «Убери это» чаще говорят об окне, а «эту вещь», которая мешает, о фигуре.
            None if stands.figure && this && (thing || tired) => Some(Looks::Hide(None)),
            _ => None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{Looks, Part, Stands, asked};
    use Looks::{Away, Back, Hide};

    const EMPTY: Stands = Stands {
        picture: false,
        figure: false,
    };
    const FIGURE: Stands = Stands {
        figure: true,
        ..EMPTY
    };
    const PICTURE: Stands = Stands {
        picture: true,
        figure: true,
    };

    #[test]
    fn what_he_does_not_want_to_see_is_told_from_what_he_asks_of_windows() {
        for (text, stands, looks) in [
            ("Альфред, не показывай это", EMPTY, Hide(None)),
            ("больше мне такое не показывай", EMPTY, Hide(None)),
            (
                "Убери вот эту вещь. Каждый раз она появляется и мешает.",
                FIGURE,
                Hide(None),
            ),
            (
                "хватит показывать картинки",
                EMPTY,
                Hide(Some(Part::Pictures)),
            ),
            ("ничего не показывай", EMPTY, Hide(Some(Part::All))),
            ("убери точки", EMPTY, Hide(Some(Part::All))),
            ("не показывай волну", EMPTY, Hide(Some(Part::Wave))),
            ("убери это", PICTURE, Away),
            ("убери картинку с экрана", PICTURE, Away),
            ("показывай снова", EMPTY, Back(None)),
            (
                "можешь опять показывать картинки",
                EMPTY,
                Back(Some(Part::Pictures)),
            ),
            ("верни точки", EMPTY, Back(Some(Part::All))),
        ] {
            assert_eq!(asked(text, stands), Some(looks), "{text}");
        }
        for (other, stands) in [
            ("убери это", FIGURE),
            ("убери эту вещь", EMPTY),
            ("убери это окно", PICTURE),
            ("убери галочку", PICTURE),
            ("убери картинку", FIGURE),
            ("убери текст", PICTURE),
            ("не показывай уведомления", FIGURE),
            ("показывай картинки", EMPTY),
            ("покажи картинки кошек", EMPTY),
            ("верни это обратно", PICTURE),
            ("верни картинку", PICTURE),
            ("не убирай это", PICTURE),
        ] {
            assert_eq!(asked(other, stands), None, "{other}");
        }
    }
}
