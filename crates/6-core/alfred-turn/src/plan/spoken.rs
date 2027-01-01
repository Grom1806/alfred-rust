//! Что из слов мозга звучит: без повтора сказанного об уже сделанном и без тем, о которых
//! хозяин просил молчать.

use alfred_plan::{PlanLine, is_command};

/// Начала слов, которых Альфред сам не произносит (слово хозяина 08.12).
const NEVER: [&str; 3] = ["музык", "песн", "песен"];

/// Так код сообщает о сделанном. Прочее («Нашёл…») мозг может дополнять.
const DONE: [&str; 10] = [
    "запомнил",
    "создал",
    "сохранил",
    "записал",
    "открыл",
    "закрыл",
    "удалил",
    "переместил",
    "переименовал",
    "напечатал",
];

/// Те же слова так, как их говорит Альфред: ответ, в котором больше ничего нет, не пропадает.
const INSTEAD: [(&str, &[&str]); 7] = [
    ("запись", &["музыка", "музыку", "песня", "песню"]),
    ("записи", &["музыки", "музыке", "песни", "песне"]),
    ("записью", &["музыкой", "музыкою", "песней", "песнею"]),
    ("записей", &["песен"]),
    ("записям", &["песням"]),
    ("записями", &["песнями"]),
    ("записях", &["песнях"]),
];

/// Вместо ответа, от которого ничего не осталось: тишину хозяин принял бы за сбой.
const NOT_MINE: &str = "Об этом я не рассказываю.";

/// Фраза мозга без лишнего. `None`: говорить нечего.
///
/// `done` это уже сказанное в ответе: «Создал папку. Сохранил файл.» мозг любит пересказать.
/// Уходит только само повторное предложение; с «не», «но» или числом в нём есть новое.
pub(super) fn worth_saying(text: &str, task: &str, done: &str) -> Option<String> {
    let (kept, silenced) = kept(text, task, done);
    if !kept.is_empty() {
        return Some(kept);
    }
    silenced.then(|| renamed(text).unwrap_or_else(|| NOT_MINE.to_owned()))
}

/// Что из фразы остаётся и пропало ли что-то из-за слова, которого он не произносит.
fn kept(text: &str, task: &str, done: &str) -> (String, bool) {
    let retold = |s: &str| {
        let words = words(s);
        // Теми же словами сказанное второй раз не нужно и с числом: «Напомню в 6:40» дважды.
        if words.len() > 1 && sentences(done).any(|d| within(s, d)) {
            return true;
        }
        let first = words.first().map_or("", String::as_str);
        DONE.contains(&first)
            && !words.iter().any(|w| w == "не" || w == "но")
            && !s.contains(|c: char| c.is_ascii_digit())
            && sentences(done).any(|d| self::words(d).first().is_some_and(|w| w == first))
    };
    // Свои слова хозяин слышит как есть: в переводе и пересказе ничего не вырезается.
    let silent = !banned(task) && banned(text);
    let text = if silent {
        unlisted(text)
    } else {
        text.to_owned()
    };
    let silent = silent && banned(&text);
    if !silent && !sentences(&text).any(retold) {
        return (text, false);
    }
    let kept: Vec<&str> = sentences(&text)
        .filter(|s| !(retold(s) || silent && banned(s)))
        .collect();
    (kept.join(" "), silent)
}

