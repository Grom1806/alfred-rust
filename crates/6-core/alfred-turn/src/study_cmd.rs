//! «Хватит учиться» и «учись без меня»: слово хозяина об уроках, которые идут, пока его нет.
//! Запоминается в папке карт, поэтому действует и для другого процесса, и после перезапуска.

use alfred_desktop::Desktop;
use alfred_domain::TurnEvent;
use alfred_exec::{Clock, IntentLog};

use crate::engine::TurnEngine;
use crate::input::{TurnInput, TurnReply};
use crate::own_name::is_own_name;

/// Не меняют смысла: выбрасываются. «Без меня» и «сам» сверяются до этого.
const FILLER: &[&str] = &["пожалуйста", "больше", "сам", "без", "меня", "программам"];
const LEARN: &[&str] = &["учиться", "обучаться", "учебу", "обучение"];

/// Ответ на запрет: одна фраза для голоса и для письма.
pub const STUDY_OFF: &str = "Больше не учусь без вас. Скажите «учись без меня», когда снова можно.";
/// Запрет не записался, и урок мог бы начаться снова.
pub const STUDY_UNSAVED: &str = "Не смог это записать, повторите, пожалуйста.";

/// Голое слово остановки: что оно об учёбе, видно только по идущему уроку.
fn bare_stop(text: &str) -> bool {
    let low = text.to_lowercase();
    let mut words = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !is_own_name(w));
    matches!(words.next(), Some("хватит" | "стоп")) && words.next().is_none()
}

/// Что хозяин сказал об учёбе без него: `true` учись, `false` хватит. Узнаётся только фраза целиком:
/// «хватит учиться играть» это другое.
fn study_word(text: &str) -> Option<bool> {
    let low = text.to_lowercase().replace('ё', "е");
    let mut words: Vec<&str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !is_own_name(w))
        .collect();
    let alone = words.contains(&"сам") || words.windows(2).any(|w| w == ["без", "меня"]);
    words.retain(|w| !FILLER.contains(w));
    match words[..] {
        ["не", "учись" | "обучайся"] => Some(false),
        [
            "хватит" | "перестань" | "прекрати" | "прекращай" | "останови",
            what,
        ]
        | ["не", "надо" | "нужно", what] => LEARN.contains(&what).then_some(false),
        ["учись" | "обучайся"] | ["можешь", "учиться" | "обучаться"] => {
            alone.then_some(true)
        }
        _ => None,
    }
}

/// «Научись пользоваться фотошопом»: слова о программе.
fn program_to_learn(text: &str) -> Option<String> {
    const START: [&str; 7] = [
        "научись пользоваться ",
        "научись работать в ",
        "научись работать с ",
        "научись работать ",
        "научись программе ",
        "выучи программу ",
        "освой ",
    ];
    let low = text.to_lowercase().replace('ё', "е");
    let words: Vec<&str> = low
        .trim_end_matches(['?', '.', '!'])
        .split_whitespace()
        .map(|w| w.trim_matches(','))
        .filter(|w| !w.is_empty() && *w != "пожалуйста" && !is_own_name(w))
        .collect();
    let said = words.join(" ");
    let rest = START.iter().find_map(|s| said.strip_prefix(s))?;
    let kinds = ["программой ", "программу ", "приложением "];
    let rest = (kinds.iter().find_map(|k| rest.strip_prefix(k))).unwrap_or(rest);
    let here = matches!(
        rest,
        "этой программой" | "этим приложением" | "эту программу"
    );
    Some(
        if here {
            "этой программе"
        } else {
            rest
        }
        .to_owned(),
    )
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Уроки по слову хозяина идут в этом процессе: «научись пользоваться …» есть кому исполнить.
    #[must_use]
    pub const fn with_lessons(mut self, on: bool) -> Self {
        self.leaves.lessons = on;
        self
    }

    /// «Научись пользоваться …». Урок потом, когда хозяин отойдёт. `None`: не об этом, или такой
    /// программы нет: ответит мозг.
    pub(crate) fn learn_command(&mut self, input: TurnInput<'_>) -> Option<TurnReply> {
        if !self.leaves.lessons || !Self::is_owner(input.origin) {
            return None;
        }
        let words = program_to_learn(input.text)?;
        let app = self.app_by_words(&words)?;
        let name = self.parser.catalog().display(&app);
        let name = name.unwrap_or(app.as_str()).to_owned();
        if !alfred_app_maps::teachable(&app) {
            let text = format!(
                "В «{name}» ваши личные данные, уроков там не веду. Приёмы запоминаю из дел, о \
                 которых вы просите."
            );
            return Some(self.plain_reply(input, &text));
        }
        let maps = self.exec.map_store()?;
        // Эта просьба новее прежнего «хватит».
        let saved = maps.ask_study(&app).and_then(|()| maps.allow_study(true));
        let text = if saved.is_ok() {
            format!(
                "Научусь пользоваться «{name}». Закройте её, если открыта: начну на своём пустом \
                 листе, когда вас десять минут не будет за компьютером. Тронете мышь или скажете \
                 «хватит», сразу остановлюсь."
            )
        } else {
            STUDY_UNSAVED.to_owned()
        };
        Some(self.plain_reply(input, &text))
    }

    /// Запомнить слово хозяина об учёбе без него. `None`: фраза не об этом.
    pub(crate) fn study_command(&mut self, input: TurnInput<'_>) -> Option<TurnReply> {
        // Только сам хозяин: ни мозг, ни чужой текст этого запрета не снимают и не ставят.
        if !Self::is_owner(input.origin) {
            return None;
        }
        let maps = self.exec.map_store()?;
        let (saved, on) = if bare_stop(input.text) {
            (maps.halt_study()?, false)
        } else {
            let on = study_word(input.text)?;
            (maps.allow_study(on), on)
        };
        let text = match (saved, on) {
            (Err(_), _) => STUDY_UNSAVED,
            (Ok(()), false) => STUDY_OFF,
            (Ok(()), true) => "Хорошо, запрет снят: без вас учиться можно.",
        };
        let turn = self.ids.turn();
        Some(TurnReply {
            text: text.to_owned(),
            events: vec![
                TurnEvent::Started { turn, chars: 0 },
                TurnEvent::Finished { turn },
            ],
            tail: None,
            needs_brain: false,
            pending_consent: None,
            page: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{program_to_learn, study_word};

    #[test]
    fn a_program_is_named_by_the_owner() {
        for (said, app) in [
            ("Альфред, научись пользоваться блокнотом!", "блокнотом"),
            ("научись, пожалуйста, работать в фотошопе", "фотошопе"),
            ("научись пользоваться этой программой", "этой программе"),
        ] {
            assert_eq!(program_to_learn(said).as_deref(), Some(app), "{said}");
        }
        for other in [
            "научись",
            "научись играть в шахматы",
            "как научиться работать в excel",
        ] {
            assert_eq!(program_to_learn(other), None, "{other}");
        }
    }

    #[test]
    fn only_a_whole_phrase_about_lessons_counts() {
        for no in [
            "Альфред, хватит учиться!",
            "не учись без меня",
            "прекрати обучение",
        ] {
            assert_eq!(study_word(no), Some(false), "{no}");
        }
        for yes in ["учись без меня", "можешь учиться сам"] {
            assert_eq!(study_word(yes), Some(true), "{yes}");
        }
        for other in [
            "хватит",
            "учись",
            "хватит учиться играть",
            "не учись плохому",
            "без меня",
        ] {
            assert_eq!(study_word(other), None, "{other}");
        }
    }
}
