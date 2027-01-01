//! Нечёткий разбор: фраза с ошибками распознавания («зокрой хроме», «откой блакнот»).
//!
//! Порядок: сначала точный путь ([`crate::parse`], самый быстрый), и только если он не
//! сработал, фонетический: глагол из первых слов, программа из остатка через словарь.
//! Словарь и буферы собираются один раз при создании [`Parser`]; разбор памяти не выделяет,
//! кроме возвращаемого [`AppId`].

use alfred_domain::{ActionKind, AppId, Reversibility};
use alfred_fuzzy::{Lexicon, Lookup, Matcher, VerbId, Verbs, phonetic_key};

use crate::catalog::{AppCatalog, AppListing};
use crate::command::{FILLERS, FULLSCREEN, Verb, strip_ka};
use crate::compound::{looks_imperative, split_with};
use crate::normalize::{eq_fold, trim_edges};
use crate::spoken::{self, Repair};
use crate::{Parsed, parse};

mod apps;
mod day;
#[cfg(test)]
mod extend_tests;
mod finished;
mod fresh;
mod front;
mod hands;
mod install;
mod keys;
mod meant;
mod new_document;
mod own_words;
mod packs;
mod parts;
mod put_off;
mod row;
mod settings;
mod several;
mod sources;
mod tabs;
mod ui;
mod waits;
pub use waits::{ReportOff, is_one_thing, report_wish};
mod world;

pub use day::{fits as day_fits, repeats};
pub use finished::{Finished, finished, rest_after, still_meant};
pub use front::{asks_previous_window, hides_game, window_place};
pub use meant::{FileSaid, asks_inside, asks_to_read, file_said, last_file_asked};
pub use new_document::{NewDocument, new_document};
pub use parts::{
    asks_only, beginnings, conditional, goes_on, only_listens, parts, questions, says_it,
};
pub use put_off::{Due, Share, is_calendar, put_off, shares, time_named};
pub use row::holds_request;
pub use settings::{back_after, turns_unnamed};
pub use sources::{FolderSaid, Need, Source, folders_said, makes_text, sources};

pub use world::draw::{
    about_document, about_whole_screen, asks_refresh, may_want_picture, says_write_down,
    wants_picture,
};
pub(crate) use world::draw::{names_a_thing, spoken_app};
pub(crate) use world::number_token;
pub use world::own_window::{NamedWindow, asks_diary, is_name_word, own_window_named};
pub use world::player::says_go_on;
pub use world::{asks_to_switch, clock_said, names_time};

/// Уверенность, ниже которой закрытие (и всё необратимое) уходит мозгу.
pub const MIN_CONFIDENCE_CLOSE: f32 = 0.85;
/// Уверенность, ниже которой уходит мозгу остальное: открыть, свернуть, развернуть, перейти.
pub const MIN_CONFIDENCE_ACT: f32 = 0.72;

/// Сколько слов цели допускается (окно словаря — три слова).
const MAX_TARGET_WORDS: usize = 3;
/// Похожесть слова на «альфред»/«пожалуйста», с которой оно считается обращением.
const NOISE_SIMILARITY: f32 = 0.8;
/// Короче этого слова не считаются обращением: «да» не «альфред».
const NOISE_MIN_CHARS: usize = 4;
/// Первое слово двусловного глагола («пере ключись») не длиннее этого.
const SPLIT_VERB_MAX_CHARS: usize = 5;
/// Слова-связки между действиями.
const CONNECTORS: &[&str] = &["и", "а", "потом", "затем", "также", "после", "этого"];

/// Нужная уверенность для действия: обратимое безобидное ≥ 0,72, закрытие и необратимое ≥ 0,85.
#[must_use]
pub fn required_confidence(kind: &ActionKind) -> f32 {
    if matches!(
        kind,
        ActionKind::CloseApp { .. }
            | ActionKind::FrontWindow {
                op: alfred_domain::FrontOp::Close
            }
    ) || kind.reversibility() != Reversibility::Reversible
    {
        MIN_CONFIDENCE_CLOSE
    } else {
        MIN_CONFIDENCE_ACT
    }
}

/// Можно ли сделать это по вопросу «можешь …?»: ничего не закрывает, не стирает и не выключает.
fn harmless(kind: &ActionKind) -> bool {
    required_confidence(kind) <= MIN_CONFIDENCE_ACT && !kind.changes_data()
}

