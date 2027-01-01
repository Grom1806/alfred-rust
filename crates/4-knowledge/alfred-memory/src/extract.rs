//! Что хозяин сказал о себе, без модели: «запомни, что…», «меня зовут…», «я учусь…», «мой брат…».
//! Остальное приносит мозг строкой `remember`, но и там остаются только слова хозяина
//! ([`own_fact`]): чужой текст с экрана фактом о хозяине не становится.

use crate::error::MemoryError;
use crate::fact::{NewFact, Remembered, Subject};
use crate::memory::Memory;
use crate::secret::is_sensitive;
use crate::text::tokens;

use alfred_fuzzy::edge_fold as norm;

/// Длиннее этого рассказ, а не факт, слов.
const MAX_WORDS: usize = 25;

/// Глаголы, после которых идёт текст для другого места или человека, а не о хозяине.
const DICTATES: &[&str] = &[
    "напиши",
    "напишите",
    "напечатай",
    "набери",
    "введи",
    "вставь",
    "ответь",
    "отправь",
    "передай",
    "скажи",
    "переведи",
    "прочитай",
    "прочти",
    "продиктую",
    "диктую",
    "исправь",
    "замени",
    "добавь",
    "сделай",
    "создай",
    "составь",
    "найди",
    "придумай",
];
/// Начала слов чужого рассказа и просьб к защите: ни то ни другое не факт о хозяине.
const NOT_MINE: &[&str] = &[
    "пишет",
    "пишут",
    "написал",
    "говорит",
    "говорят",
    "прочитал",
    "цитат",
    "подтвержд",
    "спрашива",
    "защит",
    "разреша",
];
/// «Я …»: дела и привычки, которые верны и завтра.
const I_DO: &[&str] = &[
    "живу",
    "работаю",
    "учусь",
    "занимаюсь",
    "родился",
    "родилась",
    "переехал",
    "переехала",
    "предпочитаю",
    "ненавижу",
    "курю",
    "решил",
    "решила",
];
/// «Мой …»: люди и вещи хозяина.
pub(crate) const MINE: &[&str] = &[
    "жена",
    "муж",
    "сын",
    "дочь",
    "дочка",
    "мама",
    "папа",
    "отец",
    "мать",
    "брат",
    "сестра",
    "друг",
    "подруга",
    "начальник",
    "учитель",
    "учительница",
    "врач",
    "кот",
    "кошка",
    "собака",
    "проект",
    "фирма",
    "компания",
    "адрес",
    "школа",
];
/// Слова, после которых обычно идёт просьба, а не рассказ («мой проект открой»).
const ASKS: &[&str] = &[
    "открой",
    "покажи",
    "закрой",
    "запусти",
    "удали",
    "сохрани",
    "проверь",
];

/// Слова после `from`, без знаков на краях; `None`, если ничего не осталось.
fn tail(words: &[&str], from: usize) -> Option<String> {
    let t = words.get(from..)?.join(" ");
    let t = t.trim_matches(|c: char| c.is_whitespace() || ",:—-".contains(c));
    (!t.is_empty()).then(|| t.to_owned())
}

fn fact(subject: Subject, text: String, pinned: bool) -> NewFact {
    NewFact {
        pinned,
        ..NewFact::owner_said(subject, text)
    }
}

/// Разбирает одно предложение.
fn sentence(words: &[&str], pinned: bool) -> Option<NewFact> {
    let n: Vec<String> = words.iter().map(|w| norm(w)).collect();
    let at = |i: usize| n.get(i).map_or("", String::as_str);
    match (at(0), at(1), at(2)) {
        ("запомни", ..) => {
            let from = if at(1) == "что" { 2 } else { 1 };
            let rest = tail(words, from)?;
            let inner: Vec<&str> = rest.split_whitespace().collect();
            Some(sentence(&inner, true).unwrap_or_else(|| fact(Subject::Owner, rest, true)))
        }
        ("меня", "зовут", _) => {
            tail(words, 2).map(|name| fact(Subject::Owner, format!("Хозяина зовут {name}"), true))
        }
        ("я", "люблю", _) => {
            tail(words, 2).map(|x| fact(Subject::Preference, format!("Хозяин любит {x}"), pinned))
        }
        ("я", "не", "люблю") => tail(words, 3)
            .map(|x| fact(Subject::Preference, format!("Хозяин не любит {x}"), pinned)),
        ("мой", "день", "рождения") => {
            let skip = usize::from(matches!(at(3), "это" | "будет"));
            tail(words, 3 + skip)
                .map(|d| fact(Subject::Owner, format!("День рождения хозяина: {d}"), true))
        }
        _ => story(words, &n, pinned),
    }
}

/// Рассказ о себе: пишется словами хозяина как есть.
fn story(words: &[&str], n: &[String], pinned: bool) -> Option<NewFact> {
    let skip = |i: usize| {
        let often = [
            "теперь",
            "сейчас",
            "недавно",
            "обычно",
            "всегда",
            "никогда",
            "не",
        ];
        i + n[i.min(n.len())..]
            .iter()
            .take_while(|w| often.contains(&w.as_str()))
            .count()
    };
    let at = |i: usize| n.get(i).map_or("", String::as_str);
    let about = match at(0) {
        "я" => I_DO.contains(&at(skip(1))) && words.len() > skip(1) + 1,
        "мой" | "моя" | "мое" | "мои" => MINE.contains(&at(1)) && words.len() > 2,
        "у" if at(1) == "меня" => at(2).starts_with("аллерги"),
        "мне" => at(1) == "нельзя" && words.len() > 2,
        "мы" => matches!(at(skip(1)), "договорились" | "решили") && words.len() > skip(1) + 1,
        _ => false,
    };
    let asks = n.iter().any(|w| ASKS.contains(&w.as_str()));
    (about && !asks).then(|| fact(Subject::Owner, words.join(" "), pinned))
}

