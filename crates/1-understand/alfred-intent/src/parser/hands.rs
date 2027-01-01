//! Руки внутри программ в живой фразе: «нажми …», «напечатай …», «открой меню …».
//!
//! Глагол узнаётся по звучанию так же, как у открытия и закрытия, но порог один и высокий:
//! нажатие и ввод меняют данные, ошибка слуха тут дороже. Остаток фразы после глагола —
//! текст хозяина, он целиком уходит в [`Target`] и дальше нигде не пишется.

use alfred_domain::{ActionKind, AppId, Target};
use alfred_fuzzy::{Lookup, VerbId};

use super::own_words::split_told;
use super::row::QUOTES;
use super::{MAX_TARGET_WORDS, MIN_CONFIDENCE_CLOSE, Parser, word};
use crate::Parsed;
use crate::catalog::without_maker;
use crate::command::{MENU_WORDS, PRESS_WORDS, TYPE_WORDS, strip_ka, strip_polite};
use crate::compound::is_known_verb;
use crate::normalize::{eq_fold, fold_char, split_word, trim_edges};

/// Слова перед именем элемента, которые имя не часть: «нажми на кнопку Сохранить».
const LEAD: &[&str] = &[
    "на",
    "по",
    "кнопку",
    "кнопка",
    "кнопке",
    "пункт",
    "ссылку",
    "вкладку",
    "галочку",
    "флажок",
    "элемент",
];
/// Имя элемента длиннее этого — скорее целая фраза, чем кнопка.
const MAX_PRESS_WORDS: usize = 6;
/// Предел набираемого текста за одну просьбу.
const MAX_TEXT_CHARS: usize = 500;
/// Слова, после которых текст — «сообщение кому-то», а не набор в окне: это дело мозга.
const MESSAGE_WORDS: &[&str] = &[
    "маме",
    "папе",
    "бабушке",
    "дедушке",
    "жене",
    "мужу",
    "брату",
    "сестре",
    "сыну",
    "дочке",
    "дочери",
    "другу",
    "подруге",
    "коллеге",
    "начальнику",
    "боссу",
    "шефу",
    "врачу",
    "клиенту",
    "учителю",
    "ему",
    "ей",
    "им",
    "нам",
    "мне",
    "всем",
    "в",
    "во",
    "на",
    "для",
    "по",
    "к",
    "ко",
    "телеграм",
    "телеграмм",
    "телегу",
    "ватсап",
    "вацап",
    "whatsapp",
    "вайбер",
    "viber",
    "почту",
    "почте",
    "чат",
    "чате",
    "сообщение",
    "письмо",
    "смс",
    "sms",
    "вк",
    "вконтакте",
    "slack",
    "слак",
    "дискорд",
    "discord",
];
/// Слова-пояснения в начале диктовки: «напечатай текст привет».
const TEXT_LEAD: &[&str] = &["текст", "слово", "слова"];
/// Слова перед названием программы в хвосте «… в программе блокнот».
const APP_FILLERS: &[&str] = &["программе", "приложении", "окне"];
/// Предлоги перед названием программы.
const IN_WORDS: &[&str] = &["в", "во"];
/// Слова, которыми в пути меню разделяют пункты вместо запятой.
const PATH_JOINERS: &[&str] = &["потом", "затем"];

/// «Напечатай это», «… этот документ», «… на принтере»: просят печать на бумаге.
fn means_paper(text: &str) -> bool {
    const THIS: &[&str] = &["это", "этот", "эту", "его", "её", "ее", "их", "весь", "всю"];
    const THING: &[&str] = &[
        "документ",
        "лист",
        "страницу",
        "файл",
        "таблицу",
        "презентацию",
        "письмо",
        "отчёт",
        "отчет",
    ];
    let words: Vec<&str> = text.split_whitespace().map(trim_edges).collect();
    let is = |w: &str, list: &[&str]| list.iter().any(|l| eq_fold(w, l));
    match words[..] {
        [one] => is(one, THIS) || is(one, THING),
        [one, two] if is(one, THIS) && is(two, THING) => true,
        _ => words.iter().any(|w| eq_fold(w, "принтере")),
    }
}