/// Разборщик фраз: точный путь, затем нечёткий. Создаётся один раз и переиспользуется.
pub struct Parser {
    catalog: AppCatalog,
    verbs: Verbs,
    lexicon: Lexicon<usize>,
    /// Слова настроек: тема, курсор, мышь, звук (нечёткий поиск по звучанию).
    settings: Lexicon<settings::Word>,
    /// Слова «в мир»: глаголы, поисковики, сайты, папки.
    world: world::Words,
    matcher: Matcher,
    address_key: String,
    polite_key: String,
    key: String,
    glued: String,
    spans: Vec<(usize, usize)>,
    /// Программа последнего разбора, если её имя лишь похоже на сказанное.
    guess: Option<AppId>,
    /// Просьба прямо о программе («открой», «переключись на»), а не «верни» или «покажи».
    direct: bool,
}

impl std::fmt::Debug for Parser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Parser")
            .field("catalog", &self.catalog)
            .field("aliases", &self.lexicon.len())
            .finish_non_exhaustive()
    }
}

impl Default for Parser {
    fn default() -> Self {
        Self::new(AppCatalog::builtin())
    }
}

/// Падежные формы слова для словаря: «хром» → «хрома», «хрому», «хроме», «хромом».
/// Только одно кириллическое слово от четырёх букв; короткие и латиница остаются как есть.
fn case_forms(alias: &str, out: &mut Vec<String>) {
    let n = alias.chars().count();
    if n < 4 || !alias.chars().all(|c| ('а'..='я').contains(&c)) {
        return;
    }
    let last = alias.chars().last().unwrap_or(' ');
    match last {
        'а' => {
            let stem = &alias[..alias.len() - 'а'.len_utf8()];
            for e in ["у", "е", "ы", "и", "ой"] {
                out.push(format!("{stem}{e}"));
            }
        }
        'ь' | 'й' | 'я' | 'е' | 'о' | 'и' | 'ы' | 'у' | 'ю' | 'э' => {}
        _ => {
            for e in ["а", "у", "е", "ом"] {
                out.push(format!("{alias}{e}"));
            }
        }
    }
}

impl Parser {
    /// Разборщик над каталогом; словарь строится сразу.
    #[must_use]
    pub fn new(catalog: AppCatalog) -> Self {
        let lexicon = build_lexicon(&catalog);
        let mut address_key = String::new();
        phonetic_key("альфред", &mut address_key);
        let mut polite_key = String::new();
        phonetic_key("пожалуйста", &mut polite_key);
        Self {
            catalog,
            verbs: Verbs::new(),
            lexicon,
            settings: settings::build_lexicon(),
            world: world::Words::new(),
            matcher: Matcher::new(),
            address_key,
            polite_key,
            key: String::new(),
            glued: String::new(),
            spans: Vec::new(),
            guess: None,
            direct: false,
        }
    }

    /// Каталог программ (точный путь и разбор строк плана).
    #[must_use]
    pub const fn catalog(&self) -> &AppCatalog {
        &self.catalog
    }

    /// Добавляет программу: слова попадают и в точный каталог, и в нечёткий словарь.
    pub fn add(&mut self, canonical: AppId, aliases: &[&str]) {
        self.catalog.add(canonical, aliases);
        if self.catalog.extension_len() > 0 {
            // Базовая запись сдвинула номера расширения: словарь собирается заново.
            self.lexicon = build_lexicon(&self.catalog);
            return;
        }
        let folded: Vec<Box<str>> = aliases
            .iter()
            .map(|a| crate::normalize::fold(a).into_boxed_str())
            .collect();
        let index = self.catalog.entries().count().saturating_sub(1);
        index_aliases(&mut self.lexicon, index, &folded);
    }

    /// Подменяет программы из индекса установленных ([`AppCatalog::extend`]) и один раз
    /// пересобирает нечёткий словарь. Разбор фразы словарь не перестраивает.
    pub fn extend(&mut self, entries: impl IntoIterator<Item = AppListing>) {
        self.catalog.extend(entries);
        self.lexicon = build_lexicon(&self.catalog);
    }

