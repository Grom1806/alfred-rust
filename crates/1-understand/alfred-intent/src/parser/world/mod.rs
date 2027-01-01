//! Руки в мир в живой фразе: сайты, поиск, чтение страницы, файлы, память, напоминания.
//!
//! «открой ютуб», «найди в гугле котов», «прочитай страницу», «пролистай вниз», «назад»,
//! «найди файл отчёт», «открой папку загрузки», «удали файл …», «запомни что …»,
//! «что ты помнишь про …», «забудь …», «напомни через 10 минут …», «поставь таймер на 5 минут».
//!
//! Глагол и названия сайтов, поисковиков, папок узнаются по звучанию, как у остальных команд
//! (словари `alfred-fuzzy`). Остаток фразы после глагола — текст хозяина: он целиком уходит
//! в [`Target`] и дальше нигде не пишется. Всё, что меняет данные (файлы, память), требует
//! высокой уверенности слуха, как закрытие окна.

use alfred_domain::{ActionKind, Target, WaitOp, WebBrowser, WebEngine, WebScroll, WebTabOp};

pub(crate) mod draw;
mod helpers;
mod inside;
mod moving;
mod own_player;
pub(super) mod own_window;
mod paper;
pub(in crate::parser) mod player;
mod results;
mod system;
pub(in crate::parser) mod talk;
mod timers;
mod verbs;
mod words;
use alfred_fuzzy::Lexicon;
pub(super) use helpers::duration;
pub(crate) use helpers::number_token;
pub(in crate::parser) use helpers::{ClockTime, clock_time, ordinal_gen, strip_lead, unit_secs};
use helpers::{by_morning, eq_fold_words, is_in, join, restore_of, split_words};
pub use helpers::{clock_said, names_time};
pub use system::asks_to_switch;
pub(in crate::parser) use system::{PC, hides_all};
use verbs::after_reminder;
pub(in crate::parser) use verbs::names_deed;
pub(in crate::parser) use words::Words;
use words::{
    BROWSERS, FILE_MARKS, FOLDER_MARKS, MORE_INSIDE, PAGE_PLACE, PAGE_WORDS, PREPS, READ_FILLERS,
    SCROLL_WORDS, SITE_MARKS, TAB_WORDS, THIS_PAGE, VERY_TOP, Verb, WORD_ITSELF,
};

use super::own_words::split_told;
use super::parts::asks;
use super::row::holds_verb;
use super::settings::NUMBER_WORDS;
use super::{MIN_CONFIDENCE_ACT, MIN_CONFIDENCE_CLOSE, Parser, word};
use crate::Parsed;
use crate::command::{PRESS_WORDS, strip_ka, strip_polite};
use crate::compound::is_known_verb;
use crate::normalize::{eq_fold, split_word, trim_edges};
use crate::sites::{SITES, site_url};
pub(super) use results::is_go_back;

/// Слово с таким сходством по звучанию принимается; ниже — незнакомое.
const MIN_WORD_SIMILARITY: f32 = 0.8;
/// Самый длинный текст хозяина в одной просьбе (запомнить, искать), символов.
const MAX_TEXT_CHARS: usize = 500;
/// Самое длинное имя новой папки, символов.
const MAX_FOLDER_NAME_CHARS: usize = 100;
/// Самая длинная просьба о таймере: сутки.
const MAX_TIMER_SECS: u32 = 86_400;
/// Сколько слов ждём в цели «нажми … на странице».
const MAX_CLICK_WORDS: usize = 6;

/// «В самый низ», «в начало страницы»: прокрутка без глагола. Без «самый» и «страницы» это ответ на
/// другой вопрос, а не просьба.
fn scroll_alone(phrase: &str, more: bool) -> Option<WebScroll> {
    let (words, n) = split_words::<5>(strip_polite(phrase)).filter(|_| !more)?;
    let mut dir = None;
    for w in &words[..n] {
        if is_in(w, VERY_TOP) {
            dir = Some(WebScroll::Top);
            continue;
        }
        let (to, _) = SCROLL_WORDS.iter().find(|(_, forms)| is_in(w, forms))?;
        dir = to.or(dir);
    }
    dir.filter(|_| {
        words[..n]
            .iter()
            .any(|w| is_in(w, &["самый", "самого", "страницы", "страницу"]))
    })
}