impl Parser {
    /// Разбирает руки внутри программ. `None` — фраза не про них.
    pub(super) fn hands<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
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
        let verb_word = strip_ka(word(text, self.spans.get(i)?));
        let (id, conf) = self.verbs.verb(verb_word)?;
        if conf < MIN_CONFIDENCE_CLOSE {
            return None;
        }
        // Нажатие и ввод меняют данные, а по звучанию «выйти» совпадает с «введи»:
        // слух принимается, только если слово начинается так же, как одна из настоящих форм.
        if matches!(id, VerbId::PRESS | VerbId::TYPE)
            && !starts_like(
                verb_word,
                if id == VerbId::PRESS {
                    PRESS_WORDS
                } else {
                    TYPE_WORDS
                },
            )
        {
            return None;
        }
        let from = |k: usize| self.spans.get(k).map_or(text.len(), |s| s.0);
        match id {
            VerbId::PRESS => {
                let rest = &text[from(i + 1)..];
                self.press(rest, conf)
            }
            VerbId::TYPE => {
                // От глагола, а не от первого слова: перед ним бывает открывающая кавычка.
                let rest = &text[self.spans[i].1..];
                let writes = eq_fold(verb_word, "напиши")
                    || eq_fold(verb_word, "напишите")
                    || eq_fold(verb_word, "написать");
                self.type_text(rest, conf, writes)
            }
            VerbId::OPEN => {
                let menu = word(text, self.spans.get(i + 1)?);
                if !MENU_WORDS.iter().any(|m| eq_fold(menu, m)) {
                    return None;
                }
                let rest = &text[from(i + 2)..];
                self.menu(rest, conf)
            }
            _ => None,
        }
    }

    /// Граница действия внутри рук: сильные связки и « и » перед известным глаголом.
    pub(super) fn split_clause<'a>(
        &mut self,
        rest: &'a str,
        strong: bool,
    ) -> (&'a str, Option<&'a str>) {
        let verbs = &mut self.verbs;
        split_told(rest, strong, &mut |w| {
            is_known_verb(w)
                || verbs
                    .verb(strip_ka(trim_edges(w)))
                    // «выйти» звучит как «введи»: нажатие и ввод по слуху границей не служат.
                    .is_some_and(|(id, c)| {
                        c >= MIN_CONFIDENCE_CLOSE && id != VerbId::PRESS && id != VerbId::TYPE
                    })
        })
    }

    fn press<'a>(&mut self, rest: &'a str, confidence: f32) -> Option<Parsed<'a>> {
        let mut rest = trim_edges(rest);
        loop {
            let (w, tail) = split_word(rest);
            // Пояснение без имени («нажми на кнопку») имени не даёт: остаток станет пустым.
            if LEAD.iter().any(|l| eq_fold(trim_edges(w), l)) {
                rest = tail;
            } else {
                break;
            }
        }
        let (body, tail) = self.split_clause(rest, true);
        let (name, app) = self.split_app(body);
        let name = strip_polite(name);
        if name.is_empty() || name.split_whitespace().count() > MAX_PRESS_WORDS {
            return None;
        }
        // «Нажми пробел» это клавиша, кнопки с таким именем нет.
        if app.is_none()
            && let Some(key) = super::keys::spoken_key(name)
        {
            return Some(Parsed {
                kind: ActionKind::Key { key },
                tail,
                confidence,
            });
        }
        // «Нажми альт таб»: просят прошлое окно, а не кнопку.
        if super::asks_previous_window(name) {
            return None;
        }
        Some(Parsed {
            kind: ActionKind::Press {
                app,
                target: Target::new(name),
            },
            tail,
            confidence,
        })
    }

    fn type_text<'a>(
        &mut self,
        rest: &'a str,
        confidence: f32,
        writes: bool,
    ) -> Option<Parsed<'a>> {
        // Края ниже обрезаются вместе с кавычкой, поэтому она ищется до этого.
        let quoted = quotes_text(rest);
        let mut rest =
            rest.trim_start_matches(|c: char| !c.is_alphanumeric() && !QUOTES.contains(&c));
        let (w, tail) = split_word(rest);
        if !tail.is_empty() && TEXT_LEAD.iter().any(|l| eq_fold(w, l)) {
            rest = tail;
        }
        if let Some((text, after)) = in_quotes(rest) {
            return self.typed_whole(text, after, confidence);
        }
        rest = trim_edges(rest);
        // «напиши маме …» — это сообщение человеку, а не набор в окне: решает мозг.
        if writes && (addressed_to_someone(rest) || needs_composing(rest)) {
            return None;
        }
        if !quoted && (names_place(rest) || describes_text(rest) || !writes && names_genre(rest)) {
            return None;
        }
        let (body, tail) = self.split_clause(rest, true);
        let text = strip_polite(body);
        // «Напечатай это»: на бумаге, а не слово «это» в документ хозяина.
        if !writes && means_paper(text) {
            return None;
        }
        if text.is_empty() || text.chars().count() > MAX_TEXT_CHARS {
            return None;
        }
        Some(Parsed {
            kind: ActionKind::TypeText {
                text: Target::new(text),
            },
            tail,
            confidence,
        })
    }

    /// Набор дословно: внутри кавычек «и закрой» это текст. После них бывает только новая просьба, а
    /// «напиши «кот» прописными» понимает мозг.
    fn typed_whole<'a>(
        &mut self,
        text: &str,
        after: &'a str,
        confidence: f32,
    ) -> Option<Parsed<'a>> {
        let (manner, tail) = self.split_clause(after, true);
        let fits = !text.is_empty() && text.chars().count() <= MAX_TEXT_CHARS;
        (fits && strip_polite(manner).is_empty()).then(|| Parsed {
            kind: ActionKind::TypeText {
                text: Target::new(text),
            },
            tail,
            confidence,
        })
    }

    fn menu<'a>(&mut self, rest: &'a str, confidence: f32) -> Option<Parsed<'a>> {
        let (body, tail) = self.split_clause(trim_edges(rest), false);
        let (name, app) = self.split_app(body);
        let path = join_path(name);
        if path.is_empty() {
            return None;
        }
        Some(Parsed {
            kind: ActionKind::MenuSelect {
                app,
                path: Target::new(&path),
            },
            tail,
            confidence,
        })
    }

    /// Отделяет хвост «в <программе>»: `(имя элемента, программа)`. Не нашёл — всё имя, без программы.
    pub(super) fn split_app<'a>(&mut self, body: &'a str) -> (&'a str, Option<AppId>) {
        let starts: Vec<usize> = body
            .split_whitespace()
            .map(|w| w.as_ptr() as usize - body.as_ptr() as usize)
            .collect();
        // Программа — от одного до четырёх последних слов (с пояснением «в программе …»).
        for take in 1..=4 {
            let Some(at) = starts.len().checked_sub(take + 1) else {
                break;
            };
            let prep = &body[starts[at]..starts[at + 1]];
            if !IN_WORDS.iter().any(|p| eq_fold(trim_edges(prep), p)) {
                continue;
            }
            let mut cand = trim_edges(&body[starts[at + 1]..]);
            loop {
                let (w, tail) = split_word(cand);
                if !tail.is_empty() && APP_FILLERS.iter().any(|f| eq_fold(trim_edges(w), f)) {
                    cand = tail;
                } else {
                    break;
                }
            }
            if let Some(app) = self.resolve_app(cand) {
                return (trim_edges(&body[..starts[at]]), Some(app));
            }
        }
        (body, None)
    }

    /// Программа по словам хозяина: точный каталог, затем падежи и слух.
    pub(super) fn resolve_app(&mut self, phrase: &str) -> Option<AppId> {
        self.resolve_app_at(phrase, MIN_CONFIDENCE_CLOSE)
    }

    /// То же с нужной уверенностью слуха.
    pub(super) fn resolve_app_at(&mut self, phrase: &str, floor: f32) -> Option<AppId> {
        if let Some(app) = self.catalog.resolve(phrase) {
            return Some(app);
        }
        self.heard_app(phrase, floor)
            .or_else(|| self.heard_app(without_maker(phrase.trim())?, floor))
    }

    /// Программа, чьё имя звучит как вся фраза.
    fn heard_app(&mut self, phrase: &str, floor: f32) -> Option<AppId> {
        let mut words = [""; MAX_TARGET_WORDS];
        let mut count = 0;
        for w in phrase.split_whitespace() {
            *words.get_mut(count)? = trim_edges(w);
            count += 1;
        }
        if count == 0 {
            return None;
        }
        let Lookup::Found(m) = self.lexicon.lookup(&words[..count]) else {
            return None;
        };
        (m.start == 0 && m.words_used == count && m.score >= floor)
            .then(|| self.catalog.app_at(m.value).cloned())
            .flatten()
    }
}

