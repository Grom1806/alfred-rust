//! Опыт: что Альфред делал сам или с мозгом, вышло ли это и почему нет.
//!
//! Одна запись после каждого дела, из любой программы. Сама запись ничего не повторяет: из неё
//! берутся подсказки мозгу и задания для учёбы.
//!
//! Данных хозяина в записи нет. Числа, слова в кавычках, имена, адреса и набранный текст
//! заменены пропусками, как и любое слово не из общего словаря; подписи кнопок вызывающий даёт только из карты программы.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::phrase::{same, words};
use crate::vocabulary::common_in_deed;

mod file;
mod fixed;

pub use file::Diary;

/// Вместо числа.
const NUMBER: &str = "{число}";
/// Вместо имени.
const NAME: &str = "{имя}";
/// Вместо любого другого текста.
const TEXT: &str = "{текст}";
/// Вместо незнакомого слова: оно может быть чьим-то именем.
const WORD: &str = "{слово}";
/// Вместо подписи или значения, о которых хозяин не говорил.
pub const HIDDEN: &str = "…";
/// После такого слова идёт текст самого хозяина.
const WRITES: [&str; 13] = [
    "напиш",
    "напечата",
    "впиш",
    "введ",
    "запиш",
    "продикт",
    "допиш",
    "замен",
    "назов",
    "назван",
    "переимен",
    "type",
    "write",
];
/// Почему шаг не вышел: сделан, но хозяин поправил дело.
const OWNER: &str = "owner corrected";
/// Больше шагов одно дело не хранит.
const MAX_STEPS: usize = 16;
const MAX_ASK: usize = 300;
/// Дольше этого дело стоит доучить.
const SLOW_MS: u32 = 5_000;
/// Прошлых путей в подсказке; остальное место для осечек.
const PATHS: usize = 2;
/// Строка подсказки мозгу.
const MAX_HINT: usize = 200;

/// Шаг дела, как его видит вызывающий.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tried {
    /// Команда без данных: `press Жирный`, `set Размер =`, `key ctrl+b`. Подпись только из карты
    /// программы, иначе [`HIDDEN`].
    pub does: String,
    /// Данные шага: набранный текст, адрес, имя файла. В запись они не попадут.
    pub data: Option<String>,
    /// Вышел ли шаг.
    pub ok: bool,
    /// Видно ли, что он подействовал, а не только что вызов ушёл.
    pub seen: bool,
    /// Почему не вышел, одним кодом.
    pub why: Option<String>,
}

/// Пройденный шаг в записи.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trip {
    /// Команда, на месте данных пропуски.
    pub does: String,
    /// Почему не вышел; `None`: вышел.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// Чем кончилось дело.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    /// Все шаги вышли, и это видно.
    Worked,
    /// Вышло, но с осечками по дороге.
    Fixed,
    /// Шаги прошли, а подействовали ли, не видно.
    Unseen,
    /// Не вышло.
    Failed,
}

/// Одно дело.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Experience {
    /// Программа впереди в начале дела.
    pub app: String,
    /// Её версия, если известна: после обновления старые осечки ничего не значат.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    /// Просьба с пропусками вместо данных.
    pub ask: String,
    /// Что делалось, по порядку.
    pub steps: Vec<Trip>,
    /// Чем кончилось.
    pub end: End,
    /// Как дело делалось или училось: [`WORK`] или код способа учёбы. По нему видно, каким
    /// способом Альфред учится быстрее.
    pub how: String,
    /// Что сказала отдельная строгая проверка итога. `None`: её не было, и слово мозга
    /// «готово» её не заменяет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    /// Чем хозяин поправил дело, с теми же пропусками, что в просьбе.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    /// Сколько заняло вместе с мозгом.
    pub ms: u32,
    /// Когда, секунды Unix.
    pub at: u64,
}

