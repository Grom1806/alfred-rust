//! Программа, названная живыми словами: «выведи X вперёд», «достань X из трея», «спрячь X»,
//! «зайди в X», «открой мне X», «X на передний план».
//!
//! Всё решает имя: просьба понята, только если названное целиком оказалось установленной
//! программой. Иначе это не про окно («верни звук», «подними громкость», «достань файл»), и
//! разбор идёт дальше, к мозгу. Имя, которое лишь похоже («курс» и Cursor), помечается догадкой
//! ([`Parser::guessed`]): по догадке можно показать открытое окно, но не запускать закрытое. Закрывать отсюда нельзя: вольное имя для этого слишком зыбко.

use alfred_domain::{ActionKind, AppId};
use alfred_fuzzy::phonetic_key;

use super::{MIN_CONFIDENCE_CLOSE, Parser, word};
use crate::Parsed;
use crate::command::{FILLERS, FULLSCREEN, Verb, command, strip_ka, strip_polite};
use crate::compound;
use crate::normalize::{eq_fold, trim_edges};
use crate::sites::SITES;

/// Показать окно.
const SHOW: &[&str] = &[
    "выведи",
    "выведите",
    "вывести",
    "вытащи",
    "вытащить",
    "достань",
    "достать",
    "подними",
    "поднять",
    "верни",
    "верните",
    "вернуть",
    "вернись",
    "вернуться",
];
/// Убрать окно с глаз.
const HIDE: &[&str] = &[
    "спрячь",
    "спрячьте",
    "спрятать",
    "скрой",
    "скройте",
    "скрыть",
];
/// Войти в программу: открыть, если она закрыта.
const ENTER: &[&str] = &["зайди", "зайдите", "зайти"];
/// Перейти именно в программу. «Покажи» сюда не входит: показывают что угодно.
const SWITCH: &[&str] = &[
    "переключись",
    "переключиться",
    "перейди",
    "перейти",
    "switch",
];
/// «Давай в X»: без предлога это не просьба.
const COME: &[&str] = &["давай", "пошли", "го"];
/// Куда или откуда: имени не касается.
const PLACES: &[&[&str]] = &[
    &["на", "передний", "план"],
    &["на", "первый", "план"],
    &["поверх", "всех"],
    &["вперед"],
    &["наверх"],
    &["обратно"],
    &["назад"],
    &["из", "трея"],
    &["с", "трея"],
    &["в", "трей"],
];
/// Сколько первых записей [`PLACES`] понятны и без глагола: «X на передний план».
const PLACES_ALONE: usize = 4;
/// Слова, которыми поясняют, что за программа; сами по себе они ничего не называют.
const KIND_WORDS: &[&str] = &[
    "десктоп",
    "desktop",
    "лаунчер",
    "launcher",
    "клиент",
    "client",
    "рп",
    "rp",
];
/// Как звучат английские буквы: сокращения в названиях читают по ним («ви пи эн»).
const LETTERS: &[(&str, char)] = &[
    ("эйч", 'h'),
    ("джей", 'j'),
    ("джи", 'g'),
    ("кей", 'k'),
    ("кью", 'q'),
    ("экс", 'x'),
    ("уай", 'y'),
    ("зет", 'z'),
    ("эй", 'a'),
    ("би", 'b'),
    ("си", 'c'),
    ("ди", 'd'),
    ("эф", 'f'),
    ("ай", 'i'),
    ("эл", 'l'),
    ("эм", 'm'),
    ("эн", 'n'),
    ("оу", 'o'),
    ("пи", 'p'),
    ("ар", 'r'),
    ("эс", 's'),
    ("ти", 't'),
    ("ви", 'v'),
    ("и", 'e'),
    ("ю", 'u'),
];
/// Короче сокращение не узнаём: «пи», «ди» это просто слоги.
const MIN_LETTERS: usize = 3;
/// Самое длинное имя программы, слов.
const MAX_NAME_WORDS: usize = 4;
/// Падежные окончания, которые слышны у имён программ.
const CASES: &[&str] = &["ом", "а", "у", "е"];
/// Короче этого слово по падежу не обрезаем.
const MIN_CASED_CHARS: usize = 5;