    /// Своя программа с тем же именем, что у сайта.
    fn app_of_site(&self, site: &crate::sites::Site) -> Option<AppId> {
        site.words.iter().find_map(|w| self.catalog.resolve(w))
    }

    /// Программы, у которых есть сайт с тем же именем, слова для поиска его вкладки и его адрес.
    pub fn site_twins(&self) -> Vec<(AppId, String, &'static str)> {
        let twin = |s: &crate::sites::Site| Some((self.app_of_site(s)?, s.words.join(","), s.url));
        crate::sites::SITES.iter().filter_map(twin).collect()
    }

    /// Адрес сайта с тем же именем, что у программы.
    pub fn site_of(&self, app: &AppId) -> Option<alfred_domain::Target> {
        let same = |s: &&crate::sites::Site| self.app_of_site(s).as_ref() == Some(app);
        let site = crate::sites::SITES.iter().find(same)?;
        Some(alfred_domain::Target::new(site.url))
    }

    /// Разбирает фразу: точно, а если не вышло, по звучанию. Слабое совпадение — `None`
    /// (дальше решает мозг), порог зависит от действия ([`required_confidence`]).
    ///
    /// Связки в начале («а потом закрой хром») не мешают: так приходит вторая половина просьбы,
    /// если хозяин сделал паузу посреди фразы.
    ///
    /// Поправка на ходу («открой хром, ой, то есть блокнот») разбирается раньше остального:
    /// без неё исполнилась бы первая, отменённая половина. Живой порядок слов и вежливый вопрос
    /// пробуются последними, когда сказанное как есть не понято.
    pub fn parse<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        let whole = self.request(text);
        // В название страницы из истории «спасибо» в конце попало бы целиком.
        let page = |p: &Parsed<'_>| matches!(p.kind, ActionKind::OpenResult { .. });
        if whole.as_ref().is_some_and(|p| !page(p)) {
            return whole;
        }
        match self.unaddressed(text) {
            Some(said) => self.request(said).or(whole),
            None => whole,
        }
    }

    /// Просьба, в имени которой не прячется ещё одна.
    fn request<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        let whole = self.understand(text, true)?;
        if row::names_file(&whole.kind)
            && let Some((said, asked)) = parts::asked_of_it(text)
            && let Some(first) = self.understand(said, true)
            && first.tail.is_none()
            && row::names_file(&first.kind)
        {
            let first = self.only_own(first, said)?;
            return Some(Parsed {
                tail: Some(asked),
                ..first
            });
        }
        self.only_own(whole, text)
    }

    /// Фраза без обращения и благодарности в конце: «открой папку проект, Альфред».
    fn unaddressed<'a>(&mut self, text: &'a str) -> Option<&'a str> {
        let (said, last) = text.trim_end().rsplit_once(char::is_whitespace)?;
        let last = trim_edges(last);
        (said.ends_with(',') && (eq_fold(last, "спасибо") || self.is_noise(last)))
            .then(|| trim_edges(said))
    }

    /// То же, но просьбы делит только связка («и», «потом»), а не запятая.
    fn parse_joined<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        self.understand(text, false)
    }

    fn understand<'a>(&mut self, text: &'a str, in_row: bool) -> Option<Parsed<'a>> {
        let (head, tail) = split_with(text, true, &mut spoken::is_command_verb);
        // Дело с условием («когда закроется Excel, открой Телеграм») сразу не исполняется, а
        // «не жди» не запрет команды, поэтому ожидания разбираются раньше остального.
        match self.waiting(text) {
            waits::Waiting::Absent => {}
            waits::Waiting::Unclear => return None,
            waits::Waiting::Found(p) => {
                let clear = matches!(spoken::repair(head), Repair::Absent);
                return clear.then_some(p);
            }
        }
        match spoken::repair(head) {
            Repair::Absent => {}
            Repair::Unclear => return None,
            Repair::Fixed(meant) => {
                let found = self
                    .parse_spoken(&meant, tail)
                    .or_else(|| self.parse_as_command(&meant, tail));
                return found.filter(|p| !spoken::asks_ability(head) || harmless(&p.kind));
            }
        }
        if spoken::forbids(head) {
            return None;
        }
        // Целиком раньше, чем по частям: «закрой вкладку и верни прошлую» это одно дело.
        for (said, tail) in [(text, None), (head, tail)] {
            if let Some(kind) = tabs::tabs_of(said) {
                return Some(Parsed {
                    kind,
                    tail,
                    confidence: 1.0,
                });
            }
        }
        // Раньше всей фразы: «открой ютуб, найди котов» иначе страница «найди котов» на ютубе.
        if in_row && let Some(p) = self.first_in_row(text) {
            return Some(p);
        }
        // «Открывай телеграм» это «открой телеграм»: форма глагола не меняет, что откроется.
        if spoken::other_form(head)
            && let Some(p) = self.parse_as_command(head, tail)
        {
            return Some(p).filter(|p| !spoken::asks_ability(head) || harmless(&p.kind));
        }
        if let Some(p) = self.parse_clause(text) {
            return Some(p);
        }
        if let Some(rest) = after_connectors(text)
            && let Some(p) = self.parse_clause(rest)
        {
            return Some(p);
        }
        self.parse_as_command(head, tail)
            .filter(|p| !spoken::asks_ability(head) || harmless(&p.kind))
            .or_else(|| in_row.then(|| self.joined_pair(text)).flatten())
    }

    /// Первая часть фразы, приведённая к виду «глагол, цель».
    fn parse_as_command<'a>(&mut self, head: &str, tail: Option<&'a str>) -> Option<Parsed<'a>> {
        spoken::as_command(head).iter().find_map(|t| {
            self.parse_spoken(t, tail)
                .filter(|p| own_words::in_one_piece(&p.kind, head))
        })
    }

    /// Разобрать приведённую часть; продолжение остаётся срезом исходной фразы.
    fn parse_spoken<'a>(&mut self, clause: &str, tail: Option<&'a str>) -> Option<Parsed<'a>> {
        let p = self.parse_clause(clause)?;
        // Внутри приведённой части второй просьбы быть не должно: её было бы не найти в исходной.
        p.tail.is_none().then_some(Parsed {
            kind: p.kind,
            tail,
            confidence: p.confidence,
        })
    }

    fn parse_clause<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        self.guess = None;
        // «Открой новое окно хрома», «хром в режиме инкогнито»: окно браузера, а не имя программы.
        if let Some(p) = self.fresh_window(text) {
            return Some(p);
        }
        // «Открой ютуб в эдже»: выбор браузера и продолжение; «открой эдж» остаётся программой.
        if let Some(p) = self.in_browser(text) {
            return Some(p);
        }
        if let Some(p) = parse(text, &self.catalog) {
            return Some(p);
        }
        // «Выключи звук на пять минут»: сейчас выключить, а в срок включить.
        if let Some(p) = self.for_a_while(text) {
            return Some(p);
        }
        // «Сверни всё, кроме хрома»: названные возвращаются, когда свёрнуты все.
        if let Some(p) = self.all_but(text) {
            return Some(p);
        }
        // «Открой телеграм, дискорд и хром»: программ несколько, глагол один.
        if let Some(p) = self.several_apps(text) {
            return Some(p);
        }
        // «Сверни окно», «закрой это окно», «окно влево»: окно впереди, программа не названа.
        if let Some(p) = self.front_window(text) {
            return Some(p);
        }
        // «Открой телеграм на втором экране»: место окна не часть названия.
        if let Some(p) = self.opened_at(text) {
            return Some(p);
        }
        // «Перенеси хром на второй экран», «телеграм слева, а хром справа».
        if let Some(p) = self.placed_app(text) {
            return Some(p);
        }
        // Команды программ из пакетов: «сохрани», «в vs code открой терминал», «перейди на строку 120».
        if let Some(p) = Self::pack_command(text) {
            return Some(p);
        }
        // «Нажми … на странице»: ссылка в Chrome, до рук окна, которые взяли бы «на странице» в имя.
        if let Some(p) = self.web_click(text) {
            return Some(p);
        }
        // Универсальные руки: «включи флажок …», «выбери вкладку …», «впиши в поле …: …».
        // Раньше простых рук: «введи в поле Поиск: …» иначе стало бы набором текста целиком.
        if let Some(p) = self.ui(text) {
            return Some(p);
        }
        // Руки внутри программ: «нажми …», «напечатай …», «открой меню …».
        if let Some(p) = self.hands(text) {
            return Some(p);
        }
        // Системные настройки: «включи тёмную тему», «громче», «верни как было».
        if let Some(p) = self.setting(text) {
            return Some(p);
        }
        // Новая программа: «установи obs studio». После настроек: «установи громкость на 30».
        if let Some(p) = self.install(text) {
            return Some(p);
        }
        if let Some(p) = self.uninstall(text) {
            return Some(p);
        }
        // Сайты, поиск, файлы, память, напоминания: «открой ютуб», «найди в гугле …», «запомни …».
        if let Some(p) = self.world(text) {
            // Своя программа ближе её сайта: «открой X» при установленной X это программа.
            // Сказали «сайт» или «в браузере», тогда имя программой не разбирается.
            let page = matches!(
                p.kind,
                ActionKind::OpenSite { .. } | ActionKind::OpenResult { .. }
            );
            return page
                .then(|| self.app_phrase(text, MIN_CONFIDENCE_CLOSE))
                .flatten()
                .or(Some(p));
        }
        if let Some(p) = self.fuzzy(text) {
            return (p.confidence >= required_confidence(&p.kind)).then_some(p);
        }
        // Живые слова об окне программы: «выведи X вперёд», «достань X из трея», «спрячь X».
        self.app_phrase(text, MIN_CONFIDENCE_ACT)
    }

    /// Слово похоже на «альфред» или «пожалуйста» (по звучанию).
    fn is_noise(&mut self, word: &str) -> bool {
        if word.chars().count() < NOISE_MIN_CHARS {
            return false;
        }
        self.key.clear();
        phonetic_key(word, &mut self.key);
        let a = self.matcher.similarity(&self.key, &self.address_key);
        let p = self.matcher.similarity(&self.key, &self.polite_key);
        a.max(p) >= NOISE_SIMILARITY
    }

    /// Глагол в слове `i` или в склейке слов `i`, `i + 1`: (глагол, уверенность, съедено слов).
    fn verb_at(&mut self, text: &str, i: usize) -> Option<(Verb, f32, usize)> {
        let w0 = strip_ka(word(text, self.spans.get(i)?));
        if let Some((v, c)) = self.verbs.verb(w0) {
            return Some((map_verb(v)?, c, 1));
        }
        let w1 = word(text, self.spans.get(i + 1)?);
        if w0.chars().count() > SPLIT_VERB_MAX_CHARS {
            return None;
        }
        self.glued.clear();
        self.glued.push_str(w0);
        self.glued.push_str(w1);
        let (v, c) = self.verbs.verb(&self.glued)?;
        Some((map_verb(v)?, c, 2))
    }

    /// Слово — начало следующего действия.
    fn starts_clause(&mut self, w: &str) -> bool {
        self.verbs.verb(strip_ka(w)).is_some() || looks_imperative(w)
    }

    fn fuzzy<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        self.spans.clear();
        for raw in text.split_whitespace() {
            let w = trim_edges(raw);
            if !w.is_empty() {
                let start = w.as_ptr() as usize - text.as_ptr() as usize;
                self.spans.push((start, start + w.len()));
            }
        }
        let n = self.spans.len();
        let mut i = 0;
        while i < n.min(2) && self.is_noise(word(text, &self.spans[i])) {
            i += 1;
        }
        // «Верни» по звучанию почти «сверни», «скрой» почти «закрой», а просят другое.
        let first = strip_ka(word(text, self.spans.get(i)?));
        if apps::is_window_verb(first) {
            return None;
        }
        let (verb, verb_conf, used) = self.verb_at(text, i)?;
        self.direct = apps::is_direct(verb, first);
        i += used;
        if verb == Verb::Maximize && words_at(text, &self.spans, i, FULLSCREEN) {
            i += FULLSCREEN.len();
        }
        while i < n {
            let w = word(text, &self.spans[i]);
            if FILLERS.iter().any(|f| eq_fold(w, f)) || self.is_noise(w) {
                i += 1;
            } else {
                break;
            }
        }
        // Граница цели: связка, за которой идёт глагол; хвостовые связки отбрасываются.
        let mut end = n;
        let mut tail_at = None;
        for j in i + 1..n {
            if !is_connector(word(text, &self.spans[j])) {
                continue;
            }
            let mut k = j;
            while k < n && is_connector(word(text, &self.spans[k])) {
                k += 1;
            }
            if k == n {
                end = j;
                break;
            }
            let w = word(text, &self.spans[k]);
            if self.starts_clause(w) {
                end = j;
                tail_at = Some(k);
                break;
            }
        }
        while end > i && self.is_noise(word(text, &self.spans[end - 1])) {
            end -= 1;
        }
        if verb == Verb::Maximize {
            let tail_len = FULLSCREEN.len();
            if end > i + tail_len && words_at(text, &self.spans, end - tail_len, FULLSCREEN) {
                end -= tail_len;
            }
        }
        let count = end.checked_sub(i)?;
        if count == 0 || count > MAX_TARGET_WORDS {
            return None;
        }
        let mut target = [""; MAX_TARGET_WORDS];
        for (slot, span) in target.iter_mut().zip(&self.spans[i..end]) {
            *slot = word(text, span);
        }
        let Lookup::Found(m) = self.lexicon.lookup(&target[..count]) else {
            return None;
        };
        if m.start != 0 || m.words_used != count {
            return None;
        }
        let app = self.catalog.app_at(m.value)?.clone();
        self.note_guess(&app, &target[..count].concat());
        let kind = match verb {
            Verb::Open => ActionKind::OpenApp { app },
            Verb::Close => ActionKind::CloseApp { app },
            Verb::Minimize => ActionKind::MinimizeApp { app },
            Verb::Maximize => ActionKind::MaximizeApp { app },
            Verb::Focus => ActionKind::FocusApp { app },
        };
        let tail = tail_at.map(|k| trim_edges(&text[self.spans[k].0..]));
        // «Рокстар» целиком стоит в имени программы: сомнение остаётся только в глаголе.
        let certain = self.guess.is_none() && m.score >= required_confidence(&kind);
        Some(Parsed {
            kind,
            tail: tail.filter(|t| !t.is_empty()),
            confidence: verb_conf.min(if certain { 1.0 } else { m.score }),
        })
    }
}