/// Слова, после которых «напиши …» просит сочинить: тема («о море», «про кота»), жанр («стих»,
/// «письмо», «код») или качество («красиво», «коротко»). Печатать такое буквально нельзя.
const COMPOSE_LEADS: &[&str] = &[
    "о",
    "об",
    "обо",
    "про",
    "для",
    "на",
    "как",
    "что",
    "чтобы",
    "какой",
    "какую",
    "какое",
    // Место в документе: «под названием слоган», «внизу дату».
    "под",
    "над",
    "рядом",
    "возле",
    "внизу",
    "вверху",
    "снизу",
    "сверху",
];
const COMPOSE_WORDS: &[&str] = &[
    "стих",
    "стихи",
    "стихотворение",
    "стишок",
    "песню",
    "песня",
    "письмо",
    "письма",
    "рассказ",
    "статью",
    "статья",
    "сказку",
    "историю",
    "эссе",
    "сочинение",
    "поздравление",
    "пост",
    "твит",
    "резюме",
    "код",
    "программу",
    "скрипт",
    "функцию",
    "ответ",
    "ответа",
    "черновик",
    "отзыв",
    "описание",
    "заявление",
    "план",
    "список",
    "речь",
    "шутку",
    "анекдот",
    "тост",
    "объявление",
    "биографию",
    "отчёт",
    "отчет",
    "сообщение",
    "сценарий",
    "слоган",
    "лозунг",
    "девиз",
    "приглашение",
    "инструкцию",
    "рецепт",
    "вывод",
    "заметку",
    "записку",
    "абзац",
    "формулу",
    "предложение",
    "тему",
    "красиво",
    "коротко",
    "подробно",
    "смешной",
    "смешную",
    "короткий",
    "короткую",
    "длинный",
    "длинную",
    "вежливо",
    "официально",
];

