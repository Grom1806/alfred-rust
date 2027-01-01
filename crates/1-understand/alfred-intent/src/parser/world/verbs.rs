//! Разбор по глаголу и остатку фразы: вкладки, вопросы, напоминания, файлы, сайты, поиск.

use super::draw::has_stem;
use super::{
    ActionKind, FILE_MARKS, FOLDER_MARKS, MAX_FOLDER_NAME_CHARS, MAX_TEXT_CHARS, MORE_INSIDE,
    PAGE_PLACE, PAGE_WORDS, PREPS, Parser, READ_FILLERS, SCROLL_WORDS, SITE_MARKS, SITES,
    TAB_WORDS, THIS_PAGE, Target, VERY_TOP, Verb, WORD_ITSELF, WebEngine, WebScroll, WebTabOp,
    by_morning, clock_time, duration, eq_fold, is_in, join, moving, number_token, restore_of,
    results, site_url, split_word, split_words, strip_lead, strip_polite, talk, trim_edges,
};
use crate::parser::day::{Named, alarm, dated};
use crate::parser::is_connector;
use crate::sites::known_site_url;
use alfred_domain::{ALARM, RemindDay};

/// С такого сходства слово и есть название сайта.
const SURE_SITE: f32 = 0.9;

const CLOSE: &[&str] = &["закрой", "закройте", "закрыть"];
const GO: &[&str] = &[
    "переключись",
    "переключитесь",
    "переключиться",
    "перейди",
    "перейдите",
    "перейти",
    "покажи",
    "открой",
    "откройте",
];

/// «…взять зарядку и в шесть вечера позвонить маме»: за союзом названо ещё одно время, значит,
/// напоминаний несколько. Их ставит мозг. Без союза второе дело узнаётся по глаголу после времени:
/// «полить цветы в шесть позвонить маме», но не «сказать Лене, что врач в шесть».
fn another_time(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    (1..words.len()).any(|i| {
        let rest = &words[i..];
        let clock = clock_time(rest).map_or(0, |c| {
            (0..rest.len()).take_while(|k| c.cut.contains(k)).count()
        });
        let later = || match duration(rest) {
            Some((_, 0, to)) if is_in(rest[0], &["через"]) => to,
            _ => 0,
        };
        let taken = if clock > 0 { clock } else { later() };
        let second_deed = || {
            is_in(rest[0], &["в", "во", "через"])
                && words[..i].iter().any(|w| names_deed(w))
                && rest.get(taken).is_some_and(|w| names_deed(w))
        };
        taken > 0 && (is_connector(words[i - 1]) || second_deed())
    })
}

/// «Полить», «отнести», «помочь»: глагол, которым называют дело.
pub(in crate::parser) fn names_deed(word: &str) -> bool {
    let word = trim_edges(word);
    let ends = ["ть", "ти", "чь", "ться", "тись"];
    word.chars().count() > 3 && ends.iter().any(|end| word.ends_with(end))
}

/// Место, которое открыто у хозяина.
const HERE: &[&str] = &["прямо", "тут", "здесь", "сюда"];

/// Место вкладки в словах до «вкладку» и после: «первую вкладку», «вкладка номер 3». Его понимает
/// [`alfred_domain::TabPlace`].
fn tab_place(before: &[&str], after: &[&str]) -> Option<String> {
    match after {
        [] => before.iter().find_map(|w| place_word(w)),
        [n] => number_token(n).map(|n| n.to_string()),
        [word, n] if is_in(word, &["номер"]) => number_token(n).map(|n| n.to_string()),
        _ => None,
    }
}

/// «Закрой первую вкладку», «следующая вкладка». `None`: просьба не из простых, её разберёт мозг.
fn tab_by_place(before: &[&str], place: &str) -> Option<ActionKind> {
    let mut others = before
        .iter()
        .filter(|w| !is_in(w, &["на", "к", "ко"]) && place_word(w).is_none());
    let op = match (others.next(), others.next()) {
        (None, _) => WebTabOp::Switch,
        (Some(verb), None) if is_in(verb, GO) => WebTabOp::Switch,
        // «Предыдущую» и «соседнюю» закрывать наугад нельзя: с какой она стороны, не сказано.
        (Some(verb), None) if is_in(verb, CLOSE) && !matches!(place, "next" | "prev") => {
            WebTabOp::CloseSite
        }
        _ => return None,
    };
    Some(ActionKind::WebTab {
        op: op(Target::new(place)),
    })
}

