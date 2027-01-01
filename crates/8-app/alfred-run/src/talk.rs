//! Беседа: что сказали собеседнику и когда ему отвечать. Только счёт: ни звука, ни мозга, ни
//! часов, время идёт по отсчётам звука, как в правиле «кому сказано».
//!
//! Имя для разговора не нужно, поэтому рядом может говорить и видео: кому сказано, решает сам
//! собеседник, рук у него нет. Слова лежат здесь до ответа и никуда не пишутся.
//!
//! Оборот цикла: всё из `Front::talk_heard` по порядку в [`Talk::listen`], потом [`Talk::over`],
//! потом [`Talk::due`]. Отвечают на [`Talk::take`]; ответ, прерванный до первого слова, возвращает
//! эти слова через [`Talk::put_back`].

use std::collections::VecDeque;

use crate::addressing::{PER_MS, without_name};

/// Тишина перед ответом: сверх той, которую слух ждал до конца фразы.
const PAUSE: u64 = 900 * PER_MS;
/// Столько говорят без паузы, и собеседника спрашивают в конце первой же фразы: иначе долгий
/// рассказ хозяина кончил бы беседу на полуслове, как чужой телевизор.
const LONG: u64 = 60_000 * PER_MS;
/// Тишина, которая кончает беседу.
const SILENCE: u64 = 180_000 * PER_MS;
/// Сколько знаков ждёт ответа; лишнее уходит с начала, целыми репликами.
const MAX_CHARS: usize = 4000;
/// Сколько раз подряд ответ уступает хозяину. Дальше он звучит: рядом может говорить видео,
/// которое не замолчит никогда.
const MAX_PUT_OFF: u8 = 2;
/// Столько раз подряд «это не мне», и с ним уже никто не говорит.
const MAX_NOT_MINE: u8 = 3;

/// Услышанное в беседе, по порядку. Лежит в `Front::talk_heard`, пока цикл не отдаст его
/// [`Talk::listen`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TalkHeard {
    /// Кто-то заговорил.
    Started,
    /// Замолчал. Слова, если они разобраны, идут следом.
    Ended { at: u64 },
    /// Реплика без имени. До хода с руками она не доходит.
    Said { text: Box<str>, at: u64 },
    /// Альфреда позвали: фраза ушла обычным путём, а беседа жива.
    Called { at: u64 },
    /// Хозяин прощается, с именем или без.
    Bye(Farewell),
}

/// Как уйти из беседы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Farewell {
    /// Попрощаться вслух: «пока», «до свидания».
    Aloud,
    /// Молча: «хватит», «давай закончим», «всё, спасибо».
    Silent,
}

/// Кто говорит: хозяин, который позвал по имени, или кто угодно рядом.
pub(crate) const CALLED: &str = "по имени";
pub(crate) const BESIDE: &str = "рядом";

/// Одна беседа, от `talk on` до конца.
pub(crate) struct Talk {
    /// Реплики без ответа, каждая со своей пометкой.
    lines: VecDeque<String>,
    /// Когда пришла первая из них.
    since: u64,
    /// С какой позиции отвечать, если есть на что.
    answer_at: u64,
    /// Сейчас говорят.
    speaking: bool,
    /// Когда беседа последний раз была жива.
    alive: u64,
    /// Сколько раз подряд ответ отложен.
    put_off: u8,
    /// Сколько раз подряд сказали не ему.
    not_mine: u8,
}

impl Talk {
    pub(crate) const fn new(now: u64) -> Self {
        Self {
            lines: VecDeque::new(),
            since: now,
            answer_at: now,
            speaking: false,
            alive: now,
            put_off: 0,
            not_mine: 0,
        }
    }

    /// Разобрать услышанное. Возвращает прощание: беседу пора кончить.
    pub(crate) fn listen(&mut self, heard: TalkHeard) -> Option<Farewell> {
        match heard {
            TalkHeard::Started => self.speech_started(),
            TalkHeard::Ended { at } => self.speech_ended(at),
            TalkHeard::Said { text, at } => self.hear(BESIDE, &text, at),
            TalkHeard::Called { at } => {
                self.alive(at);
                self.not_mine = 0;
            }
            TalkHeard::Bye(how) => return Some(how),
        }
        None
    }

    /// Хозяин заговорил: ответ ждёт, пока он договорит.
    pub(crate) const fn speech_started(&mut self) {
        self.speaking = true;
    }

    /// Договорил, даже если слов не разобрать: ответ ждёт обычной паузы.
    pub(crate) const fn speech_ended(&mut self, now: u64) {
        self.speaking = false;
        self.answer_at = now + PAUSE;
    }

    /// Реплика. На вопрос и на имя отвечают сразу, остальное может продолжиться.
    pub(crate) fn hear(&mut self, who: &str, text: &str, now: u64) {
        if self.lines.is_empty() {
            self.since = now;
        }
        self.lines.push_back(format!("{who}: {}", last_words(text)));
        self.trim();
        let at_once = who == CALLED || text.trim_end().ends_with('?') || now >= self.since + LONG;
        self.answer_at = if at_once { now } else { now + PAUSE };
    }