/// Слова, которыми показывают на то, что видно или было в разговоре.
pub(in crate::parser) const POINTING: &[&str] = &[
    "это",
    "этот",
    "эта",
    "эту",
    "эти",
    "этого",
    "этой",
    "этом",
    "этим",
    "его",
    "него",
    "ее",
    "нее",
    "их",
    "нем",
    "ней",
    "них",
];

/// «Удали эту папку», «запомни его», «напомни об этом через час»: что имеется в виду, коду не
/// видно, это знает мозг.
fn about_unnamed(kind: &ActionKind) -> bool {
    let only = |said: &Target| {
        let mut words = said.as_str().split_whitespace().map(trim_edges);
        let about = |w: &str| is_in(w, &["о", "об", "обо", "про", "все"]);
        words.clone().any(|w| is_in(w, POINTING)) && words.all(|w| is_in(w, POINTING) || about(w))
    };
    match kind {
        ActionKind::Remember { text }
        | ActionKind::Remind { text, .. }
        | ActionKind::RemindAt { text, .. }
        | ActionKind::Recall { query: text } => only(text),
        // «Забудь это» о последнем сказанном, это код знает сам.
        ActionKind::Forget { query } => {
            only(query) && !is_in(query.as_str(), &["это", "этом", "эту"])
        }
        ActionKind::OpenFile { query, .. }
        | ActionKind::FindFile { query }
        | ActionKind::DeleteFile { query }
        | ActionKind::RenameFile { query, .. }
        | ActionKind::CopyFile { query, .. }
        | ActionKind::MoveFile { query, .. } => {
            is_in(trim_edges(split_word(query.as_str()).0), POINTING)
        }
        _ => false,
    }
}

impl Parser {
    /// Слова фразы срезами и их границы в `self.spans`.
    pub(in crate::parser) fn index_spans(&mut self, text: &str) {
        self.spans.clear();
        for raw in text.split_whitespace() {
            let w = crate::normalize::trim_edges(raw);
            if !w.is_empty() {
                let start = w.as_ptr() as usize - text.as_ptr() as usize;
                self.spans.push((start, start + w.len()));
            }
        }
    }

    /// Глагол «в мир»: точный или по звучанию.
    pub(in crate::parser::world) fn world_verb(&mut self, w: &str) -> Option<(Verb, f32)> {
        let w = strip_ka(trim_edges(w));
        let m = self.world.verbs.best(&[w])?;
        (m.words_used == 1 && m.score >= MIN_WORD_SIMILARITY).then_some((m.value, m.score))
    }

    /// Слово целиком совпало с записью словаря: значение и сходство.
    pub(in crate::parser::world) fn world_lookup<T: Copy>(
        lex: &mut Lexicon<T>,
        words: &[&str],
    ) -> Option<(T, f32)> {
        let m = lex.best(words)?;
        (m.start == 0 && m.words_used == words.len() && m.score >= MIN_WORD_SIMILARITY)
            .then_some((m.value, m.score))
    }