/// «Последнюю», «следующая», «третьей»: место вкладки одним словом.
fn place_word(word: &str) -> Option<String> {
    const PLACES: [(&str, &str); 5] = [
        ("последн", "last"),
        ("крайн", "last"),
        ("следующ", "next"),
        ("соседн", "next"),
        ("предыдущ", "prev"),
    ];
    let word = crate::normalize::fold(word);
    let named = PLACES.iter().find(|(stem, _)| word.starts_with(stem));
    named.map(|(_, place)| (*place).to_owned()).or_else(|| {
        crate::sums::ordinal(&word)
            .filter(|n| *n > 0)
            .map(|n| n.to_string())
    })
}

impl Parser {
    /// Вкладки: «закрой вкладку», «новая вкладка», «открой новую вкладку»,
    /// «переключись на вкладку почта», «перейди на вкладку 2».
    pub(super) fn tab_phrase(head: &str, rest: &str) -> Option<ActionKind> {
        let joined = format!("{head} {rest}");
        let (words, n) = split_words::<10>(&joined)?;
        let words = &words[..n];
        let pos = words.iter().position(|w| is_in(w, TAB_WORDS))?;
        let (before, after) = (&words[..pos], &words[pos + 1..]);
        // «Открой ютуб в новой вкладке браузера»: вкладка здесь место, а не цель.
        if results::beside_new_tab(rest).is_some() {
            return None;
        }
        let polite = [
            "мне",
            "пожалуйста",
            "эту",
            "эта",
            "текущую",
            "открытую",
            "активную",
            "ещё",
            "еще",
        ];
        let before: Vec<&str> = before
            .iter()
            .copied()
            .filter(|w| !is_in(w, &polite))
            .collect();
        // «Ещё одну вкладку с картами» — новая, а не переход на открытую.
        let more = words[..pos].iter().any(|w| is_in(w, &["ещё", "еще"]))
            && before.iter().any(|w| is_in(w, &["одну"]));
        // «Последние вкладки» это не одна: сколько их, решает мозг.
        let many = after.is_empty() && is_in(words[pos], &["вкладки"]);
        if !many && let Some(place) = tab_place(&before, after) {
            return tab_by_place(&before, &place);
        }
        let is_new = more || before.iter().any(|w| is_in(w, &["новую", "новая"]));
        let verb = before
            .iter()
            .find(|w| !is_in(w, &["новую", "новая", "одну", "на", "к", "в"]));
        let verb_in = |list: &[&str]| verb.is_some_and(|v| is_in(v, list));
        if after.is_empty() {
            if is_new
                && (verb.is_none()
                    || verb_in(&[
                        "открой",
                        "откройте",
                        "открыть",
                        "создай",
                        "создайте",
                        "создать",
                    ]))
            {
                return Some(ActionKind::WebTab { op: WebTabOp::New });
            }
            if verb_in(&["создай", "создайте", "создать"]) {
                return Some(ActionKind::WebTab { op: WebTabOp::New });
            }
            // «Закрой лишнюю вкладку», «закрой все вкладки»: не та, что открыта, решает мозг.
            if before.len() == 1 && verb_in(CLOSE) && !is_in(words[pos], &["вкладки"]) {
                return Some(ActionKind::WebTab {
                    op: WebTabOp::Close,
                });
            }
            return None;
        }
        // Дальше слова после «вкладку»: что искать. «Новая» и «закрой» с хвостом не вкладка по смыслу.
        if is_new || !verb_in(GO) {
            return None;
        }
        // «На вкладку отчёт май, напиши привет»: после запятой новая просьба, а «про котов, где …» нет.
        let named = after.first().and_then(|w| joined.split_once(w));
        if let Some((_, then)) = named.and_then(|(_, name)| name.split_once(','))
            && !is_in(
                split_word(then.trim_start()).0,
                &["где", "которая", "с", "про"],
            )
            && !then.trim().is_empty()
        {
            return None;
        }
        let query = after.join(" ");
        (query.chars().count() <= MAX_TEXT_CHARS).then(|| ActionKind::WebTab {
            op: WebTabOp::Switch(Target::new(&crate::sites::tab_query(&query))),
        })
    }

