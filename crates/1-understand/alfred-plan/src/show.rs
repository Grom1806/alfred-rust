//! Живой показ: мозг рассказывает голосом, а точки на экране лепят то, о чём он говорит.
//!
//! Рассказывает не тот мозг, который ведёт дела, а второй, со своей просьбой ([`show_system`]):
//! запас вещей и язык картин длинные, и обычным командам ждать из-за них незачем. Рук у
//! рассказчика нет: каждая его строка это слова ([`ShowLine::Say`]) или строка картины
//! ([`ShowLine::Draw`]), которую прочтёт «Материя».
//!
//! Кого спросить первым, угадывает [`may_explain`]. Ошибка стоит одного короткого ответа: дело
//! рассказчик отдаёт строкой `act`, а обычный мозг просит рассказать строкой `show`.

pub(crate) mod secret;

use secret::Guard;

/// Фрагмент подсказки обычному мозгу: когда отдать слово рассказчику.
pub const SHOW_PROTOCOL: &str = "show <question> - your voice explains, teaches, tells or compares it with a live picture: instead of a `say` longer than one sentence. Write the question and the facts from the screen it needs; then any other part of the request, then `done`\n";

const TELLER: &str = include_str!("show/teller.txt");
const LANGUAGE: &str = include_str!("show/language.txt");

/// Просьба рассказчику: что говорить и на каком языке рисовать. Одна и та же каждый ход, иначе
/// тёплый процесс мозга поднимался бы заново.
#[must_use]
pub fn show_system() -> String {
    format!("{TELLER}\n{LANGUAGE}")
}

/// Строка рассказчика.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowLine<'a> {
    /// Фраза, которая звучит.
    Say(&'a str),
    /// Что делают точки, пока она звучит.
    Draw(&'a str),
    /// Просят не рассказать, а сделать.
    Act,
}

/// Читает строки рассказчика по порядку.
#[derive(Debug, Default)]
pub struct ShowReader {
    guard: Guard,
}

impl ShowReader {
    /// `asked`: слова хозяина, на которые рассказывают.
    #[must_use]
    pub fn new(asked: &str) -> Self {
        let guard = Guard::new(asked);
        Self { guard }
    }

    /// Разобрать следующую строку. `None`: говорить и рисовать нечего или нельзя.
    pub fn line<'a>(&mut self, line: &'a str) -> Option<ShowLine<'a>> {
        let line = line.trim();
        if !self.guard.lets(line) {
            return None;
        }
        let (word, rest) = line
            .split_once(char::is_whitespace)
            .map_or((line, ""), |(w, r)| (w, r.trim()));
        if word.eq_ignore_ascii_case("say") {
            let text = rest.trim_matches(['"', '*', '`']).trim();
            return (!text.is_empty()).then_some(ShowLine::Say(text));
        }
        if word.eq_ignore_ascii_case("act") && rest.is_empty() {
            return Some(ShowLine::Act);
        }
        // Конец показа объявляет сам Альфред, когда договорит: слово мозга оборвало бы картину.
        let ends = ["end", "done"].iter().any(|w| line.eq_ignore_ascii_case(w));
        (!line.is_empty() && !line.starts_with("```") && !ends).then_some(ShowLine::Draw(line))
    }
}

/// Начала слов, с которыми просят рассказать, а не сделать.
const WONDER: [&str; 27] = [
    "объясн",
    "расскаж",
    "рассказ",
    "почему",
    "зачем",
    "отчего",
    "откуда",
    "научи",
    "поясн",
    "разъясн",
    "растолк",
    "сравни",
    "представ",
    "вообрази",
    "нарисуй",
    "изобрази",
    "означа",
    "значит",
    "устроен",
    "устроена",
    "работает",
    "работают",
    "происходит",
    "бывает",
    "explain",
    "why",
    "teach",
];

/// Слова, за которыми стоит экран или компьютер хозяина: их видит только обычный мозг.
const AT_HAND: [&str; 24] = [
    "это",
    "эта",
    "этот",
    "эту",
    "эти",
    "этого",
    "этой",
    "здесь",
    "тут",
    "экран",
    "окн",
    "вкладк",
    "страниц",
    "стать",
    "сайт",
    "файл",
    "папк",
    "документ",
    "таблиц",
    "ошибк",
    "программ",
    "компьютер",
    "windows",
    "меня",
];