/// Просит ли «напиши …» что-то сочинить, а не напечатать сказанное дословно.
fn needs_composing(rest: &str) -> bool {
    let first = trim_edges(split_word(rest).0);
    COMPOSE_LEADS.iter().any(|l| eq_fold(first, l)) || has_genre(rest)
}

/// Сказано, куда вписать, а не что: «введи в поиск чайник», «напечатай тут привет на трёх языках».
/// Дословно это не печатают. Пароль и код мозгу не отдаём, даже если наберётся лишнее слово.
fn names_place(rest: &str) -> bool {
    const PLACES: &[&str] = &[
        "в",
        "во",
        "на",
        "под",
        "над",
        "после",
        "перед",
        "между",
        "рядом",
        "внизу",
        "вверху",
        "снизу",
        "сверху",
        "сюда",
        "туда",
        "тут",
        "там",
        "здесь",
    ];
    let said = |w: &str, list: &[&str]| list.iter().any(|p| eq_fold(trim_edges(w), p));
    said(split_word(rest).0, PLACES) && !names_secret(rest)
}

/// Назван ли пароль или код: сами слова после него мозгу незачем знать.
pub(super) fn names_secret(text: &str) -> bool {
    const SECRETS: &[&str] = &["код", "пароль", "пин", "пинкод"];
    let is_secret = |w: &str| SECRETS.iter().any(|s| eq_fold(trim_edges(w), s));
    text.split_whitespace().any(is_secret)
}