    /// «Предыдущая страница», «на предыдущую страницу».
    pub(super) fn previous_page(head: &str, rest: &str) -> Option<ActionKind> {
        let joined = format!("{head} {rest}");
        let (words, n) = split_words::<4>(&joined)?;
        let words = &words[..n];
        let core: Vec<&str> = words
            .iter()
            .copied()
            .filter(|w| !is_in(w, &["на", "вернись", "перейди", "вернуться"]))
            .collect();
        let [prev, page] = core.as_slice() else {
            return None;
        };
        (is_in(prev, &["предыдущая", "предыдущую", "прошлая", "прошлую"])
            && is_in(page, &["страница", "страницу"]))
        .then_some(ActionKind::WebBack)
    }

    /// «Что ты помнишь про …» и «что на странице».
    pub(super) fn question(&mut self, rest: &str) -> Option<ActionKind> {
        let rest_of = strip_lead(rest, &["ты", "вы", "еще", "ещё", "там"]);
        let (w, after) = split_word(rest_of);
        // «Что ты обо мне помнишь»: спрошено обо всём, что он сам рассказал.
        let about_me = split_words::<3>(rest_of).is_some_and(|(words, n)| {
            n == 3
                && is_in(words[0], &["обо", "про"])
                && is_in(words[1], &["мне", "меня"])
                && self.recall_word(words[2])
        });
        if about_me {
            return query_kind("обо мне", |q| ActionKind::Recall { query: q });
        }
        if self.recall_word(w) {
            let query = strip_lead(after, &["про", "о", "об", "обо", "насчет", "насчёт"]);
            return query_kind(query, |q| ActionKind::Recall { query: q });
        }
        // «Что написано на странице», «что тут на сайте».
        let (words, n) = split_words::<6>(rest)?;
        let words = &words[..n];
        let on_page = words.iter().any(|w| is_in(w, &["странице", "сайте"]));
        let only = words.iter().all(|w| {
            is_in(
                w,
                &[
                    "там",
                    "тут",
                    "здесь",
                    "написано",
                    "на",
                    "странице",
                    "сайте",
                    "в",
                    "браузере",
                ],
            )
        });
        (on_page && only).then_some(ActionKind::ReadPage)
    }

    pub(super) fn recall_word(&mut self, w: &str) -> bool {
        Self::world_lookup(&mut self.world.recall, &[trim_edges(w)]).is_some()
    }

    /// «Таймер на пять минут» после слова «таймер».
    pub(super) fn timer_of(rest: &str) -> Option<ActionKind> {
        let (words, n) = split_words::<8>(rest)?;
        let words = &words[..n];
        let (secs, from, to) = duration(words)?;
        // Всё прочее в такой фразе — не таймер.
        let extra = words
            .iter()
            .enumerate()
            .any(|(i, w)| (i < from || i >= to) && !is_in(w, &["мне", "пожалуйста", "будильник"]));
        (!extra).then_some(ActionKind::Timer { secs })
    }

