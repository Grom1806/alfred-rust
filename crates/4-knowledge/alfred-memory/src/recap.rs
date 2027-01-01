//! «Что мы делали вчера», «итоги дня», «на чём я остановился»: рассказ о прошедшем по просьбам
//! самого хозяина, без мозга.
//!
//! Вопрос узнаётся не по готовой фразе, а по составу: время, слово о сделанном и служебные слова.
//! Осталось хоть одно слово сверх этого («что мы делали вчера с таблицей»), и вопрос уже о чём-то
//! своём: его ведёт мозг, а прошлое ему подаёт [`Memory::recall_talk`].

use std::collections::HashSet;

use alfred_fuzzy::lower_yo;

use crate::conversation::ConvEntry;
use crate::memory::Memory;
use crate::when::{WEEKDAYS, clock_time, common, date, local_day, named};

/// Столько дел называется вслух: больше на слух не удержать.
const TOLD: usize = 4;
/// Длиннее просьба вслух не читается, знаков.
const SAID_CHARS: usize = 70;
/// Ночью «сегодня» это ещё прошедший день: до этого часа он не кончился.
const NIGHT_ENDS: i64 = 4;
/// Насколько раньше последней просьбы искать настоящее дело, секунды.
const SAME_WORK: u64 = 12 * 60 * 60;
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

/// Одна просьба из прошлого.
#[derive(Clone, PartialEq, Eq)]
pub struct PastDeed {
    /// Слова хозяина, длинные обрезаны.
    pub said: String,
    /// Когда: «в 18:20», «вчера в 18:20».
    pub when: String,
    /// Не вышло.
    pub failed: bool,
}

/// Прошедшее, о котором спросил хозяин.
#[derive(Clone, PartialEq, Eq)]
pub struct Recap {
    /// Спросили, на чём остановились, а не что было за время.
    pub left_off: bool,
    /// За какое время: «сегодня», «вчера вечером». Пусто: время не названо.
    pub when: String,
    /// Время доходит до этой минуты: сюда относится и дело, оборванное только что.
    pub till_now: bool,
    /// Сколько разных просьб записано.
    pub total: usize,
    /// Время первой и последней из них, если всё это один день.
    pub hours: Option<(String, String)>,
    /// Главные, от старых к новым.
    pub deeds: Vec<PastDeed>,
}

/// Строка журнала: просьба и чем она кончилась.
#[derive(Clone, PartialEq, Eq)]
pub struct DiaryLine {
    /// Когда: «сегодня в 18:20».
    pub when: String,
    /// Слова хозяина, длинные обрезаны.
    pub said: String,
    /// Почему не вышло. Пусто: сделано.
    pub end: String,
}

/// Время, названное в вопросе: дни назад от первого до последнего и часы в сутках.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Asked {
    left_off: bool,
    days: Option<(i64, i64)>,
    part: Option<Part>,
}

