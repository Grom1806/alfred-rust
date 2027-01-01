//! Просьба как образец: слова на местах, столбцы, числа и свои слова хозяина это роли.

use serde::{Deserialize, Serialize};

use crate::compose::orders;
use crate::table::{Table, low};

/// Больше слов одно название не занимает: длиннее это уже второе дело.
pub(crate) const MAX_OWN: usize = 5;
/// Длиннее просьба не обобщается.
const MAX_WORDS: usize = 40;
/// Больше разборов не перебирается.
const MAX_PARSES: usize = 64;

/// Вежливые слова: есть они или нет, просьба та же.
const POLITE: [&str; 6] = ["пожалуйста", "альфред", "мне", "please", "ну", "давай"];
/// Слова, которых в названии не бывает: после них идёт второе дело.
const JOINTS: [&str; 9] = [
    "и",
    "а",
    "потом",
    "затем",
    "также",
    "еще",
    "then",
    "and",
    "после",
];
/// Числа словами. «Один» сюда не входит: «на одну страницу» не число.
const NUMBERS: [(u64, &str); 37] = [
    (2, "два две двух two"),
    (3, "три трех three"),
    (4, "четыре четырех four"),
    (5, "пять пяти five"),
    (6, "шесть шести six"),
    (7, "семь семи seven"),
    (8, "восемь восьми eight"),
    (9, "девять девяти nine"),
    (10, "десять десяти ten"),
    (11, "одиннадцать одиннадцати"),
    (12, "двенадцать двенадцати"),
    (13, "тринадцать тринадцати"),
    (14, "четырнадцать четырнадцати"),
    (15, "пятнадцать пятнадцати"),
    (16, "шестнадцать шестнадцати"),
    (17, "семнадцать семнадцати"),
    (18, "восемнадцать восемнадцати"),
    (19, "девятнадцать девятнадцати"),
    (20, "двадцать двадцати twenty"),
    (30, "тридцать тридцати thirty"),
    (40, "сорок сорока forty"),
    (50, "пятьдесят пятидесяти fifty"),
    (60, "шестьдесят шестидесяти"),
    (70, "семьдесят семидесяти"),
    (80, "восемьдесят восьмидесяти"),
    (90, "девяносто девяноста"),
    (100, "сто ста hundred"),
    (200, "двести двухсот"),
    (300, "триста трехсот"),
    (400, "четыреста четырехсот"),
    (500, "пятьсот пятисот"),
    (600, "шестьсот шестисот"),
    (700, "семьсот семисот"),
    (800, "восемьсот восьмисот"),
    (900, "девятьсот девятисот"),
    (1000, "тысяча тысячи тысяч тысячу thousand"),
    (1_000_000, "миллион миллиона миллионов million"),
];

/// Число, названное этим словом.
fn numeral(word: &str) -> Option<u64> {
    let said = |w: &&(u64, &str)| w.1.split(' ').any(|f| f == word);
    NUMBERS.iter().find(said).map(|n| n.0)
}

/// Соседние слова одного числа: «двадцать пять», «три тысячи», «10 тысяч». `spelled`: прежнее
/// число сказано словами.
fn joined(before: u64, spelled: bool, next: u64) -> Option<u64> {
    if next >= 1000 {
        return (before < 1000).then_some(before * next);
    }
    let place = 10_u64.pow(next.checked_ilog10()? + 1);
    // «десять пять» это два числа.
    (spelled && before.is_multiple_of(place) && before % 100 != 10).then_some(before + next)
}

/// Слова, которые сужают или отменяют просьбу. В названии их не бывает, а приём, который такого
/// слова не знает, просьбу не повторяет.
pub(crate) const LIMITS: [&str; 16] = [
    "не",
    "нет",
    "ни",
    "без",
    "кроме",
    "только",
    "если",
    "лишь",
    "но",
    "вместо",
    "not",
    "without",
    "except",
    "only",
    "if",
    "but",
];
/// Знаки, от которых зависит смысл: «план + факт» и «план - факт» разные просьбы.
const SIGNS: &str = "><≥≤=≠+*×÷/&?₽$€£¥±^~";
/// Минус во всех видах.
const MINUS: [char; 4] = ['-', '−', '–', '—'];

/// Слово просьбы и где оно в ней стоит.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Word {
    pub(crate) low: String,
    pub(crate) from: usize,
    pub(crate) to: usize,
}

impl Word {
    /// Число, если слово это число.
    pub(crate) fn number(&self) -> Option<&str> {
        self.low
            .trim_start_matches('-')
            .starts_with(|c: char| c.is_ascii_digit())
            .then_some(&*self.low)
    }