    /// Действие по глаголу и остатку фразы. Вторая часть — самое слабое сходство слов внутри.
    pub(super) fn by_verb(&mut self, verb: Verb, body: &str) -> Option<(ActionKind, f32)> {
        match verb {
            Verb::Open => self.open_what(body),
            // «Покажи загрузки», «где мои документы»: папку открывают, а не ищут.
            Verb::Find if self.names_own_folder(body) => self.own_folder(body),
            Verb::Find => self.find_what(body),
            Verb::Google => self.google_what(body),
            Verb::Read => {
                let (words, n) = split_words::<6>(body)?;
                let words = &words[..n];
                let page = words.iter().any(|w| is_in(w, PAGE_WORDS));
                let rest_ok = words
                    .iter()
                    .all(|w| is_in(w, PAGE_WORDS) || is_in(w, READ_FILLERS));
                (page && rest_ok).then_some((ActionKind::ReadPage, 1.0))
            }
            Verb::Scroll => self.scroll_of(body),
            Verb::Delete => {
                // Нужно явное «файл» или «папку» (в любом месте: «удали последний скачанный файл»),
                // иначе непонятно, что стирать. Окно и экран — не файлы.
                if talk::is_window_talk(body) || !talk::has_file_mark(body) {
                    return None;
                }
                // Первое «файл» или «папку» убираем, как раньше: остаётся имя или описание.
                let (first, rest) = split_word(body);
                let what = if is_in(first, FILE_MARKS) || is_in(first, FOLDER_MARKS) {
                    rest
                } else {
                    body
                };
                query_kind(what, |q| ActionKind::DeleteFile { query: q }).map(|k| (k, 1.0))
            }
            Verb::Remember => {
                let text = strip_lead(body, &["что", "мне", "чтобы", "это"]);
                query_kind(text, |t| ActionKind::Remember { text: t }).map(|k| (k, 1.0))
            }
            Verb::Forget => {
                let q = strip_lead(
                    body,
                    &[
                        "что",
                        "про",
                        "о",
                        "об",
                        "обо",
                        "насчет",
                        "насчёт",
                        "все",
                        "всё",
                        "мои",
                    ],
                );
                query_kind(q, |q| ActionKind::Forget { query: q }).map(|k| (k, 1.0))
            }
            Verb::Recall => {
                let q = strip_lead(body, &["про", "о", "об", "обо", "насчет", "насчёт"]);
                query_kind(q, |q| ActionKind::Recall { query: q }).map(|k| (k, 1.0))
            }
            Verb::Remind => Self::remind_of(body),
            Verb::Stopwatch => Self::timer_of(body).map(|k| (k, 1.0)),
            Verb::Wake => {
                let text = strip_lead(body, &["меня", "мне", "пожалуйста"]);
                // «Разбуди в шесть» это ближайшие шесть, а в названный день будят утром.
                let is_dated = split_words::<40>(text)
                    .is_some_and(|(words, n)| words[..n].iter().any(|w| is_in(w, &["завтра"])))
                    || !matches!(dated(text), Named::Absent);
                let text = if is_dated {
                    by_morning(text)
                } else {
                    text.to_owned()
                };
                let (kind, sure) = Self::remind_of(&text)?;
                as_alarm(kind, "Пора вставать").map(|kind| (kind, sure))
            }
            Verb::SetTimer => {
                let (word, rest) = split_word(body);
                let (word, rest) = if is_in(word, &["мне", "пожалуйста"]) {
                    split_word(rest)
                } else {
                    (word, rest)
                };
                if is_in(word, &["будильник", "будильника"]) {
                    // «Будильник на семь утра» - на время суток; «будильник через час» - таймер.
                    if let Some(k) = Self::timer_of(rest) {
                        return Some((k, 1.0));
                    }
                    let (kind, sure) = Self::remind_of(&by_morning(&alarm(rest)))?;
                    return as_alarm(kind, ALARM).map(|kind| (kind, sure));
                }
                // «Включи ютуб»: сайт открывают и так.
                if rest.is_empty()
                    && let Some(site) = self.site_by_ear(word)
                {
                    return self.resolve_app(word).is_none().then_some(site);
                }
                let timer_word = ["таймер", "таймера", "таймеру"];
                (is_in(word, &timer_word))
                    .then(|| Self::timer_of(rest))?
                    .map(|k| (k, 1.0))
            }
            Verb::Copy | Verb::Move | Verb::Rename => {
                moving::file_move(verb, body).map(|k| (k, 1.0))
            }
            Verb::Create => self.create_folder_of(body),
            Verb::Restore => restore_of(body).map(|k| (k, 1.0)),
        }
    }

    /// «Пролистай вниз», «листай в самый верх»: направление среди слов прокрутки, лишних слов нет.
    fn scroll_of(&mut self, body: &str) -> Option<(ActionKind, f32)> {
        let (words, n) = split_words::<6>(body)?;
        let mut dir = None;
        let mut weakest = 1.0_f32;
        for w in &words[..n] {
            if is_in(w, VERY_TOP) {
                dir = Some(WebScroll::Top);
                continue;
            }
            let (i, score) = Self::world_lookup(&mut self.world.scroll, &[*w])?;
            dir = SCROLL_WORDS.get(i).and_then(|(d, _)| *d).or(dir);
            weakest = weakest.min(score);
        }
        Some((
            ActionKind::WebScroll {
                dir: dir.unwrap_or(WebScroll::Down),
            },
            weakest,
        ))
    }

