//! Спрашивает ли хозяин об ошибке, которую видит, и только о ней.

use crate::screen::material::words;

const ERRORS: &[&str] = &["ошибк", "сбой", "error", "fehler"];
const QUESTIONS: &[&str] = &[
    "что",
    "чего",
    "почему",
    "отчего",
    "откуда",
    "какая",
    "объясн",
    "поясн",
    "расшифр",
    "прочит",
    "прочти",
    "расскаж",
    "what",
    "why",
    "explain",
    "was",
    "warum",
];
/// Начала слов: речь о том, что сейчас на экране, а не об ошибках вообще.
const SHOWN: &[&str] = &[
    "эт",
    "тут",
    "здесь",
    "за",
    "знач",
    "означ",
    "пишет",
    "написа",
    "выскоч",
    "выскак",
    "вылез",
    "выда",
    "появ",
    "показ",
    "случил",
    "код",
    "this",
    "mean",
    "diese",
];
/// Начала слов: просят сделать или ищут ошибку в своей работе. Это обычная просьба мозгу.
const OTHER: &[&str] = &[
    "исправ",
    "почин",
    "устран",
    "закр",
    "убер",
    "найд",
    "провер",
    "откр",
    "нажм",
    "напиш",
    "сдела",
    "запомн",
    "нарису",
    "текст",
    "документ",
    "слов",
    "предложени",
    "письм",
    "формул",
    "ячейк",
    "задач",
    "задани",
    "домаш",
    "коде",
    "fix",
    "close",
];

/// О чём спросил хозяин.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Asked {
    /// Об ошибке на экране; иначе только о коде, который назвал сам.
    pub(super) window: bool,
}

/// `None`: просьба о другом.
pub(super) fn asked(wish: &str) -> Option<Asked> {
    let words = words(wish);
    let has = |stems: &[&str]| words.iter().any(|w| stems.iter().any(|s| w.starts_with(s)));
    if has(OTHER) || !has(QUESTIONS) {
        return None;
    }
    // «Что за окно выскочило» тоже об ошибке: другие окна сами не выскакивают.
    let popped = has(&["окно", "окошк"]) && has(&["выскоч", "вылез", "появ"]);
    Some(Asked {
        window: has(ERRORS) && has(SHOWN) || popped,
    })
}

/// Слова о падении. «Закрылась» говорят и о двери, поэтому рядом нужна программа.
const FELL: &[&str] = &["вылет", "краш", "crash", "abgestürzt"];
const SHUT: &[&str] = &[
    "закрыл",
    "упал",
    "рухнул",
    "завис",
    "closed",
    "froze",
    "hung",
];
const PROGRAM: &[&str] = &[
    "игр",
    "програм",
    "прилож",
    "game",
    "app",
    "program",
    "spiel",
];
/// Эти слова сами по себе ни о чём не говорят: «а почему она сейчас опять вылетела?».
const FILLER: &[&str] = &[
    "а",
    "и",
    "ну",
    "она",
    "он",
    "оно",
    "они",
    "это",
    "эта",
    "этот",
    "все",
    "всё",
    "сейчас",
    "только",
    "опять",
    "снова",
    "вдруг",
    "сама",
    "сам",
    "само",
    "у",
    "меня",
    "моя",
    "мой",
    "моё",
    "последняя",
    "последний",
    "раз",
    "it",
    "did",
    "has",
    "just",
    "the",
    "my",
    "again",
    "ist",
    "das",
];

/// Спрашивает ли хозяин, почему программа упала. `named`: в просьбе названа известная программа.
/// Внутри слова, которые могут быть именем незнакомой программы: их сверяют с журналом.
pub(super) fn crashed(wish: &str, named: bool) -> Option<Vec<String>> {
    let words = words(wish);
    let is = |w: &str, stems: &[&str]| stems.iter().any(|s| w.starts_with(s));
    let has = |stems: &[&str]| words.iter().any(|w| is(w, stems));
    let why = has(&[
        "почему",
        "отчего",
        "что",
        "какая",
        "какие",
        "why",
        "what",
        "warum",
    ]);
    let (fell, shut) = (has(FELL), has(SHUT));
    if !why
        || !(fell || shut)
        || has(&[
            "откр",
            "закрой",
            "запуст",
            "найд",
            "напиш",
            "исправ",
            "почин",
            "перезапуст",
        ])
    {
        return None;
    }
    let rest: Vec<String> = words
        .iter()
        .filter(|w| {
            !is(w, QUESTIONS) && !is(w, FELL) && !is(w, SHUT) && !FILLER.contains(&w.as_str())
        })
        .cloned()
        .collect();
    if named || has(PROGRAM) || (fell && rest.is_empty()) {
        return Some(Vec::new());
    }
    // Имена программ в журнале латинские.
    let latin: Vec<String> = rest
        .into_iter()
        .filter(|w| w.len() >= 3 && w.is_ascii())
        .collect();
    (!latin.is_empty()).then_some(latin)
}

#[cfg(test)]
mod tests {
    use super::{asked, crashed};

    #[test]
    fn a_question_about_a_crash_is_not_about_doors_and_requests() {
        for yes in [
            "почему закрылась игра",
            "Альфред, а почему она опять вылетела?",
            "что за программа вылетела",
            "why did the game crash",
        ] {
            assert_eq!(crashed(yes, false), Some(Vec::new()), "{yes}");
        }
        assert_eq!(crashed("почему закрылся эксель", true), Some(Vec::new()));
        assert_eq!(
            crashed("почему вылетел cyberpunk", false),
            Some(vec!["cyberpunk".to_owned()])
        );
        for no in [
            "почему закрылась дверь",
            "почему вылетел самолёт",
            "почему упал рубль",
            "открой игру, которая вылетела",
            "почему игра так долго грузится",
        ] {
            assert_eq!(crashed(no, false), None, "{no}");
        }
    }

    #[test]
    fn only_a_question_about_the_shown_error_reads_the_window() {
        let window = |t: &str| asked(t).is_some_and(|a| a.window);
        for yes in [
            "Альфред, что это за ошибка?",
            "что за ошибка",
            "почему выскочила ошибка",
            "объясни эту ошибку",
            "что значит эта ошибка",
            "какая тут ошибка",
            "что за окно выскочило",
            "what does this error mean",
        ] {
            assert!(window(yes), "{yes}");
        }
        for no in [
            "исправь эту ошибку",
            "что это за ошибка, закрой её",
            "какая ошибка в этом тексте",
            "найди ошибку в формуле",
            "в чём моя ошибка",
            "что это за окно",
            "что у меня завтра",
        ] {
            assert!(!window(no), "{no}");
        }
    }
}
