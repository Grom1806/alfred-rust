//! Разбор фразы кодом, без модели: «открой блокнот и потом напиши привет».
//!
//! Горячий путь: только `&str` и сравнение символов, память выделяется лишь под
//! результат ([`AppId`]). Что не распознано, возвращает `None` — дальше решает мозг.
//! Фразы с ошибками слуха («зокрой хроме») разбирает [`Parser`]: точный путь, затем по звучанию.

mod catalog;
mod clock;
mod command;
mod compound;
mod normalize;
mod parser;
mod sites;
mod spoken;
mod sums;

pub use catalog::{AppCatalog, AppListing};
pub use clock::{ClockAsk, clock_ask};
pub use parser::{
    Due, FileSaid, Finished, FolderSaid, MIN_CONFIDENCE_ACT, MIN_CONFIDENCE_CLOSE, Need,
    NewDocument, Parser, ReportOff, Share, Source, asks_inside, asks_only, asks_previous_window,
    asks_to_read, back_after, beginnings, conditional, day_fits, file_said, finished, folders_said,
    goes_on, hides_game, holds_request, is_calendar, is_one_thing, last_file_asked, makes_text,
    new_document, only_listens, parts, put_off, questions, repeats, report_wish,
    required_confidence, rest_after, says_it, shares, sources, still_meant, time_named,
    turns_unnamed, window_place,
};

/// Программа для рисунка по названию: каталог установленных, затем известные названия.
pub fn draw_app(phrase: &str, catalog: &AppCatalog) -> Option<alfred_domain::AppId> {
    catalog
        .resolve(phrase)
        .or_else(|| parser::spoken_app(phrase))
}

/// Назвал ли хозяин эту программу в своей просьбе, в любом падеже.
#[must_use]
pub fn names_app(text: &str, app: &alfred_domain::AppId, catalog: &AppCatalog) -> bool {
    catalog.names(app, text)
        || text
            .split_whitespace()
            .any(|w| parser::spoken_app(w).as_ref() == Some(app))
}

/// То же, но только по названию программы: «презентация» называет вещь, а не программу для неё.
#[must_use]
pub fn names_app_itself(text: &str, app: &alfred_domain::AppId, catalog: &AppCatalog) -> bool {
    let words = text
        .split_whitespace()
        .filter(|w| !parser::names_a_thing(w));
    names_app(&words.collect::<Vec<_>>().join(" "), app, catalog)
}

pub use parser::{
    NamedWindow, about_document, about_whole_screen, asks_diary, asks_refresh, asks_to_switch,
    clock_said, is_name_word, may_want_picture, names_time, own_window_named, says_go_on,
    says_write_down, wants_picture,
};
pub use sites::{
    address_named, any_language, bare_host, known_host, named_host, same_site, shown_host,
    site_named, site_titles, site_url, site_word_groups, tab_query,
};
pub use spoken::{Correction, amended, correction, mentions, only_number, takes_back};
pub use sums::{Sum, numbers_said, sum};

use alfred_domain::ActionKind;

/// Вопрос, на который код отвечает сам, без действия и без модели: счёт, время, число.
#[must_use]
pub fn answers_itself(text: &str) -> bool {
    clock_ask(text).is_some() || sum(text).is_some()
}

/// Глаголы, с которых начинаются просьбы. Слух их не исправляет: услышанное буквально верно.
pub fn command_words() -> impl Iterator<Item = &'static str> {
    alfred_app_commands::builtin()
        .packs()
        .iter()
        .flat_map(|p| &p.commands)
        .flat_map(|c| &c.phrases)
        .filter_map(|p| p.split_whitespace().next())
        .chain(compound::verbs())
        .chain(spoken::command_verbs())
}

/// Разобранная команда.
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed<'a> {
    /// Первое действие.
    pub kind: ActionKind,
    /// Продолжение фразы после первого действия (срез исходного текста), если есть.
    pub tail: Option<&'a str>,
    /// Уверенность разбора `0..=1`: точный путь даёт 1,0, нечёткий — похожесть на слова.
    pub confidence: f32,
}