    /// «Напомни …»: через время или на время суток.
    pub(super) fn remind_of(body: &str) -> Option<(ActionKind, f32)> {
        match dated(body) {
            Named::Absent => {}
            Named::Unclear => return None,
            Named::Found(on) => {
                let text = strip_lead(&on.text, &["мне", "меня", "что", "чтобы"]);
                let fits = text.chars().count() <= MAX_TEXT_CHARS && !another_time(text);
                let text = fits.then(|| Target::new(text))?;
                let (minute, day) = (on.minute, on.day);
                let kind = ActionKind::RemindAt {
                    minute,
                    either_half: false,
                    day,
                    text,
                };
                return Some((kind, 1.0));
            }
        }
        let (words, n) = split_words::<40>(body)?;
        let words = &words[..n];
        // «в 15:00», «завтра в 9», «в полтретьего»: местное время; «через …» - длительность.
        let by_clock = (!words.iter().any(|w| is_in(w, &["через"])))
            .then(|| clock_time(words))
            .flatten();
        let (cut, secs): (Vec<usize>, Option<u32>) = if let Some(c) = &by_clock {
            (c.cut.clone(), None)
        } else {
            let (secs, from, to) = duration(words)?;
            // «За час до встречи», «на полчаса попозже»: это не «через час».
            if !is_in(words[from], &["через"]) {
                return None;
            }
            ((from..to).collect(), Some(secs))
        };
        let rest: Vec<&str> = words
            .iter()
            .enumerate()
            .filter(|(i, _)| !cut.contains(i))
            .map(|(_, w)| *w)
            .collect();
        let text = join(&rest);
        let text = strip_lead(&text, &["мне", "что", "чтобы"]);
        if text.chars().count() > MAX_TEXT_CHARS || another_time(text) {
            return None;
        }
        let text = Target::new(text);
        let kind = match (by_clock, secs) {
            (Some(c), _) => ActionKind::RemindAt {
                minute: c.minute,
                either_half: c.either_half,
                day: if c.tomorrow {
                    RemindDay::Tomorrow
                } else {
                    RemindDay::Nearest
                },
                text,
            },
            (None, Some(after_secs)) => ActionKind::Remind { after_secs, text },
            (None, None) => return None,
        };
        Some((kind, 1.0))
    }

    /// «Создай папку проекты на рабочем столе»: имя и, если названа известная папка, где.
    pub(super) fn create_folder_of(&mut self, body: &str) -> Option<(ActionKind, f32)> {
        let (words, n) = split_words::<12>(body)?;
        let mut w = &words[..n];
        while let [first, rest @ ..] = w {
            if !is_in(first, &["мне", "новую", "пожалуйста"]) && !is_in(first, HERE)
            {
                break;
            }
            w = rest;
        }
        let (mark, mut rest) = w.split_first()?;
        if !is_in(mark, FOLDER_MARKS) {
            return None;
        }
        // «Папку школа прямо тут»: в открытой, туда она и ляжет.
        while let [name @ .., _, last] = rest
            && is_in(last, HERE)
        {
            rest = &rest[..=name.len()];
        }
        let (mut name, mut parent, mut score) = (rest, String::new(), 1.0_f32);
        for used in [2, 1] {
            let Some(at) = rest.len().checked_sub(used + 1) else {
                continue;
            };
            if !is_in(rest[at], PREPS) {
                continue;
            }
            if let Some((_, sc)) = Self::world_lookup(&mut self.world.folders, &rest[at + 1..]) {
                (name, parent, score) = (&rest[..at], join(&rest[at + 1..]), sc);
                break;
            }
        }
        // «Папку налоги, а в ней папки по годам»: дальше имени ещё просьба, её разберёт мозг.
        if name.iter().any(|w| is_in(w, MORE_INSIDE)) {
            return None;
        }
        let name = join(name);
        (!name.is_empty() && name.chars().count() <= MAX_FOLDER_NAME_CHARS).then(|| {
            (
                ActionKind::CreateFolder {
                    name: Target::new(&name),
                    parent: Target::new(&parent),
                },
                score,
            )
        })
    }

