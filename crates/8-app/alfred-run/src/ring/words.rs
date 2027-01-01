//! Слова, которыми гасят звонок. Имя говорить не надо: пока звенит, «стоп» это о нём.

/// Гасит сразу, и за ним может идти другая просьба: «стоп, открой хром».
const ENOUGH: [&str; 2] = ["стоп", "stop"];
/// Этим будильнику отвечают, но так же начинают и своё: телевизор или человек рядом. Гасит, только
/// когда больше ничего не сказано.
const HEARD: [&str; 14] = [
    "хватит",
    "молчи",
    "стой",
    "тихо",
    "достаточно",
    "довольно",
    "встал",
    "встала",
    "встаю",
    "проснулся",
    "проснулась",
    "слышу",
    "услышал",
    "понял",
];
/// Начала слов, которые гасят, только если дальше не названо другое: «выключи свет» не о звонке.
const OFF: [&str; 9] = [
    "выключ",
    "отключ",
    "выруб",
    "останов",
    "прекрат",
    "замолч",
    "убери",
    "сбрось",
    "отмени",
];
/// Что звенит.
const BELLS: [&str; 2] = ["будильник", "таймер"];
/// Что ещё говорят вместе с отбоем.
const AROUND: [&str; 18] = [
    "ну",
    "да",
    "ладно",
    "хорошо",
    "я",
    "уже",
    "это",
    "этот",
    "его",
    "звук",
    "звонить",
    "пищать",
    "пожалуйста",
    "все",
    "спасибо",
    "давай",
    "ок",
    "окей",
];
/// С чего начинается следующая просьба.
const THEN: [&str; 4] = ["и", "а", "потом", "затем"];

/// Что в услышанном об отбое.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Off {
    /// Ничего: обычная фраза.
    No,
    /// Пока только слова вокруг («ну всё»): отбой может быть следующим словом.
    Maybe,
    /// Вся фраза.
    Whole,
    /// Вся фраза, но так мог начать и чужой: «слышу», а дальше разговор. Ждём её конца.
    Heard,
    /// Начало фразы, а дальше другая просьба. Имя перед ней: хозяин уже говорит с Альфредом.
    Then(String),
}

/// Кто слово в этой фразе.
enum Kind {
    Enough,
    Heard,
    Off,
    Bell,
    Around,
    Other,
}

fn kind(word: &str) -> Kind {
    if ENOUGH.contains(&word) {
        Kind::Enough
    } else if HEARD.contains(&word) {
        Kind::Heard
    } else if OFF.iter().any(|w| word.starts_with(w)) {
        Kind::Off
    } else if BELLS.iter().any(|w| word.starts_with(w)) {
        Kind::Bell
    } else if AROUND.contains(&word) || alfred_turn::is_own_name(word) {
        Kind::Around
    } else {
        Kind::Other
    }
}

/// Слова фразы строчными и где каждое начинается.
fn words(text: &str) -> impl Iterator<Item = (usize, String)> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            let at = w.as_ptr() as usize - text.as_ptr() as usize;
            (at, w.to_lowercase().replace('ё', "е"))
        })
}

/// Просят ли этой фразой замолчать звонок.
pub(crate) fn off(text: &str) -> Off {
    // Было слово, после которого звонок гаснет, что бы ни шло дальше.
    let mut enough = false;
    // Было слово, после которого он гаснет, если дальше ничего.
    let mut heard = false;
    // Начало «выключи», у которого ещё не сказано, что выключить.
    let mut open: Option<usize> = None;
    let mut bell = false;
    let mut any = false;
    for (at, word) in words(text) {
        any = true;
        match kind(&word) {
            Kind::Enough => enough = true,
            Kind::Heard => heard = true,
            Kind::Off => {
                open = open.or(Some(at));
                bell = false;
            }
            Kind::Bell => bell = true,
            Kind::Around => {}
            Kind::Other => {
                let next = THEN.contains(&word.as_str());
                // «Выключи будильник и …»: просьба о звонке кончилась. «…будильник на семь»: нет.
                if bell && next && open.take().is_some() {
                    enough = true;
                }
                if !enough {
                    return Off::No;
                }
                let from = open.unwrap_or(if next { at + word.len() } else { at });
                let rest = text[from..].trim_start_matches(|c: char| !c.is_alphanumeric());
                return match rest.trim_end_matches(|c: char| !c.is_alphanumeric()) {
                    "" | "не надо" | "не нужно" | "больше не надо" => {
                        Off::Whole
                    }
                    _ => Off::Then(format!("Альфред, {rest}")),
                };
            }
        }
    }
    if enough || open.is_some() {
        Off::Whole
    } else if heard {
        Off::Heard
    } else if any {
        Off::Maybe
    } else {
        Off::No
    }
}