    /// Пора ли отвечать.
    pub(crate) fn due(&self, now: u64) -> bool {
        !self.speaking && !self.lines.is_empty() && now >= self.answer_at
    }

    /// Всё, на что отвечать: по строке на реплику.
    pub(crate) fn take(&mut self) -> String {
        Vec::from(std::mem::take(&mut self.lines)).join("\n")
    }

    /// Ответа не вышло, хозяин заговорил раньше: слова из [`Talk::take`] встают перед новыми.
    pub(crate) fn put_back(&mut self, words: &str) {
        self.put_off = self.put_off.saturating_add(1);
        for line in words.lines().rev() {
            self.lines.push_front(line.to_owned());
        }
        self.trim();
    }

    /// Уступит ли следующий ответ, если хозяин заговорит поверх раздумья.
    pub(crate) const fn yields(&self) -> bool {
        self.put_off < MAX_PUT_OFF
    }

    /// Он ответил или молча слушает дальше.
    pub(crate) fn answered(&mut self, now: u64) {
        self.alive(now);
        self.put_off = 0;
        self.not_mine = 0;
    }

    /// Тишина считается отсюда. Наш голос, пока он звучит, тоже не тишина.
    pub(crate) fn alive(&mut self, now: u64) {
        self.alive = self.alive.max(now);
    }

    /// Собеседник решил, что сказали не ему. Истина: так вышло трижды подряд, беседа кончена.
    pub(crate) const fn not_mine(&mut self) -> bool {
        self.put_off = 0;
        self.not_mine = self.not_mine.saturating_add(1);
        self.not_mine >= MAX_NOT_MINE
    }

    /// С ним давно не говорят. Речь рядом без имени тишину не прерывает: это может быть видео.
    pub(crate) const fn over(&self, now: u64) -> bool {
        now >= self.alive + SILENCE
    }

    fn trim(&mut self) {
        keep_last(&mut self.lines, MAX_CHARS);
    }
}

/// Оставить последние реплики, не больше `max` знаков. Одна остаётся всегда.
pub(crate) fn keep_last(lines: &mut VecDeque<String>, max: usize) {
    let mut chars: usize = lines.iter().map(|l| l.chars().count() + 1).sum();
    while chars > max && lines.len() > 1 {
        chars -= lines.pop_front().map_or(0, |line| line.chars().count() + 1);
    }
}

/// Реплика одной строкой; от бесконечной остаётся конец, с целого слова.
fn last_words(text: &str) -> String {
    let mut left = MAX_CHARS;
    let mut words: Vec<&str> = text
        .split_whitespace()
        .rev()
        .take_while(|w| {
            let long = w.chars().count() + 1;
            let fits = long <= left;
            left = left.saturating_sub(long);
            fits
        })
        .collect();
    words.reverse();
    words.join(" ")
}

/// Прощания, на которые отвечают.
const BYE: [&[&str]; 11] = [
    &["пока"],
    &["до", "свидания"],
    &["до", "свиданья"],
    &["до", "встречи"],
    &["до", "скорого"],
    &["всего", "доброго"],
    &["всего", "хорошего"],
    &["спокойной", "ночи"],
    &["доброй", "ночи"],
    &["прощай"],
    &["прощайте"],
];
/// Этим беседу кончают без прощания.
const ENOUGH: [&str; 4] = ["хватит", "закончим", "заканчиваем", "заканчивать"];
/// Что бывает вокруг и смысла не меняет.
const AROUND: [&str; 18] = [
    "ну",
    "ладно",
    "все",
    "давай",
    "давайте",
    "спасибо",
    "большое",
    "на",
    "сегодня",
    "этом",
    "пора",
    "нам",
    "уже",
    "разговор",
    "беседу",
    "говорить",
    "разговаривать",
    "разговоров",
];

/// Прощается ли хозяин. Только всей фразой: «пока не знаю» и «я сказал ему хватит» это рассказ,
/// «хватит?» это вопрос. Чего здесь не узнать, решит сам собеседник: кончить беседу может и он.
pub(crate) fn farewell(text: &str) -> Option<Farewell> {
    let said = without_name(text);
    let words: Vec<&str> = said.split_whitespace().collect();
    if text.contains('?') {
        return None;
    }
    // Прощаются в конце фразы, дальше бывает только «спасибо»: «пока хорошо» это не прощание.
    let mut before = words.as_slice();
    while let [rest @ .., "спасибо" | "большое"] = before {
        before = rest;
    }
    let mut bye = false;
    while let Some(rest) = BYE.iter().find_map(|b| before.strip_suffix(*b)) {
        before = rest;
        bye = true;
    }
    if bye && before.iter().all(|w| AROUND.contains(w)) {
        return Some(Farewell::Aloud);
    }
    let enough = words.iter().any(|w| ENOUGH.contains(w))
        // «Всё, спасибо», «на сегодня всё».
        || words.contains(&"все") && (words.contains(&"спасибо") || words.contains(&"на"));
    let whole = |w: &&str| AROUND.contains(w) || ENOUGH.contains(w);
    (enough && words.iter().all(whole)).then_some(Farewell::Silent)
}

#[cfg(test)]
mod tests;