    /// «Открой …»: папка, файл, сайт. Программы разобраны раньше.
    pub(super) fn open_what(&mut self, body: &str) -> Option<(ActionKind, f32)> {
        // «Открой файл отчёт»: «файл» не название сайта, хотя по звуку он начало слова «вайлдберриз».
        let marked = {
            let (first, rest) = split_word(body);
            !rest.is_empty() && (is_in(first, FILE_MARKS) || is_in(first, FOLDER_MARKS))
        };
        // «Ютуб в новой вкладке»: у хозяина сайт и так открывается в новой. Страницу («ютуб рецепты
        // в новой вкладке») и файл код так открыть не умеет.
        if let Some(name) = results::beside_new_tab(body) {
            return (!marked).then(|| self.site_by_ear(&name)).flatten();
        }
        if !marked && let Some(found) = self.result_phrase(body) {
            return Some(found);
        }
        // «Зайди на сайт сбербанка», «перейди на сайт гитхаб»: предлог перед «сайт» не нужен.
        let (first, after) = split_word(body);
        let body = if is_in(first, &["на", "в"]) && is_in(split_word(after).0, SITE_MARKS) {
            after
        } else {
            body
        };
        let (mark, name) = split_word(body);
        if !name.is_empty() {
            if is_in(mark, FOLDER_MARKS) {
                return query_kind(name, |q| ActionKind::OpenFile {
                    query: q,
                    folder: true,
                })
                .map(|k| (k, 1.0));
            }
            if is_in(mark, FILE_MARKS) {
                return query_kind(name, |q| ActionKind::OpenFile {
                    query: q,
                    folder: false,
                })
                .map(|k| (k, 1.0));
            }
            if is_in(mark, SITE_MARKS) {
                if let Some(url) = site_url(name) {
                    return Some((
                        ActionKind::OpenSite {
                            site: Target::new(&url),
                        },
                        1.0,
                    ));
                }
                return self.site_by_ear(name);
            }
        }
        if let Some(found) = self.site_by_ear(body) {
            return Some(found);
        }
        if let Some(folder) = self.own_folder(body) {
            return Some(folder);
        }
        // «Открой последний скачанный файл», «открой excel файл бюджет»: файл по смыслу слов.
        if talk::is_file_talk(body) {
            return query_kind(body, |q| ActionKind::OpenFile {
                query: q,
                folder: talk::mentions_folder(body),
            })
            .map(|k| (k, 1.0));
        }
        None
    }

    /// «Картинки» и «видео» ищут и в сети, поэтому без «мои» это не папка.
    fn names_own_folder(&mut self, body: &str) -> bool {
        const PLAIN: &[&str] = &["загрузки", "документы"];
        let first = split_word(body).0;
        (is_in(body, PLAIN) || is_in(first, &["мои", "мой"])) && self.own_folder(body).is_some()
    }

    /// «Загрузки», «мои документы»: известная папка, а не файл с таким именем.
    fn own_folder(&mut self, body: &str) -> Option<(ActionKind, f32)> {
        const OWN: &[&str] = &["мои", "мой", "мою", "моя", "мое", "мне"];
        let (words, n) = split_words::<4>(body)?;
        let name: Vec<&str> = words[..n]
            .iter()
            .filter(|w| !is_in(w, OWN))
            .copied()
            .collect();
        if name.len() > 2 {
            return None;
        }
        let (_, score) = Self::world_lookup(&mut self.world.folders, &name)?;
        Some((
            ActionKind::OpenFile {
                query: Target::new(&name.join(" ")),
                folder: true,
            },
            score,
        ))
    }

    /// Сайт из таблицы по звучанию: одно слово, и звучать оно должно почти как название. «Косу»
    /// лишь похоже на начало «госуслуг»: чужой сайт хуже, чем вопрос мозгу.
    pub(in crate::parser) fn site_by_ear(&mut self, name: &str) -> Option<(ActionKind, f32)> {
        // «Вацап веб», «телеграм онлайн»: пояснение в конце названию не нужно.
        let (last_start, last) = name
            .rfind(char::is_whitespace)
            .map_or((0, name), |i| (i, &name[i..]));
        let name = if last_start > 0 && is_in(last, &["веб", "web", "онлайн", "сайт"])
        {
            trim_edges(&name[..last_start])
        } else {
            name
        };
        let (words, n) = split_words::<4>(name)?;
        // «Гугл карты», «яндекс погода»: названы и сайт, и чей он.
        if n > 1
            && let Some(url) = known_site_url(name)
        {
            let site = Target::new(url);
            return Some((ActionKind::OpenSite { site }, 1.0));
        }
        let (index, score) = if n == 1 {
            Self::world_lookup(&mut self.world.sites, &words[..1])
                .filter(|(_, score)| *score >= SURE_SITE)?
        } else {
            // «Чат джи пи ти», «гит хаб»: слух разбил одно имя на части. Склеенное должно совпасть
            // целиком: по звучанию из частей сложится что угодно.
            let glued = words[..n].concat();
            let of = |s: &crate::sites::Site| s.words.iter().any(|w| eq_fold(w, &glued));
            (SITES.iter().position(of)?, 1.0)
        };
        let site = SITES.get(index)?;
        Some((
            ActionKind::OpenSite {
                site: Target::new(site.url),
            },
            score,
        ))
    }

