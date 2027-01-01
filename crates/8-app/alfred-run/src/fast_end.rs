//! Короткий конец фразы для простых команд: 460 мс тишины вместо 600, а для знакомой обратимой
//! команды, которую уже можно исполнять, и вовсе 280 мс.
//!
//! Только когда частичный текст уже разобран кодом как короткое, однозначное и обратимое
//! действие. Продолжение («и», «потом», предлог на конце), отрицание, длинная фраза и всё, что
//! не тривиально (закрытие, удаление), остаются на обычных 600 мс. Ниже 460 мс не идём:
//! 400-мс пауза внутри фразы уже режется.

use alfred_domain::Reversibility;
use alfred_turn::Probe;

/// Сокращённая тишина до конца фразы, мс.
pub(crate) const FAST_END_MS: u32 = 460;
/// Тишина до конца фразы для полностью понятной обратимой команды («открой блокнот»), мс.
/// Продолжение после такой паузы станет новым ходом, а сама команда уже исполнена.
pub(crate) const QUICK_END_MS: u32 = 280;
/// Дольше этого слов фраза не считается короткой.
const MAX_WORDS: usize = 5;
/// «Закрой X» короткого пути: глагол, программа и, может быть, одно слово названия.
const CLOSE_MAX_WORDS: usize = 3;

/// Слова, после которых фраза почти наверняка продолжится.
const OPEN_ENDS: &[&str] = &[
    "и",
    "а",
    "но",
    "или",
    "потом",
    "затем",
    "ещё",
    "еще",
    "также",
    "в",
    "во",
    "на",
    "с",
    "со",
    "к",
    "по",
    "из",
    "для",
    "про",
    "от",
    "до",
    "за",
    "под",
    "над",
    "о",
    "об",
    "у",
    "что",
    "чтобы",
    "который",
    "где",
    "как",
];
/// Слова отрицания и поправки: смысл меняется, пока фраза не договорена.
const NEGATIONS: &[&str] = &["не", "нет", "ни", "без", "отмени", "наоборот"];

/// Есть ли во фразе отрицание или поправка.
pub(crate) fn negated(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric())
        .any(|w| NEGATIONS.contains(&w.to_lowercase().as_str()))
}

/// Можно ли ждать конец фразы короче обычного.
pub(crate) fn eligible(text: &str, probe: &Probe) -> bool {
    if !matches!(
        probe,
        Probe::Known {
            kind: Some(_),
            trivial: true,
            ..
        }
    ) {
        return false;
    }
    closed_short_phrase(text)
}

/// Фраза короткая и замкнутая: до 5 слов, без отрицания, не кончается предлогом или союзом.
pub(crate) fn closed_short_phrase(text: &str) -> bool {
    closed_phrase(text, MAX_WORDS)
}

/// Для «закрой X»: не больше трёх слов, остальное то же.
pub(crate) fn closed_close_phrase(text: &str) -> bool {
    closed_phrase(text, CLOSE_MAX_WORDS)
}

fn closed_phrase(text: &str, max_words: usize) -> bool {
    let words: Vec<String> = text.split_whitespace().map(bare).collect();
    !words.is_empty()
        && words.len() <= max_words
        && !goes_on(text)
        && !words.iter().any(|w| NEGATIONS.contains(&w.as_str()))
}