/// Начала просьб что-то сделать.
const DEEDS: [&str; 25] = [
    "откр",
    "закр",
    "запуст",
    "включ",
    "выключ",
    "напиш",
    "запиш",
    "набер",
    "найд",
    "поищ",
    "постав",
    "созда",
    "удал",
    "перенес",
    "перемест",
    "переимен",
    "отправ",
    "скача",
    "сверн",
    "разверн",
    "напомн",
    "запомн",
    "нажм",
    "сохран",
    "верн",
];

/// Спросить ли рассказчика раньше обычного мозга. `shown`: рассказ только что был, и следующая
/// фраза скорее всего о нём.
#[must_use]
pub fn may_explain(text: &str, shown: bool) -> bool {
    let words = words(text);
    // О деле говорят сразу: «открой», «а теперь открой».
    let deed = any_starts(&words[..words.len().min(4)], &DEEDS);
    if shown {
        return asks(&words) || !deed;
    }
    asks(&words) && !deed && !any_starts(&words, &AT_HAND)
}

/// Слышен ли в словах вопрос, на который отвечают рассказом: рассказчику пора просыпаться, даже
/// если первым ответит обычный мозг.
#[must_use]
pub fn wonders(text: &str) -> bool {
    asks(&words(text))
}

/// Просят ли что-то сделать на компьютере.
#[must_use]
pub fn orders(text: &str) -> bool {
    any_starts(&words(text), &DEEDS)
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn any_starts(words: &[String], list: &[&str]) -> bool {
    words
        .iter()
        .any(|word| list.iter().any(|start| word.starts_with(start)))
}

fn asks(words: &[String]) -> bool {
    any_starts(words, &WONDER) || asks_what(words)
}

/// «Что такое …», «кто такой …», «как устроен …», «чем отличается …».
fn asks_what(words: &[String]) -> bool {
    words.windows(2).any(|pair| {
        let after = pair[1].as_str();
        match pair[0].as_str() {
            "что" | "кто" => after.starts_with("так"),
            "чем" => after.starts_with("отлич"),
            "how" => matches!(after, "do" | "does"),
            _ => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{SHOW_PROTOCOL, ShowLine, ShowReader, may_explain, show_system};

    fn show_line(line: &str) -> Option<ShowLine<'_>> {
        ShowReader::default().line(line)
    }

    #[test]
    fn a_line_is_words_a_stroke_or_a_way_out() {
        assert_eq!(
            show_line("say «Феррари» быстрее."),
            Some(ShowLine::Say("«Феррари» быстрее."))
        );
        assert_eq!(show_line("SAY \"Да.\""), Some(ShowLine::Say("Да.")));
        assert_eq!(show_line(" act "), Some(ShowLine::Act));
        for stroke in ["use fox sit", "act 2", "big 12", "from 0 0 0"] {
            assert_eq!(show_line(stroke), Some(ShowLine::Draw(stroke)));
        }
        for nothing in ["", "say", "say \"\"", "```", "end", "done"] {
            assert_eq!(show_line(nothing), None, "{nothing}");
        }
    }

    #[test]
    fn the_guess_sends_questions_to_the_teller_and_deeds_past_him() {
        for ask in [
            "Объясни, как работает холодильник.",
            "почему небо синее",
            "что такое чёрная дыра",
            "чем отличается вирус от бактерии",
        ] {
            assert!(may_explain(ask, false), "{ask}");
        }
        for other in [
            "объясни эту ошибку",
            "расскажи, что на экране",
            "открой ютуб",
            "напиши маме, почему я опоздал",
            "какая завтра погода",
        ] {
            assert!(!may_explain(other, false), "{other}");
        }
        // Сразу после рассказа спрашивают о нём же, если это не дело.
        assert!(may_explain("а если трение убрать", true));
        assert!(!may_explain("а теперь открой ютуб", true));
    }

    #[test]
    fn the_prompts_hold_together() {
        let system = show_system();
        for word in ["\nact ", "\nsay TEXT", "\nuse THING", "\nmore ", "EXAMPLE"] {
            assert!(system.contains(word), "{word}");
        }
        assert!(SHOW_PROTOCOL.is_ascii() && SHOW_PROTOCOL.lines().count() == 1);
    }
}