    /// Знак действия, сравнения или валюты.
    pub(crate) fn sign(&self) -> bool {
        self.number().is_none() && !self.low.starts_with(char::is_alphanumeric)
    }

    /// Число так, как его сказали: дробную запятую на точку не меняем, для русской программы
    /// «1.5» может оказаться датой.
    pub(crate) fn figure(&self, text: &str) -> Option<String> {
        let low = self.number()?;
        if !low.contains('.') {
            return Some(low.to_owned());
        }
        let said = text[self.from..self.to].trim_start_matches(MINUS);
        let minus = if low.starts_with('-') { "-" } else { "" };
        Some(format!("{minus}{said}"))
    }

    /// Может ли слово быть частью названия, которое придумал хозяин.
    fn nameable(&self) -> bool {
        !self.sign() && !LIMITS.contains(&&*self.low)
    }
}

/// Слова просьбы. Числа одним словом с дробью и разрядами («1 000»), знак процента словом.
pub(crate) fn words(text: &str) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    let mut spelled = false;
    let mut chars = text.char_indices().peekable();
    while let Some((from, c)) = chars.next() {
        if c == '%' {
            out.push(Word {
                low: "процент".to_owned(),
                from,
                to: from + 1,
            });
            continue;
        }
        let minus = MINUS.contains(&c);
        // Минус между буквами это дефис, перед числом часть числа, отдельно стоящий действие.
        let apart = text[..from]
            .chars()
            .next_back()
            .is_none_or(|p| !p.is_alphanumeric());
        let next = chars.peek().map(|n| n.1);
        let negative = minus && apart && next.is_some_and(|n| n.is_ascii_digit());
        // «!=» это «не равно», а восклицание в конце просьбы ничего не меняет.
        let differs = c == '!' && next == Some('=');
        if SIGNS.contains(c) || differs || (minus && apart && !negative) {
            out.push(Word {
                low: if minus { "-".to_owned() } else { c.to_string() },
                from,
                to: from + c.len_utf8(),
            });
            spelled = false;
            continue;
        }
        if !(c.is_alphanumeric() || negative) {
            continue;
        }
        let digit = c.is_ascii_digit() || negative;
        let mut to = from + c.len_utf8();
        while let Some(&(at, n)) = chars.peek() {
            let point = digit
                && matches!(n, '.' | ',')
                && text[at + 1..].starts_with(|c: char| c.is_ascii_digit());
            if !(n.is_alphanumeric() || point) {
                break;
            }
            to = at + n.len_utf8();
            chars.next();
        }
        let mut word = low(&text[from..to]);
        if digit {
            word = word.replace(',', ".").replace(MINUS, "-");
        }
        let number = numeral(&word);
        if let Some(n) = number {
            // Между словами одного числа только пробел.
            if let Some(last) = out.last_mut()
                && text[last.to..from].trim().is_empty()
                && let Ok(before) = last.low.parse()
                && let Some(whole) = joined(before, spelled, n)
            {
                last.low = whole.to_string();
                last.to = to;
                spelled = true;
                continue;
            }
            word = n.to_string();
        }
        spelled = number.is_some();
        // «1 000»: разряды через пробел это одно число.
        if digit
            && word.len() == 3
            && let Some(last) = out.last_mut()
            && last.to + 1 == from
            && last.number().is_some_and(|n| !n.contains('.'))
        {
            last.low.push_str(&word);
            last.to = to;
            continue;
        }
        if !POLITE.contains(&&*word) {
            out.push(Word {
                low: word,
                from,
                to,
            });
        }
    }
    out
}

pub(crate) use alfred_fuzzy::same_word as same;

/// Столбец, который хозяин назвал этими словами подряд: вся шапка или одно её слово, если больше
/// ни в какой шапке такого нет.
pub(crate) fn column(said: &[Word], table: &Table) -> Option<u32> {
    let said: Vec<&str> = said.iter().map(|w| &*w.low).collect();
    let heads: Vec<(u32, Vec<String>)> = table
        .columns
        .iter()
        .map(|c| {
            let head = words(&c.name).into_iter().filter(|w| !w.sign());
            (c.index, head.map(|w| w.low).collect())
        })
        .collect();
    let only = |hit: &dyn Fn(&[String]) -> bool| {
        let mut found = heads.iter().filter(|(_, h)| hit(h));
        let one = found.next()?.0;
        found.next().is_none().then_some(one)
    };
    let whole = |h: &[String]| {
        h.len() == said.len() && h.iter().zip(&said).all(|(a, b)| same(a, b)) && !h.is_empty()
    };
    if heads.iter().any(|(_, h)| whole(h)) {
        return only(&whole);
    }
    let [one] = said.as_slice() else { return None };
    if one.chars().count() < 3 {
        return None;
    }
    only(&|h| h.iter().any(|w| same(w, one)))
}

