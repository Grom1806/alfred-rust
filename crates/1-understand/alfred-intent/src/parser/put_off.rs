//! Просит ли фраза сделать потом: «удали файл отчёт через час», «завтра закрой хром».
//!
//! Что код умеет отложить, он разбирает раньше ([`super::waits`]). Остальное сейчас трогать нельзя,
//! даже если мозг решит иначе, поэтому признак нужен защите хода, а не разбору. Ошибка в сторону
//! «срок есть» стоит одного повтора просьбы, в другую сторону — удалённого раньше времени файла.

mod due;

pub(super) use due::due_now;
pub use due::{Due, Share, shares};

use alfred_fuzzy::same_word;

use super::number_token;
use super::waits::{TELL, WHEN, Word, any, at, index, starts_deed};
use super::world::{clock_time, unit_secs};
use crate::spoken;

/// Дни и дольше: часы и минуты знает разбор таймеров.
const LONG: &[&str] = &[
    "день",
    "дня",
    "дней",
    "сутки",
    "суток",
    "неделю",
    "недельку",
    "недели",
    "недель",
    "месяц",
    "месяца",
    "месяцев",
    "год",
    "года",
    "лет",
    "время",
];
/// Срок одним словом.
const LATER: &[&str] = &["завтра", "послезавтра", "утром", "днем", "вечером", "ночью"];
const SOME_DAY: &[&str] = &["позже", "позднее", "попозже", "потом"];
/// Срок с предлогом «в».
const IN: &[&str] = &[
    "понедельник",
    "вторник",
    "среду",
    "четверг",
    "пятницу",
    "субботу",
    "воскресенье",
    "выходные",
    "полночь",
    "полдень",
    "обед",
];
/// «В эту пятницу», «в следующий понедельник».
const WHICH: &[&str] = &[
    "эту",
    "этот",
    "это",
    "следующий",
    "следующую",
    "следующее",
    "следующие",
    "ближайший",
    "ближайшую",
    "ближайшее",
    "ближайшие",
];
const MONTHS: &[&str] = &[
    "января",
    "февраля",
    "марта",
    "апреля",
    "мая",
    "июня",
    "июля",
    "августа",
    "сентября",
    "октября",
    "ноября",
    "декабря",
];
const AFTER: &[&str] = &["обеда", "ужина", "завтрака", "работы", "полуночи", "школы"];
const TOWARDS: &[&str] = &["утру", "обеду", "вечеру", "ночи"];
const EVERY: &[&str] = &["каждый", "каждое", "каждую", "каждые"];
const OFTEN: &[&str] = &["будням", "выходным", "утрам", "вечерам", "ночам"];
const PERIOD: &[&str] = &["утро", "вечер", "ночь", "час"];
/// «План на завтра», «отчёт за вторник»: слово о времени в названии, а не срок.
const NAMES: &[&str] = &["на", "за", "про", "о", "об", "от", "до", "с", "со"];
/// После этих глаголов время — часть текста, запроса или записи.
const CONTENT: &[&str] = &[
    "найди",
    "найдите",
    "поищи",
    "ищи",
    "загугли",
    "погугли",
    "напиши",
    "напишите",
    "напечатай",
    "набери",
    "введи",
    "впиши",
    "допиши",
    "запиши",
    "вставь",
    "заполни",
    "запомни",
    "забудь",
    "нарисуй",
    "создай",
    "составь",
    "сочини",
    "придумай",
    "подготовь",
    "переведи",
    "ответь",
    "добавь",
    "внеси",
    "назначь",
    "запланируй",
    "покажи",
    "расскажи",
    "посмотри",
    "узнай",
    "проверь",
    "прочитай",
    "объясни",
    "посчитай",
    "спроси",
    "разбуди",
];
/// «Перемести в 2024», «поставь громкость в 5»: голое число после «в» не час.
const INTO: &[&str] = &[
    "перемести",
    "перенеси",
    "переложи",
    "скопируй",
    "поставь",
    "установи",
    "выставь",
    "сделай",
];
const RENAME: &[&str] = &["переименуй", "назови"];
/// Начала слов о том, у чего есть своё время: «отмени встречу в 9 вечера» просит отменить сейчас.
const TIMED: &[&str] = &[
    "встреч",
    "напоминани",
    "будильник",
    "таймер",
    "событи",
    "созвон",
    "совещани",
    "мероприяти",
    "урок",
    "лекци",
    "экзамен",
    "тренировк",
    "сеанс",
    "рейс",
    "брон",
];
/// Глаголы, после которых слово о времени — надпись: «нажми завтра».
const PICK: &[&str] = &[
    "нажми",
    "нажмите",
    "кликни",
    "выбери",
    "выберите",
    "замени",
    "отметь",
];
/// Слова, после которых идёт название.
const NAMED: &[&str] = &[
    "кнопку",
    "вкладку",
    "папку",
    "пункт",
    "раздел",
    "ссылку",
    "слово",
];
const SEND: &[&str] = &["отправь", "отправьте", "пошли", "перешли", "скинь", "кинь"];
/// С этих слов в «отправь маше …» начинается сам текст.
const LETTER: &[&str] = &[
    "что",
    "я",
    "мы",
    "привет",
    "буду",
    "будем",
    "приду",
    "придем",
    "приеду",
    "приедем",
    "зайду",
    "заеду",
    "позвоню",
    "напишу",
    "отвечу",
    "сделаю",
    "увидимся",
    "встретимся",
    "давай",
    "сможешь",
    "можешь",
];
/// Слова между сроком и глаголом: «завтра надо бы удалить».
const BETWEEN: &[&str] = &["надо", "нужно", "бы", "ты", "мне", "и", "то"];