/// Ответил ли хозяин этими словами, что напоминание он услышал: «стоп», «понял, сейчас позвоню»,
/// «хорошо, спасибо».
pub(crate) fn got_it(text: &str) -> bool {
    match off(text) {
        Off::Whole | Off::Heard | Off::Then(_) => true,
        Off::Maybe => words(text).any(|(_, w)| !alfred_turn::is_own_name(&w)),
        Off::No => {
            let mut kinds = words(text).map(|(_, w)| kind(&w));
            let first = kinds.find(|kind| !matches!(kind, Kind::Around));
            matches!(first, Some(Kind::Heard))
        }
    }
}

/// Наш ли это голос, вернувшийся в микрофон: почти все услышанные слова есть в `ours`.
pub(crate) fn is_echo(heard: &str, ours: &str) -> bool {
    /// Слух ошибается в конце слова чаще, чем в начале.
    const SAME: usize = 4;
    let start = |w: &str| w.chars().take(SAME).collect::<String>();
    let ours: Vec<String> = words(ours).map(|(_, w)| start(&w)).collect();
    let (mut all, mut same) = (0, 0);
    for (_, w) in words(heard) {
        all += 1;
        same += usize::from(ours.contains(&start(&w)));
    }
    same * 10 >= all * 7
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_goes_off_only_by_words_about_it() {
        for whole in [
            "Стоп!",
            "Альфред, выключи этот будильник пожалуйста",
            "отключай",
            "встаю, стоп",
            "таймер стоп",
            "прекрати пищать",
            "Стоп, не надо",
        ] {
            assert_eq!(off(whole), Off::Whole, "{whole}");
        }
        for heard in [
            "ну всё, хватит",
            "да встаю я, встаю",
            "Я уже проснулся, спасибо",
        ] {
            assert_eq!(off(heard), Off::Heard, "{heard}");
        }
        for no in [
            "Слышу, что вы сказали",
            "Хватит меня учить",
            "не выключай",
            "будильник не выключай",
            "выключи свет",
            "убери окно",
            "выключи будильник на девять",
            "какая погода",
            "",
        ] {
            assert_eq!(off(no), Off::No, "{no}");
        }
        for maybe in ["Альфред", "ну ладно", "будильник"] {
            assert_eq!(off(maybe), Off::Maybe, "{maybe}");
        }
        for (said, rest) in [
            ("Стоп, открой хром", "Альфред, открой хром"),
            ("Альфред, стоп, выключи свет", "Альфред, выключи свет"),
            ("Выключи будильник и открой хром.", "Альфред, открой хром."),
        ] {
            assert_eq!(off(said), Off::Then(rest.to_owned()), "{said}");
        }
    }

    #[test]
    fn our_own_words_from_the_speakers_are_not_the_owner() {
        let ours = "Позвонить маме и купить молока";
        assert!(is_echo("позвонить маме и купить молоко", ours));
        assert!(!is_echo("алло да я сейчас подойду", ours));
        assert!(got_it("понял, сейчас позвоню") && got_it("хорошо, спасибо"));
        assert!(!got_it("Альфред") && !got_it("открой хром"));
    }
}