/// Разбирает фразу хозяина в действие.
///
/// Понимает пять действий над программой:
/// - открыть: «открой/запусти/open/launch/start»;
/// - закрыть: «закрой/закрыть/выключи [программу]/close/quit»;
/// - свернуть: «сверни/свернуть/minimize» (и «сверни-ка»);
/// - развернуть: «разверни [на весь экран]/maximize»;
/// - перейти: «переключись на/перейди в/покажи/switch to».
///
/// Допускает обращение «Альфред», слово «пожалуйста» и продолжение после связок («потом»,
/// «затем», « и » + глагол). Неизвестная программа, чужая фраза и несколько целей
/// («блокнот и калькулятор») дают `None`.
#[must_use]
pub fn parse<'a>(text: &'a str, catalog: &AppCatalog) -> Option<Parsed<'a>> {
    let command::Command { verb, rest } = command::command(text)?;
    let (target, tail) = compound::split(rest);
    let mut target = command::strip_polite(target);
    if verb == command::Verb::Maximize {
        target = command::strip_fullscreen(target);
    }
    let app = catalog.resolve(target)?;
    let kind = match verb {
        command::Verb::Open => ActionKind::OpenApp { app },
        command::Verb::Close => ActionKind::CloseApp { app },
        command::Verb::Minimize => ActionKind::MinimizeApp { app },
        command::Verb::Maximize => ActionKind::MaximizeApp { app },
        command::Verb::Focus => ActionKind::FocusApp { app },
    };
    Some(Parsed {
        kind,
        tail,
        confidence: 1.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_domain::AppId;

    fn open<'a>(text: &'a str, cat: &AppCatalog) -> (AppId, Option<&'a str>) {
        match parse(text, cat) {
            Some(Parsed {
                kind: ActionKind::OpenApp { app },
                tail,
                ..
            }) => (app, tail),
            other => unreachable!("ожидали OpenApp для {text:?}, получили {other:?}"),
        }
    }

    fn notepad() -> AppId {
        AppId::new("notepad").unwrap_or_else(|| unreachable!("имя верное"))
    }

    fn kind_of(text: &str) -> Option<ActionKind> {
        parse(text, &AppCatalog::builtin()).map(|p| p.kind)
    }

    fn id(name: &str) -> AppId {
        AppId::new(name).unwrap_or_else(|| unreachable!("имя верное"))
    }

    #[test]
    fn close_verbs_and_inflections() {
        let want = Some(ActionKind::CloseApp { app: id("notepad") });
        for t in [
            "закрой блокнот",
            "Закрой Блокнот!",
            "закрыть блокнот",
            "Альфред, закрой программу блокнот",
            "выключи блокнот",
            "выключи программу блокнот",
            "close notepad",
            "quit notepad",
            "закрой блокнот пожалуйста",
        ] {
            assert_eq!(kind_of(t), want, "{t}");
        }
    }

    #[test]
    fn minimize_maximize_focus_verbs() {
        let min = Some(ActionKind::MinimizeApp { app: id("notepad") });
        for t in [
            "сверни блокнот",
            "свернуть блокнот",
            "сверни-ка блокнот",
            "minimize notepad",
        ] {
            assert_eq!(kind_of(t), min, "{t}");
        }
        let max = Some(ActionKind::MaximizeApp { app: id("notepad") });
        for t in [
            "разверни блокнот",
            "развернуть блокнот",
            "разверни блокнот на весь экран",
            "разверни на весь экран блокнот",
            "maximize notepad",
        ] {
            assert_eq!(kind_of(t), max, "{t}");
        }
        let focus = Some(ActionKind::FocusApp {
            app: id("telegram"),
        });
        for t in [
            "переключись на телеграм",
            "перейди в телеграм",
            "покажи телеграм",
            "switch to telegram",
            "Альфред, переключись на Телеграм",
        ] {
            assert_eq!(kind_of(t), focus, "{t}");
        }
    }

    #[test]
    fn unknown_targets_stay_with_the_brain() {
        for t in [
            "закрой окно",
            "покажи погоду",
            "выключи свет",
            "переключись на что-нибудь",
            "закрой блокнот и калькулятор",
        ] {
            assert!(kind_of(t).is_none(), "{t}");
        }
    }

    #[test]
    fn compound_across_different_verbs() {
        let cat = AppCatalog::builtin();
        let p = parse("открой блокнот и закрой хром", &cat);
        assert_eq!(
            p,
            Some(Parsed {
                kind: ActionKind::OpenApp { app: id("notepad") },
                tail: Some("закрой хром"),
                confidence: 1.0,
            })
        );
        let p = parse("закрой хром, потом открой блокнот", &cat);
        assert_eq!(
            p,
            Some(Parsed {
                kind: ActionKind::CloseApp { app: id("chrome") },
                tail: Some("открой блокнот"),
                confidence: 1.0,
            })
        );
        let p = parse("сверни телеграм и переключись на блокнот", &cat);
        assert_eq!(
            p,
            Some(Parsed {
                kind: ActionKind::MinimizeApp {
                    app: id("telegram")
                },
                tail: Some("переключись на блокнот"),
                confidence: 1.0,
            })
        );
    }

    #[test]
    fn simple_open_without_tail() {
        let cat = AppCatalog::builtin();
        for t in [
            "открой блокнот",
            "Альфред, открой Блокнот!",
            "запусти notepad.exe",
            "открой C:\\Windows\\notepad.exe",
            "open notepad",
            "открой блокнот пожалуйста",
        ] {
            assert_eq!(open(t, &cat), (notepad(), None), "{t}");
        }
    }

    #[test]
    fn tail_after_connectors() {
        let cat = AppCatalog::builtin();
        assert_eq!(
            open("открой блокнот и потом напиши привет", &cat),
            (notepad(), Some("напиши привет"))
        );
        assert_eq!(
            open("открой блокнот и напиши привет", &cat),
            (notepad(), Some("напиши привет"))
        );
        assert_eq!(
            open("открой блокнот, потом сверни всё", &cat),
            (notepad(), Some("сверни всё"))
        );
        assert_eq!(
            open("Открой Блокнот и потом Ёлку нарисуй", &cat),
            (notepad(), Some("Ёлку нарисуй"))
        );
    }

    #[test]
    fn yo_in_target_keeps_tail_correct() {
        let mut cat = AppCatalog::builtin();
        if let Some(id) = AppId::new("tree") {
            cat.add(id.clone(), &["ёлка"]);
            assert_eq!(
                open("ОТКРОЙ ЁЛКУ".replace("ЁЛКУ", "ЁЛКА").as_str(), &cat),
                (id.clone(), None)
            );
            assert_eq!(
                open("Открой Ёлка И ПОТОМ Ёлку нарисуй", &cat),
                (id, Some("Ёлку нарисуй"))
            );
        }
    }

    #[test]
    fn unknown_or_multi_target_is_none() {
        let cat = AppCatalog::builtin();
        for t in [
            "открой блокнот и калькулятор",
            "открой непонятнуюштуку",
            "как дела",
            "",
            "   ",
            "открой",
        ] {
            assert!(parse(t, &cat).is_none(), "{t:?}");
        }
    }

    #[test]
    fn long_random_sentences_do_not_panic() {
        let cat = AppCatalog::builtin();
        let words = [
            "открой",
            "Ёлка",
            "и",
            "потом",
            ",",
            "блокнот",
            "ЁЁ",
            "затем",
            "пожалуйста",
            "\\",
            ".exe",
            "а",
        ];
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        for _ in 0..200 {
            let mut s = String::new();
            while s.chars().count() < 200 {
                seed = seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let idx = usize::try_from(seed >> 33).unwrap_or(0) % words.len();
                s.push_str(words[idx]);
                s.push(' ');
            }
            let _ = parse(&s, &cat);
        }
    }
}
