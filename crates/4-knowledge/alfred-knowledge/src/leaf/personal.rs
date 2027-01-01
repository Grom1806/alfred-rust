//! Нет ли в строке листка личного: чисел и имён из дела, набранного текста, адресов.
//!
//! Лучше потерять хорошую строку, чем записать чужое имя: незнакомое слово с большой буквы
//! пропускается, только если это подпись программы.

use super::deed::Deed;

/// Клавиши пишут с большой буквы и без подписи на экране.
const KEYS: &[&str] = &[
    "enter",
    "ctrl",
    "alt",
    "shift",
    "tab",
    "esc",
    "escape",
    "delete",
    "backspace",
    "home",
    "end",
    "insert",
    "win",
    "space",
    "pageup",
    "pagedown",
];

struct Word {
    /// Как написано.
    raw: String,
    /// Строчными, `ё` как `е`.
    low: String,
    /// С него начинается предложение: большая буква ничего не значит.
    first: bool,
}

impl Word {
    fn capital(&self) -> bool {
        self.raw.chars().next().is_some_and(char::is_uppercase)
    }
}

/// Слова по порядку. «::» это граница поля и значения, а не начало предложения.
fn words(text: &str) -> Vec<Word> {
    let mut out = Vec::new();
    let mut raw = String::new();
    let (mut first, mut colons) = (true, 0);
    for c in text.chars().chain([' ']) {
        if c.is_alphanumeric() {
            raw.push(c);
            continue;
        }
        if !raw.is_empty() {
            let low = raw.to_lowercase().replace('ё', "е");
            out.push(Word {
                raw: std::mem::take(&mut raw),
                low,
                first,
            });
            (first, colons) = (false, 0);
        }
        match c {
            ':' => {
                colons += 1;
                first = colons == 1;
            }
            '.' | '!' | '?' | '\n' => first = true,
            _ => {}
        }
    }
    out
}

/// Одно ли это слово в разных падежах. `least`: столько первых букв обязаны совпасть.
fn same(a: &str, b: &str, least: usize) -> bool {
    let both = crate::words::common(a, b);
    a == b || (both >= least && both + 2 >= a.chars().count().max(b.chars().count()))
}

/// Сайт или файл: точка между латинскими буквами, «vk.com», «report.pdf».
fn address(line: &str) -> bool {
    let latin = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphabetic());
    line.match_indices('.').any(|(at, _)| {
        latin(line[..at].chars().next_back()) && latin(line[at + 1..].chars().next())
    })
}

/// Есть ли в строке `line` личное из этих дел.
pub(super) fn personal(line: &str, deeds: &[Deed]) -> bool {
    if ["@", "://", "www.", ":\\", "_"]
        .iter()
        .any(|s| line.contains(s))
        || address(line)
    {
        return true;
    }
    let each = |pick: fn(&Deed) -> &[Box<str>]| {
        (deeds.iter().flat_map(pick))
            .map(|t| words(t))
            .collect::<Vec<_>>()
    };
    let mut labels = each(|d| &d.labels);
    let names = deeds.iter().flat_map(|d| &d.places);
    labels.extend(names.map(|p| words(&p.name)));
    let label = |w: &str, least| labels.iter().flatten().any(|l| same(&l.low, w, least));

    let mut own: Vec<Word> = each(|d| &d.own).into_iter().flatten().collect();
    // Имя в просьбе: большая буква посреди фразы.
    for said in (deeds.iter()).flat_map(|d| [Some(&d.asked), d.fixed.as_ref()]) {
        let said = said.map_or_else(Vec::new, |s| words(s));
        own.extend(said.into_iter().filter(|w| w.capital() && !w.first));
    }
    own.retain(|w| w.low.chars().count() >= 3 && !label(&w.low, 4));
    let seen: Vec<Word> = (deeds.iter().flat_map(|d| &d.steps))
        .flat_map(|s| words(&s.saw))
        .filter(Word::capital)
        .collect();

    // Слово с экрана, которое само не подпись, только похоже на неё: «Лена» рядом с «Лента».
    let exact = |w: &str| labels.iter().flatten().any(|l| l.low == w);
    let alike = |w: &str| seen.iter().any(|s| same(&s.low, w, 3) && !exact(&s.low));

    // Где бывают чужие имена, и строчными: «row лена». Верная строка иногда пропадёт, имя нет.
    let strict = deeds.iter().any(Deed::sees_foreign);

    let line = words(line);
    line.iter().enumerate().any(|(at, w)| {
        if w.raw.contains(|c: char| c.is_ascii_digit()) {
            let before = at.checked_sub(1).and_then(|b| line.get(b));
            return !number(w, before, &labels);
        }
        if own.iter().any(|o| same(&o.low, &w.low, 3)) {
            return true;
        }
        if strict && !exact(&w.low) && w.low.chars().count() >= 3 && alike(&w.low) {
            return true;
        }
        // «Сохранить»: так зовут кнопки и пункты меню, а не людей.
        let verb = w.low.ends_with("ть") || w.low.ends_with("ться");
        let known = exact(&w.low) || (label(&w.low, 3) && !alike(&w.low));
        if !w.capital() || verb || known || KEYS.contains(&w.low.as_str()) {
            return false;
        }
        // «ДД.ММ», «Ч», «КОГДА»: вид данных или слово разборщика. «ИВАНОВ» с экрана нет.
        let mut letters = w.raw.chars();
        let one = letters.next();
        if letters.all(|c| Some(c) == one) {
            return false;
        }
        let free = w.first || w.raw.chars().all(char::is_uppercase);
        !free || seen.iter().any(|s| same(&s.low, &w.low, 3))
    })
}

/// Число не из дела: нули как вид записи («0,00»), клавиша F5, часть подписи («Списать (2)»).
fn number(w: &Word, before: Option<&Word>, labels: &[Vec<Word>]) -> bool {
    let digits = w.low.trim_start_matches('f');
    let key = w.low.len() <= 3 && digits.len() + 1 == w.low.len();
    let zeros = w.low.chars().all(|c| c == '0');
    let plain = w.low.chars().all(|c| c.is_ascii_digit());
    let part = labels.iter().any(|l| {
        if plain {
            l.windows(2)
                .any(|p| p[1].low == w.low && before.is_some_and(|b| b.low == p[0].low))
        } else {
            l.iter().any(|x| x.low == w.low)
        }
    });
    zeros || part || (key && digits.chars().all(|c| c.is_ascii_digit()))
}