/// Дело, о котором пишется запись; поля как в [`Experience`], но ещё с данными хозяина.
#[derive(Debug, Clone, Copy)]
pub struct Case<'a> {
    /// Программа впереди в начале дела.
    pub app: &'a str,
    /// Её версия, если известна.
    pub version: &'a str,
    /// Просьба словами хозяина.
    pub request: &'a str,
    /// Все шаги, и неудачные.
    pub tried: &'a [Tried],
    /// Дело дошло до конца, а не брошено.
    pub finished: bool,
    /// [`WORK`] или код способа учёбы.
    pub how: &'a str,
    /// Итог строгой проверки, если она была.
    pub checked: Option<bool>,
    /// Сколько заняло.
    pub ms: u32,
    /// Когда, секунды Unix.
    pub at: u64,
}

/// Обычная просьба хозяина, не урок.
pub const WORK: &str = "work";

impl Experience {
    /// Запись о деле. `None`: записывать нечего.
    #[must_use]
    pub fn new(case: &Case<'_>) -> Option<Self> {
        let (request, tried) = (case.request, case.tried);
        if tried.is_empty() || request.len() > MAX_ASK {
            return None;
        }
        let data: Vec<&str> = tried.iter().filter_map(|t| t.data.as_deref()).collect();
        let ask = blank(request, &data);
        let numbers: Vec<String> = figures(request);
        let steps: Vec<Trip> = tried
            .iter()
            .take(MAX_STEPS)
            .map(|t| Trip {
                does: does(t, request, &numbers),
                why: (!t.ok).then(|| t.why.clone().unwrap_or_else(|| "failed".to_owned())),
            })
            .collect();
        let end = if !case.finished || case.checked == Some(false) || !tried.last()?.ok {
            End::Failed
        } else if tried.iter().any(|t| !t.ok) {
            End::Fixed
        } else if tried.iter().all(|t| t.seen) {
            End::Worked
        } else {
            End::Unseen
        };
        ask.contains(char::is_alphabetic).then(|| Self {
            app: case.app.to_owned(),
            version: case.version.to_owned(),
            ask,
            steps,
            end,
            how: case.how.to_owned(),
            checked: case.checked,
            fix: None,
            ms: case.ms,
            at: case.at,
        })
    }

    /// То, что привело к итогу, без осечек. `None`: итога нет или в пути есть скрытое.
    #[must_use]
    pub fn path(&self) -> Option<Vec<&str>> {
        // После поправки шаги только чинят сделанное: с начала так дело не сделать.
        if self.end == End::Failed || self.steps.len() == MAX_STEPS || self.corrected() {
            return None;
        }
        let path: Vec<&str> = self
            .steps
            .iter()
            .filter(|s| s.why.is_none())
            .map(|s| &*s.does)
            .collect();
        (!path.iter().any(|s| s.contains(HIDDEN))).then_some(path)
    }
}

/// Числа просьбы, как их сказали.
fn figures(request: &str) -> Vec<String> {
    let said = words(request);
    said.iter().filter_map(|w| w.figure(request)).collect()
}

fn does(tried: &Tried, request: &str, numbers: &[String]) -> String {
    let head = tried.does.split_whitespace();
    // Число в самой команде (`volume 30`) тоже данные; клавиши и подписи остаются.
    let head: Vec<&str> = head
        .map(|w| {
            if numbers.iter().any(|n| n == w) {
                NUMBER
            } else {
                w
            }
        })
        .collect();
    let head = head.join(" ");
    let Some(data) = &tried.data else { return head };
    let data = data.trim();
    let slot = if numbers.iter().any(|n| n == data) {
        NUMBER
    } else if !data.is_empty() && request.to_lowercase().contains(&data.to_lowercase()) {
        TEXT
    } else {
        HIDDEN
    };
    format!("{head} {slot}")
}