/// Часть суток: слово для ответа, первый час и час после последнего.
type Part = (&'static str, i64, i64);

/// Служебные слова такого вопроса.
const FILL: &[&str] = &[
    "альфред",
    "пожалуйста",
    "мы",
    "я",
    "ты",
    "мне",
    "меня",
    "тебя",
    "нас",
    "нам",
    "у",
    "с",
    "со",
    "тобой",
    "мной",
    "вместе",
    "ну",
    "а",
    "и",
    "же",
    "вот",
    "там",
    "то",
    "это",
    "за",
    "в",
    "во",
    "на",
    "по",
    "о",
    "об",
    "весь",
    "все",
    "всю",
    "целый",
    "день",
    "дня",
    "коротко",
    "кратко",
    "вообще",
    "уже",
    "месте",
    "моменте",
    "помнишь",
    "можешь",
    "раз",
    "прошлый",
];
const LEAD: &[&str] = &[
    "напомни",
    "вспомни",
    "расскажи",
    "скажи",
    "перечисли",
    "подведи",
    "подведем",
    "подвести",
    "подытожь",
];
const ASKS: &[&str] = &["что", "чего", "чем", "какие", "каких"];
const PLACE: &[&str] = &["где", "каком", "котором", "чего"];
/// С этих слов начинается вопрос, а не дело: «какая погода», «сколько будет 5 на 5».
const QUESTION: &[&str] = &[
    "сколько",
    "какой",
    "какая",
    "какое",
    "какие",
    "кто",
    "что",
    "где",
    "куда",
    "откуда",
    "когда",
    "почему",
    "зачем",
    "как",
    "чем",
    "чей",
];
const DEEDS: &[&str] = &["дело", "дела", "дел", "делах", "просьбы", "просьб"];
/// Прошедшее время слов о деле: «делал», «делали», «занимались».
const DID: &[&str] = &[
    "делал",
    "сделал",
    "занимал",
    "работал",
    "успел",
    "просил",
    "попросил",
    "говорил",
    "обсуждал",
    "был",
];
const STOPPED: &[&str] = &["остановил", "закончил", "прервал", "бросил"];
const PARTS: [(&str, Part); 3] = [
    ("утром", ("утром", 4, 12)),
    ("днем", ("днём", 12, 17)),
    ("вечером", ("вечером", 17, 24)),
];

/// Слово это форма из `stems` с коротким окончанием: «делали», но не «делал-ось-бы».
fn form(word: &str, stems: &[&str]) -> bool {
    stems.iter().any(|s| {
        word.strip_prefix(s)
            .is_some_and(|end| ["", "а", "и", "о", "ся", "ась", "ись", "ось"].contains(&end))
    })
}

/// Разобрать вопрос. `today`: номер местного дня.
fn asked(phrase: &str, today: i64) -> Option<Asked> {
    let words: Vec<String> = phrase
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(lower_yo)
        .collect();
    // День недели этого дня: ноль понедельник, первый день эпохи четверг.
    let weekday = (today + 3).rem_euclid(7);
    let (mut days, mut part) = (None, None);
    let (mut did, mut stopped, mut sums, mut lead, mut deeds) = (false, false, false, false, false);
    let mut rest = words.iter().map(String::as_str).peekable();
    while let Some(word) = rest.next() {
        let day = match word {
            "сегодня" | "сегодняшний" | "сегодняшнего" => {
                Some((0, 0))
            }
            "вчера" | "вчерашний" | "вчерашнего" => Some((1, 1)),
            "позавчера" => Some((2, 2)),
            "неделю" | "недели" | "неделе" => Some((6, 0)),
            "этой" | "эту" => rest
                .next_if(|w| w.starts_with("недел"))
                .map(|_| (weekday, 0)),
            "прошлой" | "прошлую" => rest
                .next_if(|w| w.starts_with("недел"))
                .map(|_| (weekday + 7, weekday + 1)),
            _ => WEEKDAYS
                .iter()
                .position(|d| {
                    word.strip_prefix(d)
                        .is_some_and(|end| end.chars().count() <= 1)
                })
                .and_then(|d| i64::try_from(d).ok())
                .map(|d| (weekday - d).rem_euclid(7))
                .map(|n| if n == 0 { 7 } else { n })
                .map(|n| (n, n)),
        };
        if day.is_some() {
            // «Вчера и сегодня»: два времени одним ответом не назвать.
            if days.is_some() {
                return None;
            }
            days = day;
        } else if let Some((_, p)) = PARTS.iter().find(|(w, _)| *w == word) {
            part = Some(*p);
        } else if ["итог", "итоги"].contains(&word) {
            sums = true;
        } else if LEAD.contains(&word) {
            lead = true;
        } else if DEEDS.contains(&word) {
            deeds = true;
        } else if form(word, STOPPED) {
            stopped = true;
        } else if form(word, DID) || word == "сделано" {
            did = true;
        } else if !FILL.contains(&word) && !ASKS.contains(&word) && !PLACE.contains(&word) {
            return None;
        }
    }
    let has = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    let on_what = words.windows(2).any(|w| w[0] == "на" && w[1] == "чем");
    let of_day = days.is_some() || part.is_some();
    // «Чем всё закончилось» спрашивают о фильме или странице, «чем мы закончили» о делах.
    let ours = has(&["чем"]) && (of_day || deeds || has(&["мы", "я"]));
    let left_off = stopped && (on_what || ours || has(PLACE));
    let whole_day = sums && has(&["день", "дня"]);
    // «Где мы были вчера» не о делах, «сделал как вчера» не вопрос.
    let what = did && !has(&["где"]) && (has(ASKS) || lead && deeds);
    if !left_off && !(of_day && (what || sums) || whole_day) {
        return None;
    }
    Some(Asked {
        left_off,
        days: days.or((!left_off || part.is_some()).then_some((0, 0))),
        part,
    })
}

impl Asked {
    /// Утром спрашивают «что мы делали вечером»: это вчерашний вечер.
    fn settled(mut self, now: u64, offset_min: i32) -> Self {
        let local = i64::try_from(now).unwrap_or(0) + i64::from(offset_min) * 60;
        let ahead = self
            .part
            .is_some_and(|(_, start, _)| start * HOUR > local.rem_euclid(DAY));
        if ahead && self.days == Some((0, 0)) {
            self.days = Some((1, 1));
        }
        self
    }

    /// Промежуток в секундах Unix, конец не входит. `None`: время не названо.
    fn span(self, now: u64, offset_min: i32) -> Option<(u64, u64)> {
        let (first, last) = self.days?;
        let shift = i64::from(offset_min) * 60;
        let local = i64::try_from(now).unwrap_or(0) + shift;
        let today = local.div_euclid(DAY) * DAY;
        let (mut from, mut to) = (today - first * DAY, today - last * DAY + DAY);
        if let Some((_, start, end)) = self.part {
            (from, to) = (from + start * HOUR, from + end * HOUR);
        } else if (first, last) == (0, 0) && local - today < NIGHT_ENDS * HOUR {
            from += NIGHT_ENDS * HOUR - DAY;
        }
        let unix = |at: i64| u64::try_from(at - shift).unwrap_or(0);
        Some((unix(from), unix(to)))
    }

    fn name(self, today: i64) -> String {
        let day = match self.days {
            None => return String::new(),
            Some((0, 0)) => "сегодня".to_owned(),
            Some((1, 1)) => "вчера".to_owned(),
            Some((2, 2)) => "позавчера".to_owned(),
            Some((6, 0)) => "за последние семь дней".to_owned(),
            Some((first, last)) if first == last => date(today - first),
            Some((_, 0)) => "на этой неделе".to_owned(),
            Some(_) => "на прошлой неделе".to_owned(),
        };
        match self.part {
            Some((part, ..)) => format!("{day} {part}"),
            None => day,
        }
    }
}

/// Начало просьбы до целого слова.
fn short(said: &str) -> String {
    let said = said.trim().trim_end_matches(['.', '!']);
    let Some((end, _)) = said.char_indices().nth(SAID_CHARS) else {
        return said.to_owned();
    };
    let head = &said[..end];
    let head = head.rsplit_once(char::is_whitespace).map_or(head, |p| p.0);
    format!("{}…", head.trim_end_matches([',', ' ']))
}

/// Вопрос, а не дело: хозяин спрашивает, что сделано, а не о чём справлялся.
fn is_question(said: &str) -> bool {
    said.split(|c: char| !c.is_alphanumeric())
        .map(lower_yo)
        .find(|w| !w.is_empty() && w != "альфред")
        .is_some_and(|w| QUESTION.contains(&w.as_str()))
}

/// Сколько в просьбе слов о самом деле: «открой ютуб» весит меньше «собери таблицу расходов».
fn weight(turn: &ConvEntry) -> usize {
    turn.doc.terms().filter(|t| !common(t)).count()
}

impl Memory {
    /// Прошедшее, если фраза спрашивает о нём и больше ни о чём. `None`: просят другое. Ничего не
    /// записано: пустой список дел.
    #[must_use]
    pub fn recap(&self, phrase: &str) -> Option<Recap> {
        let now = self.clock.now();
        let offset = (self.opts.utc_offset)(now);
        let today = local_day(now, offset);
        let asked = asked(phrase, today)?.settled(now, offset);
        let span = asked.span(now, offset);
        let mut seen = HashSet::new();
        // Одна и та же просьба называется один раз, последним своим итогом.
        let mut found: Vec<&ConvEntry> = self
            .turns
            .iter()
            .rev()
            .filter(|t| span.is_none_or(|(from, to)| (from..to).contains(&t.turn.at)))
            .filter(|t| t.turn.at <= now && !t.turn.is_hidden())
            .filter(|t| !is_question(&t.turn.owner))
            .filter(|t| seen.insert(lower_yo(t.turn.owner.trim())))
            .collect();
        found.reverse();
        let hour = |t: &ConvEntry| clock_time(t.turn.at, (self.opts.utc_offset)(t.turn.at));
        let one_day = asked.days.is_some_and(|(first, last)| first == last);
        let hours = found.first().zip(found.last()).filter(|_| one_day);
        let hours = hours.map(|(a, b)| (hour(a), hour(b)));
        let total = found.len();
        if asked.left_off {
            // Последним часто бывает «открой ютуб», а остановились на деле перед ним.
            let end = found.last().map_or(0, |t| t.turn.at);
            let deed = found
                .iter()
                .rev()
                .take_while(|t| end.saturating_sub(t.turn.at) <= SAME_WORK)
                .find(|t| weight(t) > 1)
                .or(found.last())
                .copied();
            found = deed.into_iter().collect();
        } else if total > TOLD {
            let mut best: Vec<(usize, usize)> = found
                .iter()
                .enumerate()
                .map(|(i, t)| (weight(t), i))
                .collect();
            best.sort_unstable_by(|a, b| b.cmp(a));
            let mut best: Vec<usize> = best.into_iter().take(TOLD).map(|(_, i)| i).collect();
            best.sort_unstable();
            found = best.into_iter().map(|i| found[i]).collect();
        }
        let deeds = found.into_iter().map(|t| PastDeed {
            said: short(&t.turn.owner),
            when: if one_day && !asked.left_off {
                format!("в {}", hour(t))
            } else {
                named(t.turn.at, now, (self.opts.utc_offset)(t.turn.at))
            },
            failed: !t.turn.alfred.is_empty(),
        });
        Some(Recap {
            left_off: asked.left_off,
            when: asked.name(today),
            till_now: span.is_none_or(|(_, to)| to > now),
            total,
            hours,
            deeds: deeds.collect(),
        })
    }

    /// Последние просьбы хозяина, новые первыми, не больше `most`.
    #[must_use]
    pub fn diary(&self, most: usize) -> Vec<DiaryLine> {
        let now = self.clock.now();
        let seen = self.turns.iter().rev().filter(|t| !t.turn.is_hidden());
        seen.take(most)
            .map(|t| DiaryLine {
                when: named(t.turn.at, now, (self.opts.utc_offset)(t.turn.at)),
                said: short(&t.turn.owner),
                end: t.turn.alfred.clone(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::asked;

    /// Четверг.
    const TODAY: i64 = 20_811;

    #[test]
    fn a_question_about_the_past_is_told_by_its_parts() {
        let days = |phrase: &str| asked(phrase, TODAY).map(|a| (a.left_off, a.days));
        for (phrase, want) in [
            ("на чём я остановился", (true, None)),
            ("Альфред, где мы вчера остановились?", (true, Some((1, 1)))),
            ("напомни, на чём мы закончили", (true, None)),
            ("чем мы вчера закончили", (true, Some((1, 1)))),
            ("что мы делали вчера", (false, Some((1, 1)))),
            ("Чем я сегодня занимался?", (false, Some((0, 0)))),
            ("расскажи, что я успел за сегодня", (false, Some((0, 0)))),
            ("какие дела мы сделали в понедельник", (false, Some((3, 3)))),
            ("подведи итоги дня", (false, Some((0, 0)))),
            ("итоги прошлой недели", (false, Some((10, 4)))),
            ("что мы делали утром", (false, Some((0, 0)))),
            ("о чём я просил тебя позавчера", (false, Some((2, 2)))),
        ] {
            assert_eq!(days(phrase), Some(want), "{phrase}");
        }
        for phrase in [
            "сделай как мы вчера говорили",
            "что мы делали вчера с таблицей",
            "что делала Маша вчера",
            "что делать сегодня",
            "что я не успел сегодня",
            "какие дела на сегодня",
            "итоги матча вчера",
            "где мы были вчера",
            "где закончился урок",
            "чем всё закончилось",
            "чем это закончилось",
            "что я скачал вчера",
            "что было в школе вчера",
            "что ты сделал",
            "подведи итоги",
            "продолжи",
            "итоги дня отправь Маше",
        ] {
            assert_eq!(days(phrase), None, "{phrase}");
        }
    }
}
