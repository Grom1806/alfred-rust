//! Счёт в одно действие: «посчитай 125 на 8», «сколько будет пятнадцать процентов от трёх тысяч».
//!
//! Отвечает код, без модели. Фраза должна разобраться целиком, до последнего слова: всё, что
//! длиннее одного действия или неясно, решает мозг.

use numbers::{mark, number, token};
pub(crate) use numbers::{ordinal, spoken};

/// Знаков после запятой в числах хозяина, не больше.
const MAX_SCALE: u32 = 4;
/// Самое большое число фразы, в долях `10^MAX_SCALE`: произведение двух таких влезает в `i128`.
const MAX_UNITS: i128 = 1_000_000_000_000 * ONE;
const ONE: i128 = 10_i128.pow(MAX_SCALE);
/// Знаков после запятой в ответе деления.
const SHOWN: u32 = 4;

/// Посчитанное.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sum {
    /// Ответ хозяину: «125 умножить на 8 равно 1000».
    pub answer: String,
    /// То же клавишами калькулятора: «125*8=». `None`: дробные числа там пишутся по-разному.
    pub keys: Option<String>,
    /// Просили посчитать именно в калькуляторе.
    pub in_calculator: bool,
    /// Итог в долях `10^SHOWN` и точен ли он: с ним сверяется показанное калькулятором.
    value: i128,
    exact: bool,
}

