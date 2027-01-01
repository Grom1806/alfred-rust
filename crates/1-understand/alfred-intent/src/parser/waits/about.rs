//! Вопросы об ожиданиях и отмена выключения: «чего ты ждёшь?», «не выключай».

use super::words::{
    ALL_WORDS, CLOSED, DOWNLOAD_NOUN, DOWNLOADED, ENDS, FILE_WORDS, FILLER, INSTALL_NOUN,
    INSTALLED, OPENED, Word, any, joined, starts_deed,
};
use crate::parser::world::PC;
use crate::parser::{Parser, number_token};
use crate::spoken;
use alfred_domain::{AppId, Target, WaitOp, WaitPick};

impl Parser {
    /// «Чего ты ждёшь?», «не жди», «отмени ожидание загрузки». `Some(None)` — об этом, но неясно.
    #[allow(clippy::option_option)]
    pub(super) fn about_waits(&mut self, words: &[Word<'_>]) -> Option<Option<WaitOp>> {
        const WAIT: &[&str] = &["ждешь", "ожидаешь", "жди", "ждать", "ожидай", "дожидайся"];
        const NOUN: &[&str] = &["ожидание", "ожидания", "ожиданий"];
        const STOP: &[&str] = &["отмени", "отменить", "убери", "сними", "сбрось", "удали"];
        const NEVER: &[&str] = &["перестань", "хватит", "прекрати", "не", "незачем"];
        const ASK: &[&str] = &["чего", "что", "кого", "какие", "покажи", "перечисли"];
        const AROUND: &[&str] = &[
            "ты",
            "сейчас",
            "еще",
            "больше",
            "надо",
            "нужно",
            "уже",
            "там",
            "у",
            "тебя",
            "меня",
            "мне",
            "мои",
            "есть",
            "альфред",
            "пожалуйста",
            "ну",
            "а",
            "пока",
            "когда",
        ];
        let has = |list: &[&str]| words.iter().any(|w| any(w, list));
        let (verb, noun) = (has(WAIT), has(NOUN));
        if !verb && !noun {
            return None;
        }
        let stop = (verb && has(NEVER)) || (noun && has(STOP));
        let left: Vec<&Word<'_>> = words
            .iter()
            .filter(|w| ![WAIT, NOUN, NEVER, AROUND].iter().any(|l| any(w, l)))
            .filter(|w| !any(w, if stop { STOP } else { ASK }))
            .collect();
        if !stop {
            // «Подожди» и «жди пять минут» — другое.
            return (left.is_empty() && has(ASK)).then_some(Some(WaitOp::List));
        }
        let only = |lists: &[&[&str]]| {
            !left.is_empty() && left.iter().all(|w| lists.iter().any(|l| any(w, l)))
        };
        let pick = if left.is_empty() {
            if noun && has(&["ожидания"]) {
                WaitPick::All
            } else {
                WaitPick::Last
            }
        } else if only(&[ALL_WORDS, &["ничего"]]) {
            WaitPick::All
        } else if only(&[
            DOWNLOADED,
            DOWNLOAD_NOUN,
            FILE_WORDS,
            &["загрузку", "скачивания", "закачку"],
        ]) {
            WaitPick::Download
        } else if only(&[INSTALLED, INSTALL_NOUN, &["установки"], ENDS]) {
            WaitPick::Install
        } else {
            let name: Vec<&Word<'_>> = left
                .into_iter()
                .filter(|w| !any(w, CLOSED) && !any(w, OPENED) && !any(w, FILLER))
                .collect();
            let app: Option<AppId> = self.resolve_app(&joined(&name));
            return Some(app.map(|a| WaitOp::Cancel(WaitPick::App(a))));
        };
        Some(Some(WaitOp::Cancel(pick)))
    }
}

/// «Отмени напоминание про таблетки», «хватит напоминать о враче». Пустые слова: не сказано, о
/// каком. «Отмени все напоминания» и таймеры разбираются отдельно.
pub(super) fn reminder_off(words: &[Word<'_>]) -> Option<WaitPick> {
    const STOP: &[&str] = &[
        "отмени",
        "отмените",
        "отменить",
        "убери",
        "сними",
        "сбрось",
        "удали",
        "отключи",
        "выключи",
    ];
    const NOUN: &[&str] = &["напоминание", "напоминания", "будильник", "будильники"];
    const NEVER: &[&str] = &["не", "хватит", "перестань", "прекрати"];
    const REMIND: &[&str] = &["напоминай", "напоминайте", "напоминать"];
    const AROUND: &[&str] = &[
        "мне",
        "мое",
        "мои",
        "мой",
        "это",
        "больше",
        "надо",
        "нужно",
        "пожалуйста",
        "про",
        "о",
        "об",
        "обо",
        "насчет",
        "что",
        "чтобы",
    ];
    let words = &words[words
        .iter()
        .take_while(|w| spoken::is_lead(&w.folded))
        .count()..];
    // «Будильник на девять отмени»: глагол в конце.
    let turned: Vec<Word<'_>>;
    let words = match words {
        [noun, which @ .., stop] if any(noun, NOUN) && any(stop, STOP) && is_which(which) => {
            turned = [stop, noun].into_iter().chain(which).cloned().collect();
            &turned
        }
        _ => words,
    };
    let (first, rest) = words.split_first()?;
    // «Отмени про цветы»: отменяют назначенное, а о цветах бывает только напоминание.
    if any(first, &["отмени", "отмените", "отменить"])
        && let [about, named @ ..] = rest
        && any(about, &["про", "насчет"])
        && !named.is_empty()
        && !named
            .iter()
            .any(|w| any(w, ALL_WORDS) || any(w, &["и", "а", "не"]))
    {
        return Some(WaitPick::Reminder(Target::new(&joined(
            &named.iter().collect::<Vec<_>>(),
        ))));
    }
    let object = if any(first, STOP) {
        NOUN
    } else if any(first, NEVER) || any(first, &["больше"]) && rest.iter().any(|w| any(w, NEVER))
    {
        REMIND
    } else {
        return None;
    };
    let at = rest.iter().position(|w| any(w, object))?;
    if rest[..at].iter().any(|w| !any(w, AROUND) && !any(w, NEVER)) {
        return None;
    }
    let about = &rest[at + 1..];
    // «… и открой блокнот» уже вторая просьба, «все напоминания» отдельная.
    let second = (1..about.len()).any(|i| any(&about[i - 1], &["и"]) && starts_deed(about, i));
    if second || words.iter().any(|w| any(w, ALL_WORDS)) {
        return None;
    }
    let named: Vec<&Word<'_>> = about.iter().filter(|w| !any(w, AROUND)).collect();
    Some(WaitPick::Reminder(Target::new(&joined(&named))))
}

/// Сказано ли этим только, какое напоминание: время или «про воду». В «будильник в семь свет выключи»
/// выключают свет, а не будильник.
fn is_which(words: &[Word<'_>]) -> bool {
    const ABOUT: &[&str] = &["про", "о", "об", "обо", "насчет"];
    const TIME: &[&str] = &[
        "мой",
        "мое",
        "мои",
        "этот",
        "это",
        "на",
        "в",
        "во",
        "сегодня",
        "завтра",
        "послезавтра",
        "утро",
        "утра",
        "утром",
        "дня",
        "вечер",
        "вечера",
        "вечером",
        "ночи",
        "ночью",
        "час",
        "часа",
        "часов",
        "минут",
        "пожалуйста",
    ];
    let time =
        |w: &Word<'_>| any(w, TIME) || number_token(w.said).is_some() || w.said.contains(':');
    words.first().is_some_and(|w| any(w, ABOUT)) || words.iter().all(time)
}

/// «Не выключай», «передумал, не надо перезагружать компьютер». Каждое слово знакомо: «не
/// выключай звук» о другом.
pub(super) fn calls_off_power(words: &[Word<'_>]) -> bool {
    const VERBS: &[&str] = &[
        "выключай",
        "выключайте",
        "выключать",
        "выключайся",
        "выключаться",
        "перезагружай",
        "перезагружайте",
        "перезагружать",
        "перезагружайся",
        "перезагружаться",
    ];
    const AROUND: &[&str] = &[
        "не",
        "надо",
        "нужно",
        "уже",
        "больше",
        "пока",
        "я",
        "передумал",
        "передумала",
    ];
    let no = words.iter().position(|w| any(w, &["не"]));
    let verb = words.iter().position(|w| any(w, VERBS));
    matches!((no, verb), (Some(no), Some(verb)) if no < verb)
        && words
            .iter()
            .all(|w| any(w, VERBS) || any(w, AROUND) || any(w, PC) || spoken::is_lead(&w.folded))
}