/// Чем назван срок.
#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    /// Час или день недели: «в 9 вечера», «в пятницу».
    Clock,
    /// Голое «в 5»: час только в конце просьбы или прямо перед глаголом.
    Bare,
    /// Словом, которое бывает и названием: «завтра», «25 декабря».
    Word,
    /// Не сейчас: «позже», «потом».
    SomeDay,
    /// От этой минуты: «через час», «после обеда».
    Delay,
    /// После события: «когда скачается».
    Event,
}

/// Срок в словах `[from, to)`.
struct Mark {
    from: usize,
    to: usize,
    how: How,
}

fn unit(word: &Word<'_>) -> bool {
    unit_secs(word.said).is_some() || any(word, LONG)
}

/// Срок, который начинается со слова `i`.
fn mark_at(words: &[Word<'_>], i: usize) -> Option<Mark> {
    let mark = |len: usize, how: How| {
        Some(Mark {
            from: i,
            to: i + len,
            how,
        })
    };
    let is = |j: usize, list: &[&str]| words.get(j).is_some_and(|w| any(w, list));
    let number = |j: usize| words.get(j).is_some_and(|w| number_token(w.said).is_some());
    let event = WHEN
        .iter()
        .find(|p| p[0] != "если" && at(&words[i..], p))
        .map(|p| p.len());
    // «Как закончится загрузка».
    let how_ends = is(i, &["как"]) && words.get(i + 1).is_some_and(|w| w.folded.ends_with("тся"));
    if let Some(len) = event.or(how_ends.then_some(1)) {
        // «Закрой, когда закончишь»: это конец дела самого Альфреда, а не чужое событие.
        let own = words[i + len..]
            .iter()
            .take(3)
            .any(|w| w.folded.ends_with("шь"));
        return if own { None } else { mark(len, How::Event) };
    }
    if at(&words[i..], &["не", "сейчас"]) {
        return mark(2, How::Delay);
    }
    if is(i, &["через", "спустя"]) {
        let near = words[i + 1..].iter().take(4).position(unit)?;
        let mut to = i + near + 2;
        // «Через 2 часа 30 минут».
        while words.get(to).is_some_and(unit) || number(to) {
            to += 1;
        }
        return mark(to - i, How::Delay);
    }
    if unit(&words[i]) {
        // «Минут через десять», «час спустя».
        return if is(i + 1, &["через"]) && number(i + 2) {
            mark(3, How::Delay)
        } else if is(i + 1, &["спустя"]) {
            mark(2, How::Delay)
        } else {
            None
        };
    }
    if is(i, &["в", "во"]) {
        let day = i + 1 + usize::from(is(i + 1, WHICH));
        if is(day, IN) || (day > i + 1 && is(day, &["время"])) {
            return mark(day + 1 - i, How::Clock);
        }
        let said: Vec<&str> = words[i..].iter().map(|w| w.said).collect();
        let time = clock_time(&said)?;
        let len = (0..said.len()).take_while(|j| time.cut.contains(j)).count();
        let bare = len == 2 && !said[1].contains([':', '.']);
        let how = if bare { How::Bare } else { How::Clock };
        return if len > 1 { mark(len, how) } else { None };
    }
    let named = i > 0 && any(&words[i - 1], NAMES);
    // «Перенеси напоминание на час позже»: так говорят, на сколько сдвинуть, а не когда это сделать.
    let shift = i > 0 && unit(&words[i - 1]);
    // «Потом» в середине только связывает просьбы.
    let links = is(i, &["потом"]) && i + 1 < words.len();
    if !named && is(i, LATER) {
        return mark(1, How::Word);
    }
    if !named && !links && !shift && is(i, SOME_DAY) {
        return mark(1, How::SomeDay);
    }
    if !named && is(i + 1, MONTHS) && (number(i) || words[i].folded.ends_with("го")) {
        return mark(2, How::Word);
    }
    if (is(i, &["после"]) && is(i + 1, AFTER))
        || (is(i, &["к", "ко"]) && is(i + 1, TOWARDS))
        || (is(i, EVERY)
            && words
                .get(i + 1)
                .is_some_and(|w| unit(w) || any(w, PERIOD) || any(w, IN)))
        || (is(i, &["по"]) && is(i + 1, OFTEN))
        || (is(i, &["на"]) && is(i + 1, &["выходных", "днях"]))
        || (is(i, &["следующей"]) && is(i + 1, &["неделе"]))
    {
        return mark(2, How::Delay);
    }
    None
}

/// Стоит ли запятая прямо перед словом `i`.
fn comma(text: &str, words: &[Word<'_>], i: usize) -> bool {
    text[words[i - 1].from..words[i].from].contains(',')
}

/// Срок стоит после дела, которое началось глаголом `v`. Его ли это срок?
fn binds_back(text: &str, words: &[Word<'_>], v: usize, mark: &Mark) -> bool {
    let verb = &words[v];
    let between = &words[v + 1..mark.from];
    let has = |list: &[&str]| between.iter().any(|w| any(w, list));
    let starts = |list: &[&str]| {
        between
            .iter()
            .any(|w| list.iter().any(|p| w.folded.starts_with(p)))
    };
    if any(verb, CONTENT) || any(verb, TELL) || (any(verb, SEND) && has(LETTER)) {
        return false;
    }
    // Новое имя идёт после «в».
    if any(verb, RENAME) && (has(&["в", "во"]) || any(&words[mark.from], &["в", "во"])) {
        return false;
    }
    if mark.how == How::Event {
        return true;
    }
    if matches!(mark.how, How::Word | How::SomeDay) {
        let label = between.is_empty()
            && any(verb, PICK)
            && words
                .get(mark.to)
                .is_none_or(|w| any(w, &["на", "в", "из", "и"]));
        if label || between.last().is_some_and(|w| any(w, NAMED)) {
            return false;
        }
    }
    if matches!(mark.how, How::Word | How::Clock | How::Bare) && starts(TIMED) {
        return false;
    }
    if comma(text, words, mark.from) {
        // «Закрой ворд, вечером доделаю»: после запятой уже другое дело.
        let mut next = mark.to;
        while next < words.len()
            && let Some(m) = mark_at(words, next)
        {
            next = m.to;
        }
        if next < words.len() {
            return false;
        }
    } else if starts(&["котор"]) || has(&["что"]) {
        // «Удали файл, который я скачал вечером».
        return false;
    }
    mark.how != How::Bare || (mark.to == words.len() && !any(verb, INTO))
}

/// «Сохрани это, а завтра в десять напомни позвонить»: после связки один только срок, и он у
/// напоминания. Само напоминание ставится сейчас.
fn turns_to(words: &[Word<'_>], back: usize, mark: &Mark, tell: usize) -> bool {
    let link = &["а", "и", "но", "потом", "затем"];
    // «Отправь письмо, но завтра, и напомни»: напоминание началось после срока, срок у отправки.
    if (mark.to..tell).any(|i| any(&words[i], link)) {
        return false;
    }
    let Some(turn) = (back + 1..mark.from).rfind(|&i| any(&words[i], link)) else {
        return false;
    };
    let mut i = turn + 1;
    while i < mark.from
        && let Some(time) = mark_at(words, i)
    {
        i = time.to;
    }
    i >= mark.from
}

/// Относится ли срок к делу, а не к названию, тексту или поиску.
fn binds(text: &str, words: &[Word<'_>], mark: &Mark) -> bool {
    let verb = |i: &usize| {
        let w = &words[*i];
        any(w, CONTENT) || any(w, PICK) || any(w, SEND) || starts_deed(words, *i)
    };
    let back = (0..mark.from).rev().find(verb);
    let next = (mark.to..words.len()).find(verb);
    let Some(v) = next else {
        // Незнакомый глагол («отмени») стоит первым.
        return mark.from == 0 && mark.how != How::Bare
            || mark.from > 0 && binds_back(text, words, back.unwrap_or(0), mark);
    };
    let tells = any(&words[v], TELL) || any(&words[v], &["разбуди"]);
    if tells && back.is_some_and(|b| turns_to(words, b, mark, v)) {
        return false;
    }
    // Прямо перед глаголом после запятой срок относится к нему: «закрой ворд, завтра удали файл».
    if let Some(back) = back
        && binds_back(text, words, back, mark)
    {
        return true;
    }
    if back.is_some() && !comma(text, words, mark.from) {
        return false;
    }
    if tells {
        return false;
    }
    // «Завтра экзамен, закрой игру»: срок не у дела. У «когда …» между ними само условие.
    if mark.how == How::Event {
        return true;
    }
    let mut i = mark.to;
    while i < v {
        if let Some(next) = mark_at(words, i) {
            i = next.to;
        } else if spoken::is_lead(&words[i].folded) || any(&words[i], BETWEEN) {
            i += 1;
        } else {
            return false;
        }
    }
    true
}

/// Просит ли хозяин сделать это не сейчас, а к сроку или после события.
#[must_use]
pub fn put_off(text: &str) -> bool {
    let words = index(text);
    (0..words.len())
        .filter_map(|i| mark_at(&words, i))
        .any(|m| binds(text, &words, &m))
}

/// Есть ли в просьбе слово о сроке, пусть и внутри названия: «удали папку завтра», «план на
/// завтра». Если просьба не отложена, это часть имени, и похожее имя уже не подходит.
#[must_use]
pub fn time_named(text: &str) -> bool {
    let words = index(text);
    let alone = |i: usize| {
        any(&words[i], LATER)
            || any(&words[i], IN)
            || any(&words[i], MONTHS)
            || (any(&words[i], SOME_DAY) && !any(&words[i], &["потом"]))
    };
    (0..words.len()).any(|i| alone(i) || mark_at(&words, i).is_some())
}

/// Мера срока или месяц в любой форме: «в прошлом году», «январь», «по неделям».
#[must_use]
pub fn is_calendar(word: &str) -> bool {
    let mut known = LONG.iter().chain(MONTHS);
    known.any(|name| same_word(name, word))
}

#[cfg(test)]
mod tests {
    use super::put_off;

    #[test]
    fn a_deadline_is_told_from_a_name_a_text_and_a_search() {
        for text in [
            "удали файл отчёт через час",
            "удали через час файл отчёт",
            "удали файл отчёт завтра",
            "закрой хром через час и напомни про чай",
            "отправь письмо маме но завтра и напомни мне",
            "удали файл отчёт вечером",
            "удали файл отчёт позже",
            "удали файл отчёт в понедельник",
            "удали файл отчёт через неделю",
            "удали файл отчёт в полночь",
            "удали файл отчёт минут через десять",
            "удали файл отчёт через 2 часа 30 минут",
            "удали файл отчёт через полтора часа",
            "удали в 9 вечера файл отчёт",
            "удали файл отчёт в 5",
            "удали файл отчёт, когда скачается фильм",
            "нажми сохранить завтра",
            "перемести файл отчёт в документы завтра",
            "завтра в 9 удали файл отчёт",
            "через минуту нажми сохранить",
            "через пять минут напечатай привет",
            "открой телеграм и закрой хром через полтора часа",
            "удали встречу через час",
            "удали файл отчёт, завтра в 9",
            "удали файл, который я скачал, завтра",
            "закрой ворд, завтра удали файл отчёт",
            "удали файл отчёт, но не сейчас",
            "удали файл отчёт в эту пятницу",
            "удали файл отчёт в следующий понедельник",
            "удали файл отчёт 25 декабря",
            "удали файл отчёт через некоторое время",
            "удали файл отчёт как закончится загрузка",
            "как закончится загрузка, удали файл отчёт",
            "отправь отчёт маше завтра",
            "очисти папку загрузки на выходных",
        ] {
            assert!(put_off(text), "{text}");
        }
        for text in [
            "удали файл отчёт",
            "удали файл план на завтра",
            "удали отчёт за понедельник",
            "открой ютуб и найди матч сегодня в 9 вечера",
            "напечатай буду через час",
            "напомни через час удалить файл",
            "через час напомни удалить файл",
            "сохрани это сейчас а завтра в десять утра напомни позвонить",
            "закрой хром и через час напомни про чай",
            "завтра экзамен, закрой игру",
            "переименуй файл отчёт в план в понедельник",
            "перемести файл отчёт в 5",
            "удали каждый файл",
            "напиши отчёт и закрой ворд, когда закончишь",
            "закрой ворд, когда закончишь",
            "закрой блокнот потом открой хром",
            "отмени встречу в 9 вечера",
            "удали встречу в понедельник",
            "удали напоминание в 9 вечера",
            "отмени будильник завтра",
            "сдвинь встречу на час позже",
            "удали событие в пятницу",
            "отправь маше буду завтра",
            "отправь маше сообщение буду через час",
            "нажми завтра",
            "нажми кнопку завтра",
            "выбери завтра",
            "замени завтра на послезавтра",
            "закрой ворд, вечером доделаю",
            "закрой всё, завтра продолжим",
            "удали файл, который я скачал вечером",
            "введи в ячейку завтра",
            "удали отчёт за 25 декабря",
        ] {
            assert!(!put_off(text), "{text}");
        }
    }
}