/// Слово без знаков по краям, строчными.
fn bare(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

/// Кончается ли текст словом, после которого фраза почти наверняка продолжится.
pub(crate) fn goes_on(text: &str) -> bool {
    text.split_whitespace()
        .next_back()
        .is_some_and(|last| OPEN_ENDS.contains(&bare(last).as_str()))
}

/// Связки, после которых предыдущая часть фразы уже договорена: «открой блокнот и …».
const JOINERS: &[&str] = &["и", "потом", "затем", "а", "но"];

/// Если текст кончается связкой, вернуть его без неё: всё, что перед связкой, закончено.
pub(crate) fn strip_joiner(text: &str) -> Option<&str> {
    let t = text.trim_end();
    let (head, last) = t.rsplit_once(char::is_whitespace)?;
    (JOINERS.contains(&bare(last).as_str()) && !head.trim().is_empty()).then(|| head.trim_end())
}

/// Можно ли исполнить фразу, не дожидаясь конца речи: те же условия, что у короткого конца
/// (короткая, замкнутая, тривиальная), и действие обратимое, не меняющее данных и из тех, что
/// движок вообще разрешает начинать рано (открыть, свернуть, развернуть, переключить, громкость).
/// Закрытие, удаление, ввод, нажатие, деньги и всё необратимое сюда не попадают никогда.
pub(crate) fn commit_ok(text: &str, probe: &Probe) -> bool {
    let Probe::Known {
        kind: Some(kind), ..
    } = probe
    else {
        return false;
    };
    eligible(text, probe)
        && kind.reversibility() == Reversibility::Reversible
        && !kind.changes_data()
        && kind.allows_early_start()
}

/// Сколько тишины ждать до конца фразы: `QUICK_END_MS` для команды, которую можно исполнять
/// не дожидаясь конца, `FAST_END_MS` для короткой замкнутой, `None` (обычные 600 мс) для остального.
pub(crate) fn end_ms(text: &str, probe: &Probe) -> Option<u32> {
    if commit_ok(text, probe) {
        Some(QUICK_END_MS)
    } else {
        eligible(text, probe).then_some(FAST_END_MS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_domain::{ActionKind, AppId, Target};

    fn known(trivial: bool) -> Probe {
        Probe::Known {
            kind: Some(ActionKind::Press {
                app: None,
                target: Target::new("ok"),
            }),
            trivial,
            parts: 1,
        }
    }

    #[test]
    fn only_short_trivial_closed_phrases_are_fast() {
        assert!(eligible("открой блокнот", &known(true)));
        assert!(!eligible("открой блокнот", &known(false)));
        assert!(!eligible("открой блокнот", &Probe::Unknown));
        assert!(!eligible("открой блокнот и", &known(true)));
        assert!(!eligible("не открывай блокнот", &known(true)));
        assert!(!eligible("открой блокнот в", &known(true)));
        assert!(!eligible("открой один два три четыре пять", &known(true)));
    }

    #[test]
    fn close_phrase_is_short_and_without_negation_or_open_end() {
        assert!(closed_close_phrase("закрой блокнот"));
        assert!(!closed_close_phrase("не закрывай блокнот"));
        assert!(goes_on("Найди рейсы НА…") && !goes_on("найди рейсы") && !goes_on(""));
        assert!(!closed_close_phrase("закрой блокнот и"));
        assert!(!closed_close_phrase("закрой этот старый блокнот"));
    }

    #[test]
    fn trailing_joiner_marks_the_clause_before_it_as_finished() {
        assert_eq!(strip_joiner("открой блокнот и"), Some("открой блокнот"));
        assert_eq!(
            strip_joiner("открой блокнот, потом"),
            Some("открой блокнот,")
        );
        assert_eq!(strip_joiner("открой блокнот в"), None);
        assert_eq!(strip_joiner("и"), None);
        assert_eq!(strip_joiner("открой блокнот"), None);
    }

    #[test]
    fn end_is_quick_only_for_reversible_commands() {
        let open = Probe::Known {
            kind: Some(ActionKind::OpenApp {
                app: AppId::new("notepad").unwrap(),
            }),
            trivial: true,
            parts: 1,
        };
        assert_eq!(end_ms("открой блокнот", &open), Some(QUICK_END_MS));
        assert_eq!(end_ms("открой блокнот и", &open), None);
        assert_eq!(end_ms("не открывай блокнот", &open), None);
        // Нажатие короткое и замкнутое, но рано его не начинаем: ждём обычные 460.
        assert_eq!(end_ms("нажми ок", &known(true)), Some(FAST_END_MS));
        assert_eq!(end_ms("открой блокнот", &Probe::Unknown), None);
    }

    #[test]
    fn early_commit_never_touches_close_press_or_type() {
        let with = |kind| Probe::Known {
            kind: Some(kind),
            trivial: true,
            parts: 1,
        };
        let app = AppId::new("notepad").unwrap();
        assert!(commit_ok(
            "открой блокнот",
            &with(ActionKind::OpenApp { app: app.clone() })
        ));
        for kind in [
            ActionKind::CloseApp { app: app.clone() },
            ActionKind::TypeText {
                text: Target::new("привет"),
            },
            ActionKind::Press {
                app: None,
                target: Target::new("ok"),
            },
        ] {
            assert!(!commit_ok("закрой блокнот", &with(kind)));
        }
        assert!(!commit_ok("открой блокнот", &Probe::Unknown));
    }
}