    /// Искомое, которое хозяин назвал дословно: «найди на странице слово вокзал», «найди слово вокзал».
    /// Без «слово» назван предмет («найди цену»), и о нём решает тот, кто прочтёт страницу.
    pub fn word_sought<'a>(&mut self, phrase: &'a str) -> Option<&'a str> {
        let (mut verb, mut rest) = split_word(strip_polite(phrase));
        if self.is_noise(verb) {
            (verb, rest) = split_word(rest);
        }
        if self.world_verb(verb)?.0 != Verb::Find {
            return None;
        }
        loop {
            let (word, after) = split_word(rest);
            if is_in(word, WORD_ITSELF) {
                return Some(trim_edges(after)).filter(|w| !w.is_empty());
            }
            let here = is_in(word, &["на", "в", "мне", "тут", "здесь"]);
            if !here && !is_in(word, THIS_PAGE) && !is_in(word, PAGE_PLACE) {
                return None;
            }
            rest = after;
        }
    }

    /// «Погугли …». «В новой вкладке» и «в ютубе» перед вопросом говорят, где искать, а не что. В
    /// конце те же слова бывают и самим вопросом («как открыть ссылку в новой вкладке»): решает мозг.
    fn google_what(&mut self, body: &str) -> Option<(ActionKind, f32)> {
        let body = strip_lead(body, &["мне"]);
        let (head, tail) = split_word(body);
        if is_in(head, &["в", "во", "на"]) {
            let (place, rest) = split_word(tail);
            let (tab, query) = split_word(rest);
            if results::is_new_tab(place, tab) {
                return search(WebEngine::Google, query).map(|k| (k, 1.0));
            }
            if self.engine_of(place).is_some_and(|(_, score)| score >= 1.0) {
                return self.find_what(body);
            }
            if results::is_place(place) || results::is_place(tab) {
                return None;
            }
        }
        if results::names_new_tab(body) {
            return None;
        }
        search(WebEngine::Google, body).map(|k| (k, 1.0))
    }

    /// «Найди …»: файл или поиск в сети.
    pub(super) fn find_what(&mut self, body: &str) -> Option<(ActionKind, f32)> {
        let (head, tail) = split_word(body);
        // «на странице цена», «на этой странице цена»: поиск текста на открытой странице.
        if is_in(head, &["на", "в"]) {
            let mut t = tail;
            loop {
                let (w, r) = split_word(t);
                if is_in(w, THIS_PAGE) {
                    t = r;
                } else {
                    break;
                }
            }
            let (place, query) = split_word(t);
            if is_in(place, PAGE_PLACE) {
                // «Найди на странице слово вокзал»: ищется вокзал.
                let query = strip_lead(query, &["слово", "слова", "фразу"]);
                return query_kind(query, |q| ActionKind::FindOnPage { text: q }).map(|k| (k, 1.0));
            }
        }
        if !tail.is_empty() && (is_in(head, FILE_MARKS) || is_in(head, FOLDER_MARKS)) {
            return query_kind(tail, |q| ActionKind::FindFile { query: q }).map(|k| (k, 1.0));
        }
        if let Some(file) = file_on_disk(body) {
            return query_kind(file, |q| ActionKind::FindFile { query: q }).map(|k| (k, 1.0));
        }
        // «Мои скачанные файлы», «найди мой файл за март»: файлы по смыслу слов, а не по первому слову.
        // «Найди мои фото в гугле» остаётся поиском в сети: оно разобрано ниже, раньше этого.
        // «в гугле котов», «в ютубе …».
        if is_in(head, PREPS) {
            let (place, query) = split_word(tail);
            if let Some((engine, score)) = self.engine_of(place) {
                // «На яндекс картах валаам»: имя не склонили, значит, оно на этом не кончилось.
                if !query.is_empty() && is_bare(place) {
                    return None;
                }
                return search(engine, query).map(|k| (k, score));
            }
        }
        // «котов в гугле»: место в конце.
        let (words, n) = split_words::<{ MAX_TEXT_CHARS / 2 }>(body)?;
        let words = &words[..n];
        let [.., prep, place] = words else {
            return None;
        };
        if is_in(prep, PREPS)
            && let Some((engine, score)) = self.engine_of(place)
        {
            let cut = body.rfind(prep).unwrap_or(body.len());
            return search(engine, &body[..cut]).map(|k| (k, score));
        }
        if talk::is_file_talk(body) {
            return query_kind(body, |q| ActionKind::FindFile { query: q }).map(|k| (k, 1.0));
        }
        None
    }

    pub(super) fn engine_of(&mut self, w: &str) -> Option<(WebEngine, f32)> {
        Self::world_lookup(&mut self.world.engines, &[trim_edges(w)])
    }
}