fn is_in(w: &str, list: &[&str]) -> bool {
    list.iter().any(|l| eq_fold(w, l))
}

/// Глагол, который разбирает только [`Parser::app_phrase`]: нечёткому слуху он похож на другой.
pub(super) fn is_window_verb(w: &str) -> bool {
    is_in(w, SHOW) || is_in(w, HIDE)
}

/// Срезать с начала или с конца указание места.
fn without_place<'a, 'b>(words: &'a [&'b str], places: &[&[&str]]) -> Option<&'a [&'b str]> {
    let same = |a: &[&str], b: &[&str]| a.iter().zip(b).all(|(a, b)| eq_fold(a, b));
    places.iter().find_map(|p| {
        let rest = words.len().checked_sub(p.len()).filter(|n| *n > 0)?;
        if same(&words[rest..], p) {
            Some(&words[..rest])
        } else {
            same(&words[..p.len()], p).then(|| &words[p.len()..])
        }
    })
}

/// Слово, прочитанное по английским буквам: «джипити» → `gpt`.
fn spelled(word: &str) -> Option<String> {
    if word.is_empty() {
        return Some(String::new());
    }
    LETTERS.iter().find_map(|(sound, letter)| {
        let mut rest = spelled(word.strip_prefix(sound)?)?;
        rest.insert(0, *letter);
        Some(rest)
    })
}

/// Согласных, с которых слово узнаётся и без точных гласных.
const MIN_CONSONANTS: usize = 3;