impl Sum {
    /// Тот ли итог показал калькулятор: «Отображать как 1 000». `None`: числа там не разобрать.
    #[must_use]
    pub fn agrees(&self, display: &str) -> Option<bool> {
        let at = display.find(|c: char| c.is_ascii_digit())?;
        let (before, body) = display.split_at(at);
        let before = before.trim_end().to_lowercase();
        let negative = ["-", "−", "минус", "minus"]
            .iter()
            .any(|sign| before.ends_with(sign));
        let body = body.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
        let gap = |c: char| matches!(c, ',' | '.' | '\'' | '’') || c.is_whitespace();
        if !body.chars().all(|c| c.is_ascii_digit() || gap(c)) {
            return None;
        }
        let one = 10_i128.pow(SHOWN);
        // «1,000» бывает и тысячей: последний знак делит тройки, если ждём целое.
        let threes = body.split(gap).skip(1).all(|g| g.len() == 3);
        let (whole, part) = match body.rsplit_once([',', '.']) {
            Some(cut) if self.value % one != 0 || !threes => cut,
            _ => (body, ""),
        };
        let whole: String = whole.chars().filter(char::is_ascii_digit).collect();
        let kept: String = part.chars().take(SHOWN as usize).collect();
        let shown = whole.parse::<i128>().ok()?.checked_mul(one)?
            + format!("{kept:0<width$}", width = SHOWN as usize)
                .parse::<i128>()
                .ok()?;
        let shown = if negative { -shown } else { shown };
        // Наше деление округлено, у калькулятора знаков больше.
        Some(if self.exact {
            shown == self.value && part.len() == kept.len()
        } else {
            (shown - self.value).abs() <= 1
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    PercentOf,
}

/// Посчитать фразу; `None` — это не счёт в одно действие.
#[must_use]
pub fn sum(phrase: &str) -> Option<Sum> {
    // «15%» это число и знак, как «15 %».
    // «5!» посреди счёта это уже другое действие, а в конце просто восклицание.
    if phrase
        .trim_end()
        .trim_end_matches(['!', '?', '.'])
        .contains('!')
    {
        return None;
    }
    let spaced = phrase.replace('%', " % ");
    let folded: Vec<String> = spaced.split_whitespace().map(token).collect();
    let mut words: Vec<&str> = folded
        .iter()
        .map(String::as_str)
        .filter(|w| !w.is_empty() && !matches!(*w, "альфред" | "пожалуйста" | "а" | "ну"))
        .collect();
    // «Посчитай в калькуляторе…», «…на калькуляторе»: место, а не часть счёта.
    let place = words
        .windows(2)
        .position(|w| matches!(w, ["в" | "на", "калькуляторе"]));
    if let Some(at) = place {
        words.drain(at..at + 2);
    }
    // «Умножь 125 на 8», «раздели 100 на 4»: действие сказано глаголом, между числами «на».
    let (verb, rest) = match words.as_slice() {
        ["посчитай" | "сосчитай" | "подсчитай" | "вычисли", rest @ ..] => {
            (None, rest)
        }
        ["сколько", "будет" | "это", rest @ ..] => (None, rest),
        ["умножь" | "перемножь", rest @ ..] => (Some(Op::Mul), rest),
        ["раздели" | "подели", rest @ ..] => (Some(Op::Div), rest),
        _ => return None,
    };
    let (left, used) = number(rest)?;
    let rest = &rest[used..];
    let (op, rest) = match (verb, rest) {
        (Some(op), ["на", rest @ ..]) => (op, rest),
        (None, ["плюс" | "+", rest @ ..]) => (Op::Add, rest),
        (None, ["минус" | "-" | "−" | "–", rest @ ..]) => (Op::Sub, rest),
        (None, ["умножить" | "помножить" | "умноженное", "на", rest @ ..]) => {
            (Op::Mul, rest)
        }
        // «Сто двадцать пять на восемь» в счёте значит умножение; ответ называет его вслух.
        (None, ["на" | "x" | "х" | "×" | "*", rest @ ..]) => (Op::Mul, rest),
        (
            None,
            [
                "разделить" | "поделить" | "делить" | "деленное",
                "на",
                rest @ ..,
            ]
            | ["/" | "÷" | ":", rest @ ..],
        ) => (Op::Div, rest),
        (None, ["процент" | "процента" | "процентов" | "%", "от", rest @ ..]) => {
            (Op::PercentOf, rest)
        }
        _ => return None,
    };
    let (right, used) = number(rest)?;
    let sum = (used == rest.len())
        .then(|| count(left, op, right))
        .flatten()?;
    // Просили там, а набрать кодом нельзя: решает мозг.
    (place.is_none() || sum.keys.is_some()).then_some(Sum {
        in_calculator: place.is_some(),
        ..sum
    })
}

/// Все числа фразы цифрами, как бы их ни сказали: «меньше десяти», «второй слайд», «двести
/// тысяч». Для процентов ещё доля и множители: «наценка 30 процентов» в формуле это 1.3.
#[must_use]
pub fn numbers_said(phrase: &str) -> Vec<String> {
    let spaced = phrase.replace('%', " % ");
    let folded: Vec<String> = spaced.split_whitespace().map(token).collect();
    let words: Vec<&str> = folded.iter().map(String::as_str).collect();
    let mut said = Vec::new();
    let mut at = 0;
    while at < words.len() {
        let Some((value, used)) = number(&words[at..]) else {
            said.extend(
                ordinal(words[at])
                    .or_else(|| mark(words[at]))
                    .map(|n| n.to_string()),
            );
            at += 1;
            continue;
        };
        at += used;
        // «Двадцать пятая строка» это одно число, «ещё один слайд» вовсе не число.
        let tens = value / ONE % 100;
        if value % ONE == 0
            && tens >= 20
            && tens % 10 == 0
            && let Some(unit) = words.get(at).and_then(|w| ordinal(w)).filter(|n| *n < 10)
        {
            said.push((value / ONE + i128::from(unit)).to_string());
            at += 1;
            continue;
        }
        if value == ONE && at > used && words[at - used - 1] == "еще" {
            continue;
        }
        let mut say = |v: i128| said.push(show(v, MAX_SCALE).replace(',', "."));
        say(value);
        let percent = words
            .get(at)
            .is_some_and(|w| *w == "%" || w.starts_with("процент"));
        if percent && value % 100 == 0 {
            // Целые множители («на 100 процентов» это 2) не отличить от чужого числа.
            for part in [value / 100, ONE + value / 100, ONE - value / 100] {
                if part % ONE != 0 {
                    say(part);
                }
            }
        }
    }
    said
}

fn count(a: i128, op: Op, b: i128) -> Option<Sum> {
    // Ответ в долях `10^scale` и точен ли он.
    let (value, scale, exact) = match op {
        Op::Add => (a + b, MAX_SCALE, true),
        Op::Sub => (a - b, MAX_SCALE, true),
        Op::Mul => (a * b, MAX_SCALE * 2, true),
        Op::PercentOf => (a * b, MAX_SCALE * 2 + 2, true),
        Op::Div => {
            if b == 0 {
                return None;
            }
            let wide = a * 10_i128.pow(SHOWN);
            // Округление половины вверх; оба числа неотрицательные.
            ((wide + b / 2) / b, SHOWN, wide % b == 0)
        }
    };
    if !exact && value == 0 {
        // Ответ меньше последнего показанного знака.
        return None;
    }
    let (left, right) = (show(a, MAX_SCALE), show(b, MAX_SCALE));
    let words = match op {
        Op::Add => "плюс",
        Op::Sub => "минус",
        Op::Mul => "умножить на",
        Op::Div => "разделить на",
        Op::PercentOf => "% от",
    };
    let space = if op == Op::PercentOf { "" } else { " " };
    let is = if exact {
        "равно"
    } else {
        "примерно равно"
    };
    let answer = format!("{left}{space}{words} {right} {is} {}", show(value, scale));
    let keys = (a % ONE == 0 && b % ONE == 0).then(|| match op {
        Op::Add => format!("{left}+{right}="),
        Op::Sub => format!("{left}-{right}="),
        Op::Mul => format!("{left}*{right}="),
        Op::Div => format!("{left}/{right}="),
        // Кнопка «%» в разных режимах калькулятора считает по-разному, а так везде одинаково.
        Op::PercentOf => format!("{left}*{right}/100="),
    });
    Some(Sum {
        answer,
        keys,
        in_calculator: false,
        value: if scale >= SHOWN {
            value / 10_i128.pow(scale - SHOWN)
        } else {
            value * 10_i128.pow(SHOWN - scale)
        },
        exact,
    })
}

/// Число словами цифр: «-12,5», лишние нули убраны.
fn show(value: i128, scale: u32) -> String {
    let one = 10_i128.pow(scale);
    let sign = if value < 0 { "-" } else { "" };
    let value = value.abs();
    let part = format!("{:0width$}", value % one, width = scale as usize);
    let part = part.trim_end_matches('0');
    let comma = if part.is_empty() { "" } else { "," };
    format!("{sign}{}{comma}{part}", value / one)
}

mod numbers;

#[cfg(test)]
mod tests;
