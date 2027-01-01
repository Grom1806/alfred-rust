//! Разговор по каналу: помощник называет одноразовое слово, Альфред повторяет его в единственной
//! просьбе, помощник отвечает и кладёт трубку. Записанную просьбу второй раз не подать: слово уже
//! другое.

use crate::policy::all_digits;

/// Начало каждой строки: номер разговора. Чужой или другой версии ответа нет.
const HEAD: &str = "alfred-close-1";
/// Просьба со слов хозяина. Других источников помощник не знает.
const OWNER: &str = "owner";
/// Длиннее строк не бывает.
pub const MAX_LINE: usize = 160;

/// Что просят.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// Попросить окно закрыться.
    Close {
        /// Номер окна.
        hwnd: u64,
    },
    /// Остановить программу `pid`, чьё окно зависло и на просьбу не ответило.
    Stop {
        /// Номер окна.
        hwnd: u64,
        /// Номер процесса, которому оно принадлежит.
        pid: u32,
    },
}

/// Ответ помощника.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Окну ушла просьба закрыться.
    Asked,
    /// Зависшая программа остановлена.
    Stopped,
    /// Окна уже нет.
    Gone,
    /// Система или защита.
    Protected,
    /// Консоль или установщик: останавливать силой нельзя.
    Working,
    /// Окно отвечает, останавливать нечего.
    Alive,
    /// Программа другого пользователя или без прав администратора.
    NotMine,
    /// Просит не Альфред, или просьба непонятна.
    Denied,
    /// Windows не дала.
    Failed,
}

const ANSWERS: [(Answer, &str); 9] = [
    (Answer::Asked, "asked"),
    (Answer::Stopped, "stopped"),
    (Answer::Gone, "gone"),
    (Answer::Protected, "protected"),
    (Answer::Working, "working"),
    (Answer::Alive, "alive"),
    (Answer::NotMine, "not-mine"),
    (Answer::Denied, "denied"),
    (Answer::Failed, "failed"),
];

impl Answer {
    /// Слово ответа в канале и в журнале.
    #[must_use]
    pub fn word(self) -> &'static str {
        ANSWERS
            .iter()
            .find(|(a, _)| *a == self)
            .map_or("failed", |(_, word)| word)
    }
}

/// Первая строка помощника.
#[must_use]
pub fn hello(nonce: &str) -> String {
    format!("{HEAD} {nonce}\n")
}

/// Одноразовое слово из первой строки помощника.
#[must_use]
pub fn read_hello(line: &str) -> Option<&str> {
    let nonce = line.strip_prefix(HEAD)?.strip_prefix(' ')?;
    (nonce.len() == 32 && nonce.bytes().all(|b| b.is_ascii_hexdigit())).then_some(nonce)
}

/// Строка просьбы.
#[must_use]
pub fn request(nonce: &str, ask: Ask) -> String {
    match ask {
        Ask::Close { hwnd } => format!("{HEAD} {nonce} {OWNER} close {hwnd}\n"),
        Ask::Stop { hwnd, pid } => format!("{HEAD} {nonce} {OWNER} stop {hwnd} {pid}\n"),
    }
}

/// Просьба из строки. `None`: слово не то, источник не хозяин, дела такого нет.
#[must_use]
pub fn read_request(line: &str, nonce: &str) -> Option<Ask> {
    let words: Vec<&str> = line.split(' ').collect();
    let (&[head, said, who, ref deed @ ..], true) = (words.as_slice(), nonce.len() == 32) else {
        return None;
    };
    if head != HEAD || said != nonce || who != OWNER {
        return None;
    }
    match deed {
        ["close", hwnd] => Some(Ask::Close {
            hwnd: number(hwnd)?,
        }),
        ["stop", hwnd, pid] => Some(Ask::Stop {
            hwnd: number(hwnd)?,
            pid: u32::try_from(number(pid)?).ok()?,
        }),
        _ => None,
    }
}

/// Номер окна или процесса: только цифры, 0 и 4 (сама Windows) не годятся.
fn number(text: &str) -> Option<u64> {
    all_digits(text)
        .then(|| text.parse().ok())?
        .filter(|n| *n > 4)
}

/// Строка ответа.
#[must_use]
pub fn answer(nonce: &str, answer: Answer) -> String {
    format!("{HEAD} {nonce} {}\n", answer.word())
}

/// Ответ на просьбу с этим словом.
#[must_use]
pub fn read_answer(line: &str, nonce: &str) -> Option<Answer> {
    let word = line
        .strip_prefix(HEAD)?
        .strip_prefix(' ')?
        .strip_prefix(nonce)?
        .strip_prefix(' ')?;
    ANSWERS.iter().find(|(_, w)| *w == word).map(|(a, _)| *a)
}

#[cfg(test)]
mod tests {
    use super::*;

    const N: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn a_request_survives_the_trip_and_only_with_its_word() {
        for ask in [Ask::Close { hwnd: 131_842 }, Ask::Stop { hwnd: 9, pid: 77 }] {
            let line = request(N, ask);
            assert!(line.len() <= MAX_LINE);
            assert_eq!(read_request(line.trim_end(), N), Some(ask));
            let other = "f".repeat(32);
            assert_eq!(read_request(line.trim_end(), &other), None);
        }
        assert_eq!(read_hello(hello(N).trim_end()), Some(N));
        let told = answer(N, Answer::Asked);
        assert_eq!(read_answer(told.trim_end(), N), Some(Answer::Asked));
    }

    #[test]
    fn anything_else_is_not_a_request() {
        for tail in [
            "owner run calc.exe",
            "owner close",
            "owner close 5 6",
            "owner close +55",
            "owner close 4",
            "owner stop 55",
            "owner stop 55 4294967296",
            "page close 55",
            "",
        ] {
            assert_eq!(
                read_request(&format!("{HEAD} {N} {tail}"), N),
                None,
                "{tail}"
            );
        }
    }
}