/// Звучание имени без самих гласных, только их места: «стим» и Steam читаются одинаково, а «курс»
/// и Cursor, «диск» и Discord нет. `None`: согласных мало, судить не по чему.
fn frame(key: &str) -> Option<String> {
    // `j` в названиях говорят и «ж», и «дж».
    // «Пауэр» и «павер» одно слово: `w` между гласными пишут и так, и так.
    let key = key.replace("тш", "ш").replace("ауи", "афи");
    let mut out = String::with_capacity(key.len());
    for c in key.chars() {
        let c = if matches!(c, 'а' | 'и' | 'у') {
            '_'
        } else {
            c
        };
        // Двойные на стыке слов («софт тимс») слышны как одна.
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    (out.chars().filter(|c| *c != '_').count() >= MIN_CONSONANTS).then_some(out)
}

/// Слово и то, от чего оно могло быть падежом: «оперу» → «опера», «стима» → «стим».
fn nominative(said: &str) -> Vec<String> {
    let mut forms = vec![said.to_owned()];
    if said.chars().count() < MIN_CASED_CHARS || said.is_ascii() {
        return forms;
    }
    if let Some(stem) = CASES.iter().find_map(|end| said.strip_suffix(end)) {
        forms.push(stem.to_owned());
        forms.push(format!("{stem}а"));
    }
    forms
}

/// Глагол просит саму программу: после него и часть её имени значит программу.
pub(super) fn is_direct(verb: Verb, word: &str) -> bool {
    verb == Verb::Open || verb == Verb::Focus && is_in(word, SWITCH)
}

impl Parser {
    /// Имя программы в последней разобранной просьбе только похоже на сказанное. Закрытую
    /// программу по такому имени запускать нельзя.
    #[must_use]
    pub fn guessed(&self, kind: &ActionKind) -> bool {
        let (ActionKind::OpenApp { app }
        | ActionKind::FocusApp { app }
        | ActionKind::MaximizeApp { app }) = kind
        else {
            return false;
        };
        self.guess.as_ref() == Some(app)
    }

    /// Запомнить, точно ли `said` (слова слитно) называет программу.
    pub(super) fn note_guess(&mut self, app: &AppId, said: &str) {
        self.guess = (!self.surely(app, said)).then(|| app.clone());
    }

    /// Сказанное и есть имя программы: звучит так же, в падеже, читается так же с латиницы,
    /// записано иначе в таблице сайтов или это целые первые слова имени («рокстар» и Rockstar
    /// Games Launcher). Последнее только в прямой просьбе о программе и для имени латиницей, с
    /// которого не начинается другая программа: первое русское слово обычно значит само себя
    /// («верни управление», «открой редактор»).
    fn surely(&self, app: &AppId, said: &str) -> bool {
        let said = crate::normalize::fold(said);
        let site = SITES.iter().find(|s| is_in(&said, s.words));
        if site.is_some_and(|s| {
            s.words
                .iter()
                .any(|w| self.catalog.resolve(w).as_ref() == Some(app))
        }) {
            return true;
        }
        let key = |phrase: &str| {
            let mut key = String::new();
            for w in phrase.split_whitespace() {
                phonetic_key(w, &mut key);
            }
            key
        };
        let heard: Vec<(String, Option<String>)> = nominative(&said)
            .iter()
            .map(|form| {
                let key = key(form);
                let shape = frame(&key);
                (key, shape)
            })
            .collect();
        let same = |name: &str| {
            let name = key(name);
            let shape = frame(&name);
            heard
                .iter()
                .any(|(k, f)| *k == name || f.is_some() && *f == shape)
        };
        // «Фото» и Photos: множественное число латинского имени по-русски не говорят.
        let single = |name: &str| {
            name.is_ascii()
                && name.len() > MIN_CASED_CHARS
                && name.strip_suffix(['s', 'S']).is_some_and(same)
        };
        let whole = |name: &str| {
            let mut forms = Vec::new();
            super::case_forms(name, &mut forms);
            same(name) || single(name) || forms.iter().any(|f| same(f))
        };
        let begins = |name: &str| {
            name.is_ascii()
                && name
                    .match_indices(char::is_whitespace)
                    .any(|(end, _)| same(&name[..end]))
        };
        let names = |own: bool| {
            self.catalog
                .entries()
                .filter(move |(id, _)| (*id == app) == own)
                .flat_map(|(_, names)| names.iter().map(|n| &**n))
        };
        names(true).any(whole)
            || self.direct
                && said.chars().count() >= MIN_CASED_CHARS
                && names(true).any(begins)
                && !names(false).any(|name| whole(name) || begins(name))
    }

    /// Разобрать просьбу об окне названной программы: имя расслышано не хуже `floor`. `None`:
    /// она не про это.
    pub(super) fn app_phrase<'a>(&mut self, text: &'a str, floor: f32) -> Option<Parsed<'a>> {
        self.index_spans(text);
        let n = self.spans.len();
        let mut i = 0;
        while i < n.min(2) && self.is_noise(word(text, &self.spans[i])) {
            i += 1;
        }
        let from = |s: &Self, k: usize| s.spans.get(k).map_or(text.len(), |sp| sp.0);
        let first = strip_ka(word(text, self.spans.get(i)?));
        let said = if is_in(first, SHOW) {
            Some(Verb::Focus)
        } else if is_in(first, HIDE) {
            Some(Verb::Minimize)
        } else if is_in(first, ENTER)
            || is_in(first, COME)
                && self
                    .spans
                    .get(i + 1)
                    .is_some_and(|s| is_in(word(text, s), &["в", "во"]))
        {
            Some(Verb::Open)
        } else {
            command(first).map(|c| c.verb)
        };
        if said == Some(Verb::Close) {
            return None;
        }
        self.direct = said.is_some_and(|verb| is_direct(verb, first));
        let (head, tail) = compound::split(&text[from(self, i + usize::from(said.is_some()))..]);
        let all: Vec<&str> = strip_polite(head)
            .split_whitespace()
            .map(trim_edges)
            .filter(|w| !w.is_empty())
            .collect();
        let mut name: &[&str] = &all;
        if said.is_none() {
            // Без глагола просьбу выдаёт только место.
            name = without_place(name, &PLACES[..PLACES_ALONE])?;
        } else if said == Some(Verb::Maximize) {
            name = without_place(name, &[FULLSCREEN]).unwrap_or(name);
        }
        name = without_place(name, PLACES).unwrap_or(name);
        while let [w, rest @ ..] = name
            && !rest.is_empty()
            && (is_in(w, FILLERS) || is_in(w, &["мне", "нам"]))
        {
            name = rest;
        }
        let app = self.app_named(name, floor)?;
        Some(Parsed {
            kind: match said.unwrap_or(Verb::Focus) {
                Verb::Open => ActionKind::OpenApp { app },
                Verb::Minimize => ActionKind::MinimizeApp { app },
                Verb::Maximize => ActionKind::MaximizeApp { app },
                Verb::Focus | Verb::Close => ActionKind::FocusApp { app },
            },
            tail: tail.filter(|t| !t.is_empty()),
            // Глагол здесь всегда узнан точно, сомнение бывает только в имени.
            confidence: if self.guess.is_some() { floor } else { 1.0 },
        })
    }

    /// Установленная программа по вольному имени: как есть, с поясняющим словом, в другом
    /// порядке, в падеже или с сокращением по буквам. Догадок по части имени нет.
    pub(in crate::parser) fn app_named(&mut self, name: &[&str], floor: f32) -> Option<AppId> {
        if name.is_empty() || name.len() > MAX_NAME_WORDS {
            return None;
        }
        if let Some(app) = self.app_or_its_site(&name.join(" "), floor) {
            return Some(app);
        }
        if let [rest @ .., last] = name
            && !rest.is_empty()
            && is_in(last, KIND_WORDS)
        {
            return self.app_named(rest, floor);
        }
        if let [a, b] = name
            && let Some(app) = self.named(&format!("{b} {a}"), MIN_CONFIDENCE_CLOSE)
        {
            return Some(app);
        }
        let folded: Vec<String> = name.iter().map(|w| crate::normalize::fold(w)).collect();
        self.app_by_letters(&folded)
            .or_else(|| self.app_in_case(&folded))
    }

    /// Программа по имени или по другому написанию того же имени из таблицы сайтов: одну и ту же
    /// службу зовут одинаково и на сайте, и в программе.
    fn app_or_its_site(&mut self, name: &str, floor: f32) -> Option<AppId> {
        if let Some(app) = self.named(name, floor) {
            return Some(app);
        }
        let site = SITES.iter().find(|s| is_in(name, s.words))?;
        site.words.iter().find_map(|w| self.catalog.resolve(w))
    }

    /// Программа по имени; догадка запоминается.
    fn named(&mut self, name: &str, floor: f32) -> Option<AppId> {
        let app = self.resolve_app_at(name, floor)?;
        self.note_guess(&app, &name.replace(' ', ""));
        Some(app)
    }

    fn app_by_letters(&mut self, name: &[String]) -> Option<AppId> {
        let at = name.iter().position(|w| spelled(w).is_some())?;
        let short: String = name[at..].iter().map_while(|w| spelled(w)).collect();
        // Буквы стоят в конце имени: «чат джи пи ти».
        if short.len() < MIN_LETTERS || name[at..].iter().any(|w| spelled(w).is_none()) {
            return None;
        }
        let mut full = name[..at].join(" ");
        if !full.is_empty() {
            full.push(' ');
        }
        full.push_str(&short);
        self.named(&full, MIN_CONFIDENCE_CLOSE)
    }

    fn app_in_case(&mut self, name: &[String]) -> Option<AppId> {
        let full = name.join(" ");
        if name.last()?.chars().count() < MIN_CASED_CHARS {
            return None;
        }
        CASES
            .iter()
            .find_map(|end| full.strip_suffix(end))
            .and_then(|stem| self.app_or_its_site(stem, MIN_CONFIDENCE_CLOSE))
    }
}