/// Просьба с пропусками. `data`: тексты из шагов дела, их слова скрываются в любом падеже.
fn blank(request: &str, data: &[&str]) -> String {
    let hidden: Vec<String> = data
        .iter()
        .flat_map(|d| words(d))
        .filter(|w| w.low.chars().count() > 2)
        .map(|w| w.low)
        .collect();
    let mut out: Vec<String> = Vec::new();
    let push = |word: &str, out: &mut Vec<String>| {
        // «Анна Петрова» это один пропуск, «10 и 20» два: между ними слово.
        if !(word.starts_with('{') && out.last().is_some_and(|l| l == word)) {
            out.push(word.to_owned());
        }
    };
    let mut rest = request;
    let mut first = true;
    while !rest.is_empty() {
        let open = rest.find(['«', '"', '“', '„']).unwrap_or(rest.len());
        let (plain, quoted) = rest.split_at(open);
        for raw in plain.split_whitespace() {
            let starts = std::mem::replace(&mut first, raw.ends_with(['.', '!', '?']));
            let word = raw.trim_matches(|c: char| !c.is_alphanumeric());
            if word.is_empty() {
                continue;
            }
            let low = word.to_lowercase();
            let inside: Vec<char> = word.chars().collect();
            let address = low.contains(['@', '/', '\\', '_'])
                || word.trim_matches('.').contains('.')
                    && !low.starts_with(|c: char| c.is_ascii_digit());
            // Ник, номер заказа, код: буквы вперемешку с цифрами.
            let mixed = low.chars().any(|c| c.is_ascii_digit());
            let slot = if low
                .chars()
                .all(|c| c.is_ascii_digit() || ",.:-%".contains(c))
            {
                NUMBER
            } else if address || mixed || hidden.iter().any(|h| same(h, &low)) {
                TEXT
            } else if !starts && inside[0].is_uppercase() {
                NAME
            } else if !common_in_deed(&low) && !WRITES.iter().any(|w| low.starts_with(w)) {
                WORD
            } else {
                push(&low, &mut out);
                if WRITES.iter().any(|w| low.starts_with(w)) {
                    // Дальше диктовка: где она кончается, не узнать.
                    out.push(TEXT.to_owned());
                    return out.join(" ");
                }
                continue;
            };
            push(slot, &mut out);
        }
        let mut chars = quoted.chars();
        let Some(mark) = chars.next() else { break };
        let close: &[char] = match mark {
            '«' => &['»'],
            '"' => &['"'],
            _ => &['”', '“'],
        };
        let inner = chars.as_str();
        push(TEXT, &mut out);
        // Кавычка не закрыта: всё до конца чужое.
        rest = inner
            .find(close)
            .and_then(|at| inner[at..].split_once(close).map(|p| p.1))
            .unwrap_or_default();
    }
    out.join(" ")
}

/// Одно и то же дело за всё время.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deed {
    /// Последний раз.
    pub last: Experience,
    /// Сколько раз просили.
    pub times: u32,
    /// Путь, который приводил к итогу, если он был.
    pub path: Option<Vec<String>>,
}

impl Deed {
    /// Насколько нужно доучить; ноль: не нужно.
    fn need(&self) -> u64 {
        let worst = match self.last.end {
            End::Failed => 4,
            End::Fixed => 3,
            End::Unseen => 2,
            End::Worked if self.last.ms > SLOW_MS => 1,
            End::Worked => return 0,
        };
        worst * u64::from(self.times)
    }
}

/// Дела по порядку записей: повторы сложены.
fn deeds(all: &[Experience]) -> Vec<Deed> {
    let mut found: BTreeMap<(&str, &str), Deed> = BTreeMap::new();
    for e in all {
        let path = e.path().map(|p| p.into_iter().map(str::to_owned).collect());
        found
            .entry((&e.app, &e.ask))
            .and_modify(|d| {
                // Обновилась программа: старый путь ещё годится как подсказка, но новый главнее.
                // Путь, который хозяин поправил, удачей не был.
                let before = d.path.take().filter(|_| !e.corrected());
                d.path = path.clone().or(before);
                d.last = e.clone();
                d.times = d.times.saturating_add(1);
            })
            .or_insert_with(|| Deed {
                last: e.clone(),
                times: 1,
                path,
            });
    }
    found.into_values().collect()
}

/// Похожа ли просьба: общих слов не меньше двух третей большей из них. Незнакомое слово общим не
/// считается: за двумя пропусками могут стоять разные слова.
fn alike(a: &str, b: &str) -> bool {
    let split = |s: &str| -> Vec<String> {
        let all = s.split_whitespace().filter(|w| w.chars().count() > 2);
        all.map(str::to_owned).collect()
    };
    let (a, b) = (split(a), split(b));
    let common = a
        .iter()
        .filter(|x| *x != WORD && b.iter().any(|y| same(x, y)));
    let common = common.count();
    common > 0 && common * 3 >= a.len().max(b.len()) * 2
}