/// Стоит ли русское имя после предлога так, как в словаре: «на яндекс», а не «на яндексе».
fn is_bare(name: &str) -> bool {
    let last = trim_edges(name).chars().last();
    last.is_some_and(|c| !c.is_ascii() && !"аеиоуыэюяйь".contains(c))
}

/// Действие из текста хозяина; пустой и слишком длинный текст — не действие.
pub(super) fn query_kind(
    text: &str,
    make: impl FnOnce(Target) -> ActionKind,
) -> Option<ActionKind> {
    let text = trim_edges(text);
    (!text.is_empty() && text.chars().count() <= MAX_TEXT_CHARS).then(|| make(Target::new(text)))
}

/// Слова о сроке, которых разбор часа не понял: «на восемь в будни», «на 8 таблетки вечером». Это не
/// дело, и просьбу решает мозг.
const UNHEARD: &[&str] = &[
    "будни",
    "выходные",
    "утром",
    "днем",
    "вечером",
    "ночью",
    "утра",
    "дня",
    "вечера",
    "ночи",
];

/// «Поставь напоминание на девять …», «запиши напоминание …»: то же, что «напомни …». Отдаёт слова, как
/// они стояли бы после «напомни».
pub(super) fn after_reminder(verb: Verb, body: &str) -> Option<String> {
    let sets = matches!(verb, Verb::SetTimer | Verb::Create | Verb::Remember);
    let (noun, rest) = split_word(strip_lead(body, &["мне", "новое", "ещё", "еще"]));
    let on = is_in(split_word(rest).0, &["на"]);
    (sets && has_stem(noun, &["напоминани", "напоминалк"]))
        .then(|| if on { alarm(rest) } else { rest.to_owned() })
}

/// Напоминание, которое просили словом «будильник» или «разбуди»: оно звенит, пока его не погасят, и
/// узнают его по началу текста. `plain`: весь текст, если о деле не сказано.
fn as_alarm(mut kind: ActionKind, plain: &str) -> Option<ActionKind> {
    if let ActionKind::Remind { text, .. } | ActionKind::RemindAt { text, .. } = &mut kind {
        let about = text.as_str();
        if about.split_whitespace().any(|w| is_in(w, UNHEARD)) {
            return None;
        }
        *text = match about {
            // «На семь на завтра»: предлог остался от дня.
            "" | "на" => Target::new(plain),
            about => Target::new(&format!("{ALARM}: {about}")),
        };
    }
    Some(kind)
}

/// Поиск в сети.
pub(super) fn search(engine: WebEngine, query: &str) -> Option<ActionKind> {
    query_kind(strip_lead(query, &["мне"]), |q| ActionKind::WebSearch {
        engine,
        query: q,
    })
}

/// «На диске файл список гостей», «у меня на компьютере папку отпуск»: искать везде рука умеет и так, а
/// эти слова она приняла бы за имя.
fn file_on_disk(body: &str) -> Option<&str> {
    const EVERYWHERE: &[&str] = &["диске", "компьютере", "компе", "пк", "ноутбуке", "ноуте"];
    let body = strip_lead(body, &["мне", "у", "меня"]);
    let (on, rest) = split_word(body);
    let (place, rest) = split_word(rest);
    let (mark, name) = split_word(rest);
    let marked = is_in(mark, FILE_MARKS) || is_in(mark, FOLDER_MARKS);
    (is_in(on, &["на", "в"]) && is_in(place, EVERYWHERE) && marked && !name.is_empty())
        .then_some(name)
}
