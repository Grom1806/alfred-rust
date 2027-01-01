//! Слайды целиком без мозга: удалить, продублировать, поменять местами названные номером. Фраза
//! должна разобраться до последнего слова, всё остальное решает мозг.

use crate::ops::{App, Spec, parse_reply};

/// О каком слайде речь. Номер узнаётся по открытой презентации.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Which {
    Number(u16),
    Last,
    BeforeLast,
    Current,
}

/// Разобранная просьба о слайдах.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlideDeed(Deed);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Deed {
    Delete(Which),
    Copy(Which),
    Swap(Which, Which),
}

/// Просьба, для которой хватит кода, или `None`.
#[must_use]
pub fn slides_asked(app: App, phrase: &str) -> Option<SlideDeed> {
    if app != App::PowerPoint {
        return None;
    }
    let low = phrase.to_lowercase().replace('ё', "е");
    let mut words: Vec<&str> = low
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty() && !matches!(*w, "пожалуйста" | "альфред"))
        .collect();
    // «… из презентации» называет то же, что открыто; «из первой презентации» уже нет.
    if let [.., "в" | "из", "презентации"] = words.as_slice() {
        words.truncate(words.len() - 2);
    }
    let deed = match words.as_slice() {
        ["удали" | "удалите" | "убери" | "уберите", rest @ ..] => {
            Deed::Delete(one(rest)?)
        }
        ["продублируй" | "дублируй" | "продублируйте", rest @ ..] => {
            Deed::Copy(one(rest)?)
        }
        ["поменяй" | "поменяйте", "местами", rest @ ..]
        | ["поменяй" | "поменяйте", rest @ .., "местами"] => {
            let (a, b) = two(rest)?;
            Deed::Swap(a, b)
        }
        _ => return None,
    };
    Some(SlideDeed(deed))
}

impl SlideDeed {
    /// Операции по карте открытой презентации (`deck_map`). `None`: такого слайда нет, пусть
    /// отвечает мозг.
    #[must_use]
    pub fn spec(self, map: &str) -> Option<Spec> {
        let total: u16 = after(map, "Slides: ")?;
        let find = |which| {
            let number = match which {
                Which::Number(n) => n,
                Which::Last => total,
                Which::BeforeLast => total.checked_sub(1)?,
                Which::Current => after(map.lines().next()?, "Current slide: ")?,
            };
            (1..=total).contains(&number).then_some(number)
        };
        let ops = match self.0 {
            // Последний оставшийся слайд так не удаляют.
            Deed::Delete(which) if total > 1 => {
                format!("{{\"op\":\"delete_slide\",\"slide\":{}}}", find(which)?)
            }
            Deed::Delete(_) => return None,
            Deed::Copy(which) => {
                format!("{{\"op\":\"copy_slide\",\"slide\":{}}}", find(which)?)
            }
            Deed::Swap(a, b) => {
                let (a, b) = (find(a)?, find(b)?);
                let (a, b) = (a.min(b), a.max(b));
                if a == b {
                    return None;
                }
                // Номера прежние: первый встаёт на место второго, второй на место первого.
                let there = format!("{{\"op\":\"move_slide\",\"slide\":{a},\"to\":{b}}}");
                if b - a == 1 {
                    there
                } else {
                    format!("{there},{{\"op\":\"move_slide\",\"slide\":{b},\"to\":{a}}}")
                }
            }
        };
        parse_reply(
            App::PowerPoint,
            &format!("{{\"name\":\"quick\",\"ops\":[{ops}]}}"),
        )
        .ok()
    }
}

/// Число сразу после подписи в карте.
fn after(map: &str, label: &str) -> Option<u16> {
    let rest = &map[map.find(label)? + label.len()..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

fn one(words: &[&str]) -> Option<Which> {
    match words {
        [which, "слайд"] => named(which),
        ["слайд", "номер" | "№", n] | ["слайд", n] => digits(n),
        _ => None,
    }
}

fn two(words: &[&str]) -> Option<(Which, Which)> {
    match words {
        ["слайды" | "слайд", a, "и" | "с", b] | ["слайд", a, "и" | "с", "слайд" | "слайдом", b] => {
            Some((digits(a)?, digits(b)?))
        }
        [a, "и", b, "слайды" | "слайд"] | [a, "слайд", "и", b, "слайд"] => {
            Some((named(a)?, named(b)?))
        }
        _ => None,
    }
}

fn digits(word: &str) -> Option<Which> {
    word.parse().ok().map(Which::Number)
}

/// «Третий», «3-й», «последний», «этот».
fn named(word: &str) -> Option<Which> {
    const ORDERS: [&str; 10] = [
        "первый",
        "второй",
        "третий",
        "четвертый",
        "пятый",
        "шестой",
        "седьмой",
        "восьмой",
        "девятый",
        "десятый",
    ];
    match word {
        "последний" => return Some(Which::Last),
        "предпоследний" => return Some(Which::BeforeLast),
        "этот" | "текущий" => return Some(Which::Current),
        _ => {}
    }
    if let Some(at) = ORDERS.iter().position(|o| *o == word) {
        return u16::try_from(at + 1).ok().map(Which::Number);
    }
    let number = word
        .strip_suffix("-й")
        .or_else(|| word.strip_suffix("-ый"))
        .or_else(|| word.strip_suffix("-ой"))?;
    digits(number)
}

#[cfg(test)]
mod tests {
    use super::slides_asked;
    use crate::ops::{App, Op};

    const MAP: &str = "Slides: 5; the slide is 960x540. Current slide: 2.\nSlide 1\n";

    #[test]
    fn whole_slides_are_named_by_the_open_deck() {
        let ops = |phrase: &str| {
            let deed = slides_asked(App::PowerPoint, phrase)
                .unwrap_or_else(|| panic!("не разобрано: {phrase}"));
            deed.spec(MAP).map(|spec| {
                spec.ops
                    .iter()
                    .map(|op| match op {
                        Op::DeleteSlide { slide } => format!("del {slide}"),
                        Op::CopySlide { slide } => format!("copy {slide}"),
                        Op::MoveSlide { slide, to } => format!("{slide}>{to}"),
                        other => format!("{other:?}"),
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            })
        };
        for (phrase, wanted) in [
            ("Удали последний слайд", Some("del 5")),
            (
                "убери, пожалуйста, 3-й слайд из презентации.",
                Some("del 3"),
            ),
            ("удали этот слайд", Some("del 2")),
            ("удали слайд номер 4", Some("del 4")),
            ("продублируй предпоследний слайд", Some("copy 4")),
            ("Поменяй местами второй и третий слайды", Some("2>3")),
            ("поменяй слайды 4 и 1 местами", Some("1>4 4>1")),
            // Такого слайда нет: скажет мозг.
            ("удали восьмой слайд", None),
        ] {
            assert_eq!(ops(phrase).as_deref(), wanted, "{phrase}");
        }
        let only = "Slides: 1; the slide is 960x540.";
        let deed = slides_asked(App::PowerPoint, "удали первый слайд").unwrap();
        assert!(deed.spec(only).is_none());
    }

    #[test]
    fn anything_more_goes_to_the_brain() {
        for other in [
            "удали слайд",
            "удали последний слайд и добавь новый",
            "не удаляй последний слайд",
            "удали заголовок на втором слайде",
            "удали второй и третий слайды",
            "поменяй второй слайд",
            "поменяй местами заголовок и текст",
            "удали последний слайд из первой презентации",
        ] {
            assert!(slides_asked(App::PowerPoint, other).is_none(), "{other}");
        }
        assert!(slides_asked(App::Excel, "удали последний слайд").is_none());
    }
}