/// Слово по границам в исходной строке.
fn word<'a>(text: &'a str, span: &(usize, usize)) -> &'a str {
    &text[span.0..span.1]
}

/// Слова, начиная с `at`, равны образцу (с учётом регистра и «ё»).
fn words_at(text: &str, spans: &[(usize, usize)], at: usize, pattern: &[&str]) -> bool {
    pattern
        .iter()
        .enumerate()
        .all(|(k, p)| spans.get(at + k).is_some_and(|s| eq_fold(word(text, s), p)))
}

/// Текст после связок в начале; `None`, если связок нет или после них пусто.
fn after_connectors(text: &str) -> Option<&str> {
    let mut rest = text.trim_start();
    let whole = rest;
    loop {
        let (first, tail) = rest.split_once(char::is_whitespace)?;
        if !is_connector(trim_edges(first)) {
            break;
        }
        rest = tail.trim_start();
    }
    (rest.len() < whole.len()).then_some(rest)
}

fn is_connector(w: &str) -> bool {
    CONNECTORS.iter().any(|c| eq_fold(w, c))
}

const fn map_verb(v: VerbId) -> Option<Verb> {
    Some(match v {
        VerbId::OPEN => Verb::Open,
        VerbId::CLOSE => Verb::Close,
        VerbId::MINIMIZE => Verb::Minimize,
        VerbId::MAXIMIZE => Verb::Maximize,
        VerbId::SWITCH => Verb::Focus,
        _ => return None,
    })
}

/// Нечёткий словарь по всем записям каталога.
fn build_lexicon(catalog: &AppCatalog) -> Lexicon<usize> {
    let mut lexicon = Lexicon::new();
    for (index, (_, aliases)) in catalog.entries().enumerate() {
        index_aliases(&mut lexicon, index, aliases);
    }
    lexicon
}

/// Слова записи каталога и их падежные формы одним значением в словаре.
fn index_aliases<S: AsRef<str>>(lexicon: &mut Lexicon<usize>, index: usize, aliases: &[S]) {
    let mut all: Vec<String> = aliases.iter().map(|a| a.as_ref().to_owned()).collect();
    for a in aliases {
        case_forms(a.as_ref(), &mut all);
    }
    let refs: Vec<&str> = all.iter().map(String::as_str).collect();
    lexicon.add_all(&refs, index);
}