fn has_genre(rest: &str) -> bool {
    rest.split_whitespace()
        .any(|w| COMPOSE_WORDS.iter().any(|c| eq_fold(trim_edges(w), c)))
}

/// «Напечатай короткое объявление»: назван вид текста, а не сам текст. С числом это готовое
/// значение («введи код 4512»): оно печатается как есть и мозгу не уходит.
fn names_genre(rest: &str) -> bool {
    !rest.contains(|c: char| c.is_ascii_digit()) && has_genre(rest)
}

/// Сказано, О ЧЁМ текст: «записку соседу, что завтра шумно», «пару строк о том, как доехать».
/// Готовые слова хозяина так не вводятся, а если это всё же они, мозг напечатает их дословно.
fn describes_text(rest: &str) -> bool {
    let mut before = "";
    rest.split_whitespace().skip(1).any(|w| {
        let word = trim_edges(w);
        let about = eq_fold(before, "о") || eq_fold(before, "об");
        let hit =
            ["что", "чтобы"].iter().any(|c| eq_fold(word, c)) || (about && eq_fold(word, "том"));
        before = word;
        hit
    })
}

/// Хозяин сам отделил готовый текст: кавычками или двоеточием.
fn quotes_text(rest: &str) -> bool {
    rest.contains(['«', '»', '"', '„', '“', '”', ':'])
}

/// Слова в кавычках и то, что сказано после них: «сохрани и закрой» и нажми энтер.
fn in_quotes(said: &str) -> Option<(&str, &str)> {
    let inside = said.strip_prefix(QUOTES)?;
    let (text, after) = inside.split_once(QUOTES)?;
    Some((text.trim(), after))
}

/// Похоже ли, что «напиши …» адресовано человеку или мессенджеру: слово-получатель в тексте
/// или имя в дательном падеже с заглавной буквы в начале.
fn addressed_to_someone(rest: &str) -> bool {
    if rest
        .split_whitespace()
        .any(|w| MESSAGE_WORDS.iter().any(|m| eq_fold(trim_edges(w), m)))
    {
        return true;
    }
    let first = trim_edges(split_word(rest).0);
    let mut chars = first.chars();
    let capital = chars.next().is_some_and(char::is_uppercase);
    capital
        && first.chars().count() >= 3
        && ["е", "у", "ю", "ам", "ям"]
            .iter()
            .any(|e| first.to_lowercase().ends_with(e))
}

/// Первые две буквы слова совпадают с началом одной из форм (без учёта регистра и «ё»).
fn starts_like(word: &str, forms: &[&str]) -> bool {
    let head = |s: &str| -> [Option<char>; 2] {
        let mut it = s.chars().map(fold_char);
        [it.next(), it.next()]
    };
    let w = head(word);
    forms.iter().any(|f| head(f) == w)
}

/// Путь меню: слова «потом»/«затем» между пунктами становятся запятыми.
fn join_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for w in s.split_whitespace() {
        if PATH_JOINERS.iter().any(|j| eq_fold(trim_edges(w), j)) {
            out.push(',');
        } else {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(w);
        }
    }
    trim_edges(&out).to_owned()
}