/// Место в образце просьбы.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Spot {
    /// Это слово.
    Word(String),
    /// Столбец таблицы с этим номером роли.
    Column(usize),
    /// Число с этим номером роли.
    Number(usize),
    /// Свои слова хозяина: название нового столбца, искомое слово. Номер роли и сколько слов
    /// самое большее: в «маржа справа» второе слово уже не название.
    Own(usize, usize),
}

/// Чем заполнились роли.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Fill {
    /// Номера столбцов листа.
    pub(crate) columns: Vec<u32>,
    pub(crate) numbers: Vec<String>,
    pub(crate) own: Vec<String>,
}

fn put<T: PartialEq>(list: &mut Vec<T>, n: usize, value: T) -> bool {
    match list.get(n) {
        Some(old) => *old == value,
        // Роли пронумерованы по порядку появления.
        None if list.len() == n => {
            list.push(value);
            true
        }
        None => false,
    }
}

/// Все разборы просьбы по образцу. Без таблицы столбцом считаются любые слова: ответ лишь о том,
/// похожа ли просьба.
pub(crate) fn parses(spots: &[Spot], request: &str, table: Option<&Table>) -> Vec<Fill> {
    let words = words(request);
    let mut out = Vec::new();
    if words.len() <= MAX_WORDS {
        step(spots, &words, request, table, &Fill::default(), &mut out);
    }
    out
}

fn step(
    spots: &[Spot],
    words: &[Word],
    request: &str,
    table: Option<&Table>,
    fill: &Fill,
    out: &mut Vec<Fill>,
) {
    if out.len() >= MAX_PARSES {
        return;
    }
    let Some((spot, rest)) = spots.split_first() else {
        if words.is_empty() && !out.contains(fill) {
            out.push(fill.clone());
        }
        return;
    };
    match spot {
        Spot::Word(w) => {
            if words.first().is_some_and(|x| same(&x.low, w)) {
                step(rest, &words[1..], request, table, fill, out);
            }
        }
        Spot::Number(n) => {
            if let Some(value) = words.first().and_then(Word::number) {
                let mut fill = fill.clone();
                if put(&mut fill.numbers, *n, value.to_owned()) {
                    step(rest, &words[1..], request, table, &fill, out);
                }
            }
        }
        Spot::Column(n) => {
            for len in 1..=words.len().min(MAX_OWN) {
                let mut fill = fill.clone();
                let fits = match table {
                    Some(table) => {
                        column(&words[..len], table).is_some_and(|c| put(&mut fill.columns, *n, c))
                    }
                    None => true,
                };
                if fits {
                    step(rest, &words[len..], request, table, &fill, out);
                }
            }
        }
        Spot::Own(n, most) => {
            for len in 1..=words.len().min(*most) {
                let said = &words[..len];
                let last = &said[len - 1];
                // Второе дело не часть названия: «с названием итог, закрепи шапку».
                let apart = len > 1
                    && (orders(&last.low)
                        || request[said[len - 2].to..last.from]
                            .contains([',', ';', '.', ':', '\n']));
                if apart || JOINTS.contains(&&*last.low) || !last.nameable() {
                    break;
                }
                let mut fill = fill.clone();
                if put(&mut fill.own, *n, slice(request, said)) {
                    step(rest, &words[len..], request, table, &fill, out);
                }
            }
        }
    }
}

/// Слова просьбы как они сказаны.
pub(crate) fn slice(request: &str, said: &[Word]) -> String {
    match (said.first(), said.last()) {
        (Some(a), Some(b)) => request[a.from..b.to].to_owned(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::words;

    #[test]
    fn a_number_is_the_same_in_words_and_in_digits() {
        let low = |s: &str| {
            let list: Vec<String> = words(s).into_iter().map(|w| w.low).collect();
            list.join(" ")
        };
        for (said, meant) in [
            ("больше тысячи", "больше 1000"),
            ("выше двухсот пятидесяти", "выше 250"),
            ("10 тысяч", "10000"),
            ("три тысячи двести", "3200"),
            ("двадцать, пять", "20 5"),
            ("5 двадцать", "5 20"),
            ("сто процентов", "100 процентов"),
            ("факт > -100", "факт > -100"),
            ("план-факт – 5", "план факт - 5"),
            ("-1,5 $", "-1.5 $"),
        ] {
            assert_eq!(low(said), meant);
        }
    }
}