/// Все ли слова и числа `s` уже прозвучали по порядку в предложении `said`: «Напомню в 6:40» после
/// «Напомню завтра, 26 декабря, в 6:40». Вопрос и «не» меняют смысл, это уже другое.
fn within(s: &str, said: &str) -> bool {
    let parts = |text: &str| -> Vec<String> {
        let parts = text.split(|c: char| !c.is_alphanumeric());
        parts
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let (ours, had) = (parts(s), parts(said));
    let denies = |words: &[String]| words.iter().any(|w| w == "не");
    let mut rest = had.iter();
    s.ends_with('?') == said.ends_with('?')
        && denies(&ours) == denies(&had)
        && ours.iter().all(|w| rest.any(|h| h == w))
}

/// Есть ли здесь слово, которого Альфред не произносит.
fn banned(text: &str) -> bool {
    words(text).iter().any(|w| never(w))
}

fn never(word: &str) -> bool {
    NEVER.iter().any(|n| word.starts_with(n))
}

/// Перечень без такого слова: «почта, музыка и другие» это «почта и другие». Из-за одного слова
/// ответ целиком не пропадает.
fn unlisted(text: &str) -> String {
    let mut out = text.to_owned();
    let mut from = 0;
    while let Some((at, end)) = word_after(&out, from) {
        from = end;
        if !never(&out[at..end].to_lowercase()) {
            continue;
        }
        let (before, after) = (out[..at].trim_end(), &out[end..]);
        let ends = after.is_empty() || after.starts_with(['.', ',', ';', ')', '!', '?']);
        let goes_on = after.starts_with(" и ") || after.starts_with(" или ");
        let cut = if let Some(head) = before.strip_suffix(',').filter(|_| ends || goes_on) {
            head.len()..end
        } else if let Some(head) = before.strip_suffix(" и").filter(|_| ends) {
            head.len()..end
        } else if after.strip_prefix(", ").is_some_and(one_of_a_list) {
            at..end + 2
        } else {
            continue;
        };
        from = cut.start;
        out.replace_range(cut, "");
    }
    out
}

/// «фильмы и книги», «фильмы, книги»: дальше перечень, а не «которую вы любите».
fn one_of_a_list(rest: &str) -> bool {
    let next = rest.trim_start_matches(char::is_alphabetic);
    next.len() < rest.len() && (next.starts_with(',') || next.starts_with(" и "))
}

/// Где стоит следующее слово, начиная с байта `from`.
fn word_after(text: &str, from: usize) -> Option<(usize, usize)> {
    let at = from + text[from..].find(char::is_alphabetic)?;
    let end = text[at..]
        .find(|c: char| !c.is_alphabetic())
        .map_or(text.len(), |n| at + n);
    Some((at, end))
}

/// Тот же ответ словами из [`INSTEAD`]; `None`: так его не сказать.
fn renamed(text: &str) -> Option<String> {
    let mut out = text.to_owned();
    let mut from = 0;
    while let Some((at, end)) = word_after(&out, from) {
        from = end;
        let word = out[at..end].to_lowercase();
        if !never(&word) {
            continue;
        }
        let (said, _) = INSTEAD.iter().find(|(_, of)| of.contains(&&*word))?;
        out.replace_range(at..end, said);
        from = at + said.len();
    }
    Some(out)
}

/// Была ли прошлая строка плана словами хозяину.
#[derive(Debug, Clone, Copy, Default)]
pub(super) enum Telling {
    #[default]
    No,
    Yes,
}

impl Telling {
    /// «say Самые большие:», а следом «- Юпитер» и «- Сатурн»: это тот же ответ, а не потерянные
    /// строки. Команду, даже испорченную, словами не считают.
    pub(super) fn next(&mut self, line: PlanLine, text: &str) -> PlanLine {
        let line = match (*self, line) {
            (Self::Yes, PlanLine::Unknown) if !is_command(text) => {
                told(text).map_or(PlanLine::Unknown, |more| PlanLine::Say(more.into()))
            }
            (_, line) => line,
        };
        *self = match line {
            PlanLine::Say(_) => Self::Yes,
            _ => Self::No,
        };
        line
    }
}

/// Продолжение ответа без своего `say`: пункт списка или русские слова. По-английски мозг пишет
/// себе.
fn told(text: &str) -> Option<&str> {
    let russian = |s: &str| s.contains(|c: char| ('\u{400}'..='\u{4FF}').contains(&c));
    let text = text.trim();
    let item = text.strip_prefix(['-', '*', '•', '–', '—']);
    item.filter(|rest| rest.starts_with(char::is_whitespace))
        .map(str::trim_start)
        .or_else(|| russian(text).then_some(text))
}

/// О таком говорят «не нашёл», когда всё хорошо.
const FINE: [&str; 5] = ["готов", "ошиб", "проблем", "лишн", "замечан"];

fn starts(word: &str, with: &[&str]) -> bool {
    with.iter().any(|f| word.starts_with(f))
}

/// Мозг прямо говорит, что вышло не всё: такие слова не ждут взгляда, и «проверьте» к ним не
/// приписывают. Считается только «не вышло», «не смог» и подобное: «ничего не удалял», «отступов
/// нет», «ошибок не нашёл» и вопрос хозяину о пропаже молчат, лишняя приписка лучше.
pub(crate) fn admits(text: &str) -> bool {
    const FAILED: [&str; 10] = [
        "выш",
        "выход",
        "смог",
        "получ",
        "нашёл",
        "нашел",
        "нашл",
        "удалось",
        "удаётся",
        "удается",
    ];
    sentences(text).any(|s| {
        let words = words(s);
        !s.ends_with('?')
            && !words.iter().any(|w| starts(w, &FINE))
            && words
                .windows(2)
                .any(|w| w[0] == "не" && starts(&w[1], &FAILED))
    })
}

/// Объясняет ли мозг, почему сделать не может: «не вижу», «не знаю», «убирать нечего». Само по себе
/// это ещё не признание («других окон не вижу»), поэтому спрашивают о нём только тогда, когда о
/// пропавшем шаге мозг уже прочитал.
pub(super) fn explains(text: &str) -> bool {
    const LACKS: [&str; 7] = ["мог", "може", "виж", "вид", "зна", "уме", "разреш"];
    sentences(text).any(|s| {
        let words = words(s);
        !s.ends_with('?')
            && !words.iter().any(|w| starts(w, &FINE))
            && (words.iter().any(|w| w == "нечего" || w == "нельзя")
                || words
                    .windows(2)
                    .any(|w| w[0] == "не" && starts(&w[1], &LACKS)))
    })
}

/// Говорит ли мозг, чего нет, и не хвалится ли делом: «Фотографий в документе нет». Спрашивают о нём только
/// после единственного дела, о пропаже которого он уже прочитал. Дело узнаётся по окончанию слова, без
/// списка: «стол» тоже сойдёт за дело, и мозг всего лишь спросят ещё раз.
pub(super) fn misses(text: &str) -> bool {
    const DID: [&str; 9] = ["ал", "ил", "ел", "ёл", "ул", "ял", "ыл", "лся", "ёс"];
    // «Файл удалён, копий нет», «Закрываю вкладку, других нет»: то же дело другой формой глагола.
    const DONE: [&str; 14] = [
        "ён", "ен", "ена", "ено", "ены", "ан", "ана", "ано", "аны", "ыта", "ято", "ята", "аю", "яю",
    ];
    let none = |w: &String| ["нет", "не", "ни"].contains(&w.as_str());
    let did = |words: &[String]| {
        let after_not = |at: usize| at > 0 && words[at - 1] == "не";
        let verb = |w: &str| {
            let ends = |end: &&str| w.ends_with(*end);
            // «Открыта другая вкладка» говорит, что видно, а не что сделано.
            let state = w.starts_with("откры");
            DID.iter().any(ends) || !state && DONE.iter().any(ends)
        };
        words
            .iter()
            .enumerate()
            .any(|(at, w)| verb(w) && !after_not(at))
            || words
                .iter()
                .any(|w| starts(w, &FINE) || w.starts_with("сдела") || *w == "теперь")
    };
    let said: Vec<Vec<String>> = sentences(text).map(words).collect();
    said.iter().any(|words| words.iter().any(none)) && !said.iter().any(|words| did(words))
}

/// Ссылается ли мозг на то, что ему не видно: «писем не видно», «не вижу списка».
pub(super) fn sees_nothing(text: &str) -> bool {
    sentences(text).any(|s| {
        words(s)
            .windows(2)
            .any(|w| w[0] == "не" && starts(&w[1], &["виж", "вид"]))
    })
}

/// Одни вопросы хозяину: взгляда они не ждут.
pub(super) fn only_asks(text: &str) -> bool {
    sentences(text).next().is_some() && sentences(text).all(|s| s.ends_with('?'))
}

/// Одно «Готово» без сведений для хозяина.
pub(super) fn only_ready(text: &str) -> bool {
    sentences(text).all(|s| {
        let words = words(s);
        let done = |w: &String| w.starts_with("готов") || w.starts_with("сдела");
        words.len() <= 3 && words.iter().any(done) && !s.contains(|c: char| c.is_ascii_digit())
    })
}

/// То же в рассказе с картиной: фраза, от которой ничего не осталось, просто выпадает.
pub(super) fn worth_telling(text: &str, task: &str) -> Option<String> {
    Some(kept(text, task, "").0).filter(|said| !said.is_empty())
}

pub(super) fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphabetic())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Предложения фразы. Точка внутри числа («33.5», «24.12») её не кончает.
pub(crate) fn sentences(text: &str) -> impl Iterator<Item = &str> {
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let mut rest = text;
    std::iter::from_fn(move || {
        let ends = |&(at, sign): &(usize, char)| match sign {
            '.' => !digit(rest[..at].chars().next_back()) || !digit(rest[at + 1..].chars().next()),
            _ => sign == '!' || sign == '?',
        };
        let end = rest.char_indices().find(ends);
        let (sentence, tail) = rest.split_at(end.map_or(rest.len(), |(at, _)| at + 1));
        rest = tail;
        (!sentence.is_empty()).then_some(sentence)
    })
    .map(str::trim)
    .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::{admits, explains, misses, only_asks, only_ready, worth_saying};

    #[test]
    fn only_a_plain_admission_counts() {
        for yes in [
            "По центру не вышло, нажмите сами.",
            "Готово. Кнопку «По центру» не нашёл.",
            "Открыл меню, но выровнять не удалось.",
        ] {
            assert!(admits(yes), "{yes}");
        }
        for no in [
            "Готово",
            "Готово, ошибок нет.",
            "Сделал, ошибок нет.",
            "Сохранил, проблем нет.",
            "Выровнял, ничего не удалял.",
            "Заголовок по центру, другие окна не открывал.",
            "По центру, отступов нет.",
            "Проверил, ошибок не нашёл.",
            "Заголовок по центру. Сохранить?",
            "Какой файл открыть?",
        ] {
            assert!(!admits(no), "{no}");
        }
        // Живые ответы 24.12: к каждому прибавлялось «Один шаг не сделал, проверьте…».
        for why in [
            "Не знаю вашего расписания. Какой урок первый? Тогда поставлю будильник.",
            "Закрывать нечего: открыт только рабочий стол.",
            "Будильник поставил, а напоминания про собрание у меня нет, убирать нечего.",
            "Не вижу текст заметки, а читать файл мне не разрешено.",
        ] {
            assert!(explains(why) && !admits(why), "{why}");
        }
        for claim in [
            "Готово",
            "По центру, отступов нет.",
            "Не вижу ошибок.",
            "Сохранить?",
        ] {
            assert!(!explains(claim), "{claim}");
        }
        for said in [
            "Фотографии в этом документе нет, скворечники там только в тексте.",
            "Такой вкладки нет, открыты «Закон Ома» и «Кружок».",
            "Ничего не удалял.",
        ] {
            assert!(misses(said), "{said}");
        }
        for said in [
            "Заметка на месте.",
            "Готово, лишнего нет.",
            "Уменьшил фотографию, других в документе нет.",
            "Сделано. Других картинок нет.",
            "Файл удалён, копий нет.",
            "Вкладка закрыта, других нет.",
            "Закрываю вкладку, других таких нет.",
            "Картинка теперь меньше, других нет.",
        ] {
            assert!(!misses(said), "{said}");
        }
        assert!(only_asks("Какой файл открыть?") && !only_asks("По центру. Сохранить?"));
        assert!(only_ready("Всё готово.") && only_ready("Готово, ошибок нет."));
        assert!(!only_ready("Готово, итог 1250."));
    }

    #[test]
    fn retelling_and_unwanted_offers_are_not_spoken() {
        let done = "Создал папку отпуск. Сохранил список.txt.";
        assert_eq!(
            worth_saying("Создал папку «отпуск» и файл.", "сделай папку", done),
            None
        );
        assert!(worth_saying("В списке три вещи.", "сделай папку", done).is_some());
        let sad = "Я рядом. Расскажите, что случилось? Могу включить музыку.";
        assert_eq!(
            worth_saying(sad, "мне грустно", "").as_deref(),
            Some("Я рядом. Расскажите, что случилось?")
        );
        let site = "Открыл shop.example.";
        assert_eq!(
            worth_saying("Открыл сайт. Лампа стоит 700 рублей.", "цена лампы", site).as_deref(),
            Some("Лампа стоит 700 рублей.")
        );
        assert!(worth_saying("Открыл не ту папку.", "открой папку", site).is_some());
        let bell = "Напомню в 6:40.";
        assert_eq!(
            worth_saying("Выезд в 7:40. Напомню в 6:40.", "разбуди за час", bell).as_deref(),
            Some("Выезд в 7:40."),
        );
        assert!(worth_saying("Напомню в 7:40.", "разбуди за час", bell).is_some());
        // Код называет и день, мозг повторяет короче.
        let dated = "Напомню сегодня, 23 декабря, в 16:30. Файл не открыл.";
        for (text, left) in [
            (
                "Напомню в 16:30. Перекройте воду.",
                Some("Перекройте воду."),
            ),
            ("Напомню сегодня в 16:30.", None),
            ("Напомню в 16:00.", Some("Напомню в 16:00.")),
            ("Напомню завтра в 16:30.", Some("Напомню завтра в 16:30.")),
            ("Напомню в 16:30?", Some("Напомню в 16:30?")),
            ("Файл открыл.", Some("Файл открыл.")),
        ] {
            assert_eq!(worth_saying(text, "", dated).as_deref(), left, "{text}");
        }
        // «Что такое Яндекс»: одно слово из перечня не отнимает ответа.
        for (text, want) in [
            (
                "Яндекс это поиск, карты, почта, музыка и другие сервисы.",
                "Яндекс это поиск, карты, почта и другие сервисы.",
            ),
            (
                "Там есть музыка, фильмы и книги.",
                "Там есть фильмы и книги.",
            ),
            ("Там есть фильмы и музыка.", "Там есть фильмы."),
            ("Он писал музыку.", "Он писал запись."),
        ] {
            let heard = worth_saying(text, "что это такое", "");
            assert_eq!(heard.as_deref(), Some(want));
        }
    }
}