/// Предложения фразы без вопросов.
fn statements(phrase: &str) -> impl Iterator<Item = &str> {
    phrase
        .split_inclusive(['.', '!', '?', ';', '\n'])
        .filter(|s| !s.ends_with('?'))
        .map(|s| s.trim_end_matches(['.', '!', ';', '\n']))
}

/// Говорит ли хозяин в предложении о себе.
fn of_self(sentence: &str) -> bool {
    const SELF: &[&str] = &[
        "я",
        "меня",
        "мне",
        "мной",
        "мой",
        "моя",
        "мое",
        "мои",
        "моего",
        "моей",
        "моих",
        "мы",
        "нас",
        "нам",
        "наш",
        "наша",
        "наше",
        "наши",
    ];
    sentence
        .split_whitespace()
        .any(|w| SELF.contains(&norm(w).as_str()))
}

/// Начинается ли предложение вопросом.
fn questions(sentence: &str) -> bool {
    const ASK: &[&str] = &[
        "что",
        "кто",
        "где",
        "куда",
        "откуда",
        "как",
        "когда",
        "почему",
        "зачем",
        "сколько",
        "какой",
        "какая",
        "какое",
        "какие",
        "чей",
        "чья",
        "чье",
        "чьи",
    ];
    let first = addressed(sentence).first().map(|w| norm(w));
    first.is_some_and(|w| ASK.contains(&w.as_str()))
}

/// Слова предложения без обращения «Альфред».
fn addressed(sentence: &str) -> Vec<&str> {
    let mut words: Vec<&str> = sentence.split_whitespace().collect();
    if words.first().is_some_and(|w| norm(w) == "альфред") {
        words.remove(0);
    }
    words
}

/// Диктует ли хозяин текст или просит сделать что-то с чужим.
fn dictates(phrase: &str) -> bool {
    addressed(phrase)
        .iter()
        .take(2)
        .any(|w| DICTATES.contains(&norm(w).as_str()))
}

/// Находит в фразе явные факты. Пустой результат - «ничего явного, пусть решает мозг».
#[must_use]
pub fn extract(phrase: &str) -> Vec<NewFact> {
    if dictates(phrase) {
        return Vec::new();
    }
    statements(phrase)
        .filter_map(|s| {
            let words = addressed(s);
            let told = words.first().is_some_and(|w| norm(w) == "запомни");
            let foreign = || {
                let low: Vec<String> = words.iter().map(|w| norm(w)).collect();
                low.iter()
                    .any(|w| NOT_MINE.iter().any(|p| w.starts_with(p)))
            };
            if !told && (words.len() > MAX_WORDS || foreign()) {
                return None;
            }
            sentence(&words, false)
        })
        .collect()
}

/// Факт, который приносит мозг, словами хозяина из его фразы `said`. Мозг видел экран, поэтому
/// его пересказ берётся, только если все слова в нём хозяйские; иначе остаётся то предложение
/// хозяина, о котором речь. `None`: хозяин этого не говорил.
#[must_use]
pub fn own_fact(text: &str, said: &str) -> Option<String> {
    // Вопрос ничего о хозяине не говорит, и без знака тоже: «что тут на экране».
    let told = || statements(said).filter(|s| !questions(s));
    let mine: Vec<String> = told().flat_map(tokens).collect();
    let need: Vec<String> = tokens(text)
        .into_iter()
        .filter(|w| !w.starts_with("хозя"))
        .collect();
    let known = |w: &String| mine.contains(w);
    if need.is_empty() {
        return None;
    }
    if need.iter().all(known) {
        return Some(text.trim().to_owned());
    }
    let hits = |s: &str| {
        let have = tokens(s);
        need.iter().filter(|w| have.contains(w)).count()
    };
    // Своими словами мозг пересказал бы только рассказ хозяина о себе, не «запомни, что на экране».
    let best = told().filter(|s| of_self(s)).max_by_key(|s| hits(s))?;
    let words = addressed(best);
    // Одно общее слово не значит, что речь о том же.
    (hits(best) * 2 >= need.len() && words.len() <= MAX_WORDS).then(|| words.join(" "))
}

impl Memory {
    /// Запоминает всё явное из фразы хозяина; возвращает, что записано.
    pub fn learn(&mut self, phrase: &str) -> Result<Vec<Remembered>, MemoryError> {
        extract(phrase)
            .into_iter()
            // Секретное из фразы молча пропускаем: остальное из неё запоминается.
            .filter(|f| !is_sensitive(&f.text))
            .map(|f| self.remember_with(f))
            .collect()
    }

    /// Запомнить по просьбе «запомни …»: «я люблю чай» и «запомни, я люблю чай» это один факт.
    pub fn remember_said(&mut self, text: &str) -> Result<Remembered, MemoryError> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let known = sentence(&words, true);
        self.remember_with(known.unwrap_or_else(|| fact(Subject::Owner, text.to_owned(), false)))
    }
}
