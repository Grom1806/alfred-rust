//! Помощь слуху: что код понимает без исполнения и из чего собирается словарь горячих слов.

use alfred_desktop::Desktop;
use alfred_domain::ActionKind;
use alfred_exec::{Clock, IntentLog};
use alfred_fuzzy::{HotKind, Hotwords, spoken, verb_words};
use alfred_intent::{
    MIN_CONFIDENCE_ACT, MIN_CONFIDENCE_CLOSE, Parsed, command_words, required_confidence,
    site_word_groups,
};

use crate::TurnEngine;
use crate::early::MAX_CLAUSES;

/// Что код понял из фразы, не исполняя её.
#[derive(Debug, Clone, PartialEq)]
pub enum Probe {
    /// Код фразу не разбирает: дальше мозг.
    Unknown,
    /// Разбирает: первое действие и можно ли его тривиально отменить.
    Known {
        /// Первое действие фразы (`None` для выученного навыка: его план своей формы не имеет).
        kind: Option<ActionKind>,
        /// Обратимо и безобидно (открыть, свернуть), а не закрытие и не необратимое.
        trivial: bool,
        /// Сколько просьб с начала фразы код понял подряд: в «сделай тише и ответь Пете» одну.
        parts: usize,
    },
}

/// Какая пауза до конца фразы допустима для «закрой X».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseEnd {
    /// Короткий путь закрыт: обычные 600 мс.
    No,
    /// У программы консольное окно (терминал): закрытие может пройти без вопроса, пауза средняя.
    Console,
    /// У программы есть видимое окно, имя совпало уверенно: пауза короткая.
    Quick,
}

/// Связки и отрицания: рядом с именем программы словарь съедал их («телеграм и» -> «телеграм»).
const LINKS: &str = "и а но не ни или без кроме потом затем в на с к у о по я он то же ну";

/// Обычные слова, похожие на названия: «ты так» словарь принимал за «тикток», «проверь» за
/// «browser». Верны как есть.
const PLAIN: &str = "ты так мы вы она мне меня тебе тебя это эта эти этот эту все что как где когда \
    кто чем для при под над от до из за бы ли уже еще мой моя мою мое твой наш альфред проверь \
    посмотри прочитай расскажи подскажи подключи отключи отправь скачай удали создай сделай начни \
    останови выбери поменяй";

/// Слова фраз навыка короче этого в словарь не берутся: они слишком общие.
const SKILL_WORD_MIN: usize = 5;