    /// «Нажми … на странице»: ссылка или кнопка в Chrome. Разбирается до «рук» окна,
    /// которые проглотили бы слова «на странице» как часть имени кнопки.
    pub(super) fn web_click<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        self.index_spans(text);
        let n = self.spans.len();
        let mut i = 0;
        while i < n.min(2) && self.is_noise(word(text, &self.spans[i])) {
            i += 1;
        }
        let verb = strip_ka(word(text, self.spans.get(i)?));
        if !PRESS_WORDS.iter().any(|p| eq_fold(verb, p)) {
            return None;
        }
        let from = |k: usize| self.spans.get(k).map_or(text.len(), |s| s.0);
        let rest = &text[from(i + 1)..];
        let (body, tail) = self.world_split(rest);
        let body = strip_polite(body);
        let place = ["странице", "сайте", "страничке"];
        let (head, after) = split_word(body);
        let target = if is_in(head, &["на", "в"]) {
            let (marker, name) = split_word(after);
            (is_in(marker, &place) && !name.is_empty()).then_some(name)
        } else {
            None
        }
        .or_else(|| {
            // «нажми Войти на странице»: место в конце.
            let (words, count) = split_words::<{ MAX_CLICK_WORDS + 2 }>(body)?;
            let [.., prep, place_word] = words.get(..count)? else {
                return None;
            };
            (is_in(prep, &["на", "в"]) && is_in(place_word, &place) && count > 2).then(|| {
                let end = body.rfind(prep).unwrap_or(body.len());
                trim_edges(&body[..end])
            })
        })?;
        if target.is_empty() || target.split_whitespace().count() > MAX_CLICK_WORDS {
            return None;
        }
        Some(Parsed {
            kind: ActionKind::ClickText {
                text: Target::new(target),
            },
            tail,
            confidence: 1.0,
        })
    }

    /// «Открой ютуб в эдже», «в фаерфоксе найди в гугле котов»: выбор браузера отдельным
    /// действием, остальная фраза продолжением. Только если остаток сам разбирается как действие
    /// над сайтом: «открой хром» и «закрой эдж» остаются программами.
    pub(super) fn in_browser<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        let text = strip_polite(text);
        self.index_spans(text);
        let n = self.spans.len();
        if n < 3 {
            return None;
        }
        let spans = self.spans.clone();
        let w = |k: usize| word(text, &spans[k]);
        let browser_at = |from: usize, len: usize| -> Option<WebBrowser> {
            let name = &text[spans[from].0..spans[from + len - 1].1];
            BROWSERS
                .iter()
                .find_map(|(b, forms)| forms.iter().any(|f| eq_fold_words(name, f)).then_some(*b))
        };
        // «… в эдже»: предлог и название в конце.
        for len in [2, 1] {
            if n < len + 2 {
                continue;
            }
            let prep = n - len - 1;
            if !is_in(w(prep), &["в", "во"]) {
                continue;
            }
            if let Some(b) = browser_at(prep + 1, len) {
                let head = trim_edges(&text[..spans[prep].0]);
                if self.is_web_phrase(head) {
                    return Some(Parsed {
                        kind: ActionKind::UseBrowser { browser: b },
                        tail: Some(head),
                        confidence: 1.0,
                    });
                }
            }
        }
        // «в эдже открой …»: предлог и название в начале (после обращения).
        let mut i = 0;
        while i < n.min(2) && self.is_noise(w(i)) {
            i += 1;
        }
        for len in [2, 1] {
            if n < i + len + 2 || !is_in(w(i), &["в", "во"]) {
                continue;
            }
            if let Some(b) = browser_at(i + 1, len) {
                let rest = trim_edges(&text[spans[i + len].1..]);
                if self.is_web_phrase(rest) {
                    return Some(Parsed {
                        kind: ActionKind::UseBrowser { browser: b },
                        tail: Some(rest),
                        confidence: 1.0,
                    });
                }
            }
        }
        None
    }

    /// Разбирается ли фраза целиком как одно действие над сайтом или вкладкой.
    pub(in crate::parser::world) fn is_web_phrase(&mut self, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        let p = self.web_click(text).or_else(|| self.world(text));
        p.is_some_and(|p| {
            p.tail.is_none()
                && matches!(
                    p.kind,
                    ActionKind::OpenSite { .. }
                        | ActionKind::WebSearch { .. }
                        | ActionKind::OpenResult { .. }
                        | ActionKind::ReadPage
                        | ActionKind::WebBack
                        | ActionKind::WebScroll { .. }
                        | ActionKind::ClickText { .. }
                        | ActionKind::WebTab { .. }
                        | ActionKind::FindOnPage { .. }
                )
        })
    }

    /// Граница действия: сильные связки и « и » перед известным глаголом.
    ///
    /// Глагол после « и » узнаётся и по слуху («найде»), но только уверенно: «и собак» — не действие.
    pub(in crate::parser::world) fn world_split<'a>(
        &mut self,
        rest: &'a str,
    ) -> (&'a str, Option<&'a str>) {
        self.split_where(rest, |_| false)
    }

    /// То же, но новую просьбу начинает и слово, которое признал `more`.
    fn split_where<'a>(
        &mut self,
        rest: &'a str,
        more: impl Fn(&str) -> bool,
    ) -> (&'a str, Option<&'a str>) {
        let verbs = &mut self.world.verbs;
        split_told(rest, true, &mut |w| {
            more(w)
                || is_known_verb(w)
                || crate::spoken::is_command_verb(w)
                || verbs
                    .best(&[strip_ka(trim_edges(w))])
                    .is_some_and(|m| m.words_used == 1 && m.score >= MIN_CONFIDENCE_CLOSE)
        })
    }

    /// Разбирает просьбы «в мир». `None` — фраза не про них.
    pub(super) fn world<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        self.index_spans(text);
        let n = self.spans.len();
        let mut i = 0;
        while i < n.min(2) && self.is_noise(word(text, &self.spans[i])) {
            i += 1;
        }
        let first = word(text, self.spans.get(i)?);
        let from = |s: &Self, k: usize| s.spans.get(k).map_or(text.len(), |sp| sp.0);
        // Фразы без глагола: «назад», «что ты помнишь про …», «что на странице», «таймер на …».
        if let Some(p) = self.phrase_without_verb(text, i, first) {
            return Some(p);
        }
        // Поставленные таймеры и напоминания: слова вокруг глагола решают, об этом ли речь.
        let (head, tail) = self.world_split(&text[from(self, i)..]);
        // Настоящие переключатели: Wi-Fi, Bluetooth, яркость внешнего монитора, плеер, наушники.
        let asked = strip_polite(head);
        if let Some(cmd) = system::toggle_of(asked)
            .or_else(|| player::player_of(asked))
            .or_else(|| player::seek_of(asked))
        {
            return Some(Parsed {
                kind: ActionKind::SetSetting(cmd),
                tail,
                confidence: 1.0,
            });
        }
        if let Some(op) = own_player::own_player_of(asked) {
            return Some(Parsed {
                kind: ActionKind::OwnPlayer { op },
                tail,
                confidence: 1.0,
            });
        }
        if let Some(op) = own_window::own_window_of(asked) {
            return Some(Parsed {
                kind: ActionKind::OwnWindow { op: Box::new(op) },
                tail,
                confidence: 1.0,
            });
        }
        // Системные места и питание: слова вокруг глагола решают, об этом ли речь.
        if let Some(op) = system::system_of(strip_polite(head)) {
            return Some(Parsed {
                kind: ActionKind::System { op },
                tail,
                confidence: 1.0,
            });
        }
        if timers::asks_reminders(strip_polite(head)) {
            return Some(Parsed {
                kind: ActionKind::Wait {
                    op: Box::new(WaitOp::Agenda),
                },
                tail,
                confidence: 1.0,
            });
        }
        let clock = strip_polite(head);
        if let Some(op) = timers::timers_of(clock)
            .or_else(|| timers::watch_of(clock).map(alfred_domain::TimersOp::Watch))
        {
            return Some(Parsed {
                kind: ActionKind::Timers { op },
                tail,
                confidence: 1.0,
            });
        }
        let (verb, vconf) = self.world_verb(first)?;
        let rest = &text[from(self, i + 1)..];
        // «Найди файл договор и пришли мне его дату»: вторую просьбу делает мозг, и без этого она
        // становилась частью названия.
        let named = matches!(verb, Verb::Open | Verb::Find | Verb::Remember);
        let (body, tail) = self.split_where(rest, |w| named && asks(w));
        let body = strip_polite(body);
        if verb == Verb::Remember && paper::not_a_fact(is_in(first, &["запиши"]), body) {
            return None;
        }
        let (kind, conf) = match after_reminder(verb, body) {
            Some(body) => Self::remind_of(&body)?,
            None => self.by_verb(verb, body)?,
        };
        if about_unnamed(&kind) {
            return None;
        }
        let confidence = vconf.min(conf);
        let need = if kind.changes_data() {
            MIN_CONFIDENCE_CLOSE
        } else {
            MIN_CONFIDENCE_ACT
        };
        (confidence >= need).then_some(Parsed {
            kind,
            tail,
            confidence,
        })
    }

    /// Программа для рисунка: известные названия, затем каталог установленных.
    pub(in crate::parser::world) fn draw_app(
        &mut self,
        phrase: &str,
    ) -> Option<alfred_domain::AppId> {
        draw::spoken_app(phrase).or_else(|| self.resolve_app(phrase))
    }

    /// Фразы, начинающиеся не с глагола «в мир».
    pub(in crate::parser::world) fn phrase_without_verb<'a>(
        &mut self,
        text: &'a str,
        at: usize,
        first: &str,
    ) -> Option<Parsed<'a>> {
        let from = self.spans.get(at)?.0;
        let phrase = &text[from..];
        let (head, rest) = split_word(phrase);
        let (rest, tail) = self.world_split(rest);
        let rest = strip_polite(rest);
        let kind = if (eq_fold(trim_edges(head), "назад") && rest.is_empty())
            || results::back_to_results(head, rest)
        {
            ActionKind::WebBack
        } else if let Some(k) = inside::inside_of(&format!("{head} {rest}")) {
            k
        } else if draw::is_draw_verb(head) {
            draw::draw_of(rest, &mut |p| self.draw_app(p))?
        } else if let Some(k) = draw::make_of(head, rest, &mut |p| self.draw_app(p)) {
            k
        } else if let Some(dir) = scroll_alone(&text[from..], tail.is_some()) {
            ActionKind::WebScroll { dir }
        } else if let Some(k) = Self::previous_page(head, rest) {
            k
        } else if let Some(k) = Self::tab_phrase(head, rest) {
            k
        } else if let Some(k) = self.close_site(head, rest) {
            k
        } else if eq_fold(trim_edges(first), "что") {
            self.question(rest)?
        } else if eq_fold(trim_edges(first), "таймер") {
            Self::timer_of(rest)?
        } else if is_in(first, &["будильник", "будильника"]) && !holds_verb(rest)
        {
            // «Будильник на семь тридцать»: как «поставь будильник …». «Будильник на девять отмени»
            // просит о другом.
            self.by_verb(Verb::SetTimer, &format!("{head} {rest}"))?.0
        } else {
            return None;
        };
        Some(Parsed {
            kind,
            tail,
            confidence: 1.0,
        })
    }

    /// «Закрой ютуб», «закрой вкладку с ютубом», «закрой сайт хабр»: вкладка сайта, а не браузер.
    /// Если так зовётся и своя программа, это просьба о ней, а по слову «вкладка» или «сайт» о
    /// вкладке: что из двух открыто, видит исполнитель. Закрытие, поэтому слух нужен уверенный.
    pub(in crate::parser::world) fn close_site(
        &mut self,
        head: &str,
        rest: &str,
    ) -> Option<ActionKind> {
        if !is_in(head, &["закрой", "закройте", "закрыть"]) {
            return None;
        }
        let (words, n) = split_words::<5>(rest)?;
        let name = words[..n]
            .iter()
            .filter(|w| !is_in(w, TAB_WORDS) && !is_in(w, SITE_MARKS) && !is_in(w, &["с", "со"]))
            .copied()
            .collect::<Vec<_>>();
        let (index, score) = Self::world_lookup(&mut self.world.sites, &name)?;
        if score < MIN_CONFIDENCE_CLOSE {
            return None;
        }
        if name.len() == n
            && let Some(app) = self.app_of_site(&SITES[index])
            // Программа сама браузер («яндекс»): с ней ушли бы все вкладки, речь об одной.
            && !alfred_domain::is_browser(app.as_str())
        {
            return Some(ActionKind::CloseApp { app });
        }
        Some(ActionKind::WebTab {
            op: WebTabOp::CloseSite(Target::new(&SITES[index].words.join(","))),
        })
    }
}