/// Понятно ли по просьбе, что делать: обычных слов не меньше двух и больше, чем незнакомых.
fn clear(ask: &str) -> bool {
    let unknown = ask.split_whitespace().filter(|w| *w == WORD).count();
    let plain = |w: &&str| !w.starts_with('{') && w.chars().count() > 2;
    let known = ask.split_whitespace().filter(plain).count();
    known >= 2 && known > unknown
}

/// Та ли это просьба, если не смотреть на пропуски.
fn same_ask(ask: &str, request: &str) -> bool {
    let said = blank(request, &[]);
    let plain = |s: &str| -> Vec<String> {
        let all = s.split_whitespace().filter(|w| !w.starts_with('{'));
        all.map(str::to_owned).collect()
    };
    plain(ask) == plain(&said)
}

/// Чему доучиться, самое нужное первым.
fn homework(all: &[Experience], limit: usize) -> Vec<Deed> {
    let mut out: Vec<Deed> = deeds(all).into_iter().filter(|d| d.need() > 0).collect();
    out.sort_by_key(|d| std::cmp::Reverse((d.need(), d.last.at)));
    out.truncate(limit);
    out
}

/// Строки мозгу перед похожей просьбой: каким путём вышло и что здесь не выходит.
fn hints(all: &[Experience], app: &str, version: &str, request: &str, limit: usize) -> Vec<String> {
    let ask = blank(request, &[]);
    let here: Vec<&Experience> = all.iter().filter(|e| e.app == app).collect();
    let mut out: Vec<String> = Vec::new();
    let mut add = |line: String| {
        if line.chars().count() <= MAX_HINT && !out.contains(&line) && out.len() < limit {
            out.push(line);
        }
    };
    let known = deeds(all);
    let near = |d: &&Deed| d.last.app == app && alike(&d.last.ask, &ask);
    for d in known.iter().filter(near) {
        d.last.told_by_owner().into_iter().for_each(&mut add);
    }
    let mut like: Vec<(&Deed, &Vec<String>)> = known
        .iter()
        .filter(near)
        // Одна команда без подписи ни о чём не говорит.
        .filter_map(|d| Some((d, d.path.as_ref()?)))
        .filter(|(_, path)| path.iter().any(|s| s.contains(' ')))
        .collect();
    like.sort_by_key(|(d, _)| std::cmp::Reverse(d.last.at));
    for (d, path) in like.into_iter().take(PATHS) {
        let path = path.join("; ");
        add(format!(
            "в прошлый раз сделано так: «{}»: {path}",
            d.last.ask
        ));
    }
    // Шаг, который не вышел в этой версии и с тех пор ни разу не вышел.
    let mut broken: BTreeMap<&str, (&str, Option<&str>, u64)> = BTreeMap::new();
    for e in here.iter().filter(|e| e.version == version) {
        for (n, s) in e.steps.iter().enumerate() {
            match &s.why {
                None => {
                    broken.remove(&*s.does);
                }
                // Сам шаг исправен, неверным он был только для той просьбы.
                Some(why) if why == OWNER => {}
                Some(why) if !s.does.contains(HIDDEN) => {
                    let after = e.steps[n + 1..].iter().find(|s| s.why.is_none());
                    let instead = after
                        .filter(|_| e.end != End::Failed)
                        .map(|s| &*s.does)
                        .filter(|s| !s.contains(HIDDEN));
                    broken.insert(&s.does, (why, instead, e.at));
                }
                Some(_) => {}
            }
        }
    }
    let mut broken: Vec<_> = broken.into_iter().collect();
    broken.sort_by_key(|(_, (.., at))| std::cmp::Reverse(*at));
    for (does, (why, instead, _)) in broken {
        let instead = instead.map_or_else(String::new, |s| format!(", потом вышло: {s}"));
        add(format!("не вышло: {does} ({why}){instead}"));
    }
    out
}

#[cfg(test)]
mod tests;