/// Что в фразе осталось после просьбы. Место окна («на втором экране») отдельной просьбой не считается.
fn left_after<'a>(done: &Parsed<'a>) -> Option<&'a str> {
    let rest = done.tail?;
    alfred_intent::window_place(&done.kind, rest).map_or(Some(rest), |place| place.tail)
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Разобрать фразу, ничего не исполняя: годится ли она коду и насколько безобидно действие.
    /// Тот же разбор, что и в ходе, поэтому ответ совпадает с тем, что сделает `handle`.
    pub fn probe(&mut self, text: &str) -> Probe {
        self.sync_apps();
        // Имя окна сказано целиком: как и в ходе, раньше всех прочих толкований.
        let (first, last) = match self.own_window_named(text) {
            Some((own, true)) => (Some(own), None),
            other => (None, other.map(|(own, _)| own)),
        };
        if let Some(p) = first
            .or_else(|| self.parser.parse(text))
            .map(|p| self.own_or_front(p, text))
            .filter(|p| !self.by_guess(p))
            .filter(|p| !self.closes_another_player(&p.kind))
            .or_else(|| self.learned_command(text))
            .or(last)
        {
            let trivial = required_confidence(&p.kind) <= MIN_CONFIDENCE_ACT;
            let parts = 1 + self.known_after(&p);
            return Probe::Known {
                kind: Some(p.kind),
                trivial,
                parts,
            };
        }
        if self.opens_kept(text)
            || self.asks_sign_in(text)
            || crate::mail_code::names_mail(text)
            || crate::my_data::fills(text)
            || self.skill_matches(text)
            || alfred_intent::answers_itself(text)
            || self.exec.memory().is_some_and(|m| m.past(text).is_some())
        {
            return Probe::Known {
                kind: None,
                trivial: false,
                parts: 1,
            };
        }
        Probe::Unknown
    }

    /// Сколько просьб подряд код понимает после первой.
    fn known_after(&mut self, first: &Parsed<'_>) -> usize {
        let mut left = left_after(first);
        for known in 0..MAX_CLAUSES {
            let next = left.and_then(|rest| self.parser.parse(rest));
            let Some(p) = next.filter(|p| !self.by_guess(p)) else {
                return known;
            };
            left = left_after(&p);
        }
        MAX_CLAUSES
    }

    /// Отказ ли это от отчёта о сообщениях: «не надо отчёт», «убери отчёт из расписания».
    pub fn report_off(&mut self, text: &str) -> Option<alfred_intent::ReportOff> {
        self.parser.report_off(text)
    }

    /// Последняя просьба фразы: по ней видно, договорил ли хозяин. «Открой блокнот и напиши …»
    /// кончается текстом, и пауза перед ним ещё не конец.
    pub fn last_clause<'a>(&mut self, text: &'a str) -> &'a str {
        let mut last = text;
        for _ in 0..MAX_CLAUSES {
            let Some(p) = self.parser.parse(last) else {
                break;
            };
            let Some(next) = left_after(&p) else {
                break;
            };
            last = next;
        }
        last
    }

    /// Можно ли ждать конец фразы «закрой X» короче обычного. Только если разбор — закрытие
    /// программы с уверенностью от `MIN_CONFIDENCE_CLOSE`, без продолжения, и у программы СЕЙЧАС
    /// есть видимое окно (готовый список окон, без обхода дерева элементов). Программа в трее без
    /// окон сюда не попадает никогда: её закрытие может завершить процесс. Текстовые условия
    /// (≤3 слов, без отрицания и связки на конце) проверяет вызывающий.
    pub fn close_end(&mut self, text: &str) -> CloseEnd {
        self.sync_apps();
        let Some(p) = self.parser.parse(text) else {
            return CloseEnd::No;
        };
        let ActionKind::CloseApp { app } = &p.kind else {
            return CloseEnd::No;
        };
        if p.tail.is_some() || p.confidence < MIN_CONFIDENCE_CLOSE {
            return CloseEnd::No;
        }
        let desktop = self.exec.desktop();
        let Ok(windows) = desktop.find_app(app) else {
            return CloseEnd::No;
        };
        if windows.is_empty() {
            return CloseEnd::No;
        }
        let console = windows.iter().any(
            |w| matches!(desktop.window_class(*w), Ok(Some(c)) if alfred_desktop::is_console(&c)),
        );
        if console {
            CloseEnd::Console
        } else {
            CloseEnd::Quick
        }
    }

    /// Сколько всего слов, из которых строится словарь (программы, навыки): растёт и падает,
    /// когда индекс установленных или книга навыков меняются. Нужна, чтобы пересобирать
    /// словарь только при изменении.
    pub fn hot_epoch(&self) -> usize {
        self.parser.catalog().extension_len() * 1_000_003
            + self.parser.catalog().ids().count()
            + self.skills_len() * 7919
    }

    /// Наполнить словарь горячих слов тем, что код знает сам: программы, сайты, слова из фраз
    /// навыков. Глаголы просьб только оберегаются. Имена из памяти добавляет вызывающий.
    pub fn fill_hotwords(&self, hot: &mut Hotwords) {
        for v in verb_words() {
            hot.keep(v);
        }
        let plain = LINKS.split(' ').chain(PLAIN.split_whitespace());
        for w in command_words().chain(plain) {
            hot.keep_plain(w);
        }
        for (display, aliases) in self.parser.catalog().word_groups() {
            let mut words: Vec<&str> = aliases.iter().map(AsRef::as_ref).collect();
            let shown = display.unwrap_or_default();
            // Прописные говорят, что читать по буквам («OBS»), а слова каталога строчные.
            let low = shown.to_ascii_lowercase();
            let cased = |w: &str| low.find(w).and_then(|i| shown.get(i..i + w.len()));
            let read: Vec<(&str, String)> = words
                .iter()
                .flat_map(|w| spoken(cased(w).unwrap_or(w)).into_iter().map(|s| (*w, s)))
                .collect();
            if display.is_some() {
                words.push(shown);
            }
            hot.add_spoken(HotKind::App, &words, &read);
        }
        for group in site_word_groups() {
            hot.add(HotKind::Site, group);
        }
        if let Some(book) = self.smart.book.as_ref() {
            for phrase in book.all_phrases() {
                for w in phrase.split_whitespace() {
                    if w.chars().count() >= SKILL_WORD_MIN && w.chars().all(char::is_alphabetic) {
                        hot.add_one(HotKind::Skill, w);
                    }
                }
            }
        }
    }
}
