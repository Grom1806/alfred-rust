//! Кому можно говорить с Альфредом: только одному привязанному личному чату.
//!
//! Пока чат не привязан, Альфред ждёт код сопряжения, который печатается лишь на ПК хозяина.
//! Чужим не отвечает вообще (бот не выдаёт, что слушает). Неверные попытки считаются:
//! после [`MAX_FAILS`] приём кода замирает на [`LOCK`].

use std::hash::{BuildHasher, Hasher, RandomState};
use std::time::{Duration, Instant};

use crate::api::Update;

/// Неверных попыток подряд до паузы.
pub const MAX_FAILS: u8 = 5;
/// Пауза после [`MAX_FAILS`] неверных попыток.
pub const LOCK: Duration = Duration::from_secs(600);
const CODE_DIGITS: u32 = 8;

/// Что делать с входящим сообщением.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Сообщение хозяина: передать Альфреду.
    Accept(String),
    /// Код верный: чат привязан, сохранить его.
    Paired(i64),
    /// Молча пропустить.
    Ignore,
    /// Хозяин прислал не текст (голосовое, фото, файл).
    NotText,
}

enum State {
    Bound(i64),
    Waiting {
        code: Box<str>,
        fails: u8,
        locked_until: Option<Instant>,
    },
}

/// Привязка чата хозяина.
pub struct Pairing(State);

impl Pairing {
    /// Чат уже привязан раньше.
    #[must_use]
    pub const fn bound(chat: i64) -> Self {
        Self(State::Bound(chat))
    }

    /// Чат не привязан: ждём `code`.
    #[must_use]
    pub fn waiting(code: &str) -> Self {
        Self(State::Waiting {
            code: code.into(),
            fails: 0,
            locked_until: None,
        })
    }

    /// Код сопряжения, если он ждёт (для печати на ПК).
    #[must_use]
    pub fn pending_code(&self) -> Option<&str> {
        match &self.0 {
            State::Waiting { code, .. } => Some(code),
            State::Bound(_) => None,
        }
    }

    /// Привязанный чат.
    #[must_use]
    pub const fn chat(&self) -> Option<i64> {
        match self.0 {
            State::Bound(c) => Some(c),
            State::Waiting { .. } => None,
        }
    }

    /// Решает судьбу сообщения. `now` подаёт вызывающий: часы не зашиты.
    pub fn admit(&mut self, up: &Update, now: Instant) -> Verdict {
        // Только личные чаты: в группе «хозяином» мог бы оказаться кто угодно.
        if !up.private || up.chat == 0 {
            return Verdict::Ignore;
        }
        let Some(text) = up.text.as_deref() else {
            return if self.chat() == Some(up.chat) {
                Verdict::NotText
            } else {
                Verdict::Ignore
            };
        };
        match &mut self.0 {
            State::Bound(chat) => {
                if up.chat == *chat {
                    Verdict::Accept(text.to_owned())
                } else {
                    Verdict::Ignore
                }
            }
            State::Waiting {
                code,
                fails,
                locked_until,
            } => {
                if let Some(t) = *locked_until {
                    if now < t {
                        return Verdict::Ignore;
                    }
                    *locked_until = None;
                    *fails = 0;
                }
                let guess = text.trim();
                let guess = guess.strip_prefix("/start").map_or(guess, str::trim);
                if same(guess.as_bytes(), code.as_bytes()) {
                    let chat = up.chat;
                    self.0 = State::Bound(chat);
                    return Verdict::Paired(chat);
                }
                *fails += 1;
                if *fails >= MAX_FAILS {
                    *locked_until = Some(now + LOCK);
                }
                Verdict::Ignore
            }
        }
    }
}

/// Сравнение без раннего выхода: время не выдаёт, сколько цифр совпало.
fn same(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    for (i, y) in b.iter().enumerate() {
        diff |= usize::from(a.get(i).copied().unwrap_or(0) ^ y);
    }
    diff == 0
}

/// Новый код из криптографического источника ОС (`BCryptGenRandom` и аналоги). Если ОС
/// отказала - запасной путь через `RandomState` (его тоже засевает ОС) и время.
#[must_use]
pub fn new_code() -> String {
    let mut buf = [0u8; 8];
    let mut n = if getrandom::fill(&mut buf).is_ok() {
        u64::from_le_bytes(buf)
    } else {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        h.finish() ^ RandomState::new().build_hasher().finish().rotate_left(17)
    };
    n %= 10_u64.pow(CODE_DIGITS);
    format!("{n:0width$}", width = CODE_DIGITS as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(chat: i64, private: bool, text: &str) -> Update {
        Update {
            id: 1,
            chat,
            private,
            date: 0,
            text: Some(text.into()),
        }
    }

    #[test]
    fn strangers_get_nothing_and_owner_passes() {
        let now = Instant::now();
        let mut p = Pairing::bound(42);
        assert_eq!(
            p.admit(&msg(42, true, "открой блокнот"), now),
            Verdict::Accept("открой блокнот".into())
        );
        assert_eq!(
            p.admit(&msg(7, true, "открой блокнот"), now),
            Verdict::Ignore
        );
        assert_eq!(p.admit(&msg(42, false, "из группы"), now), Verdict::Ignore);
    }

    #[test]
    fn right_code_pairs_and_wrong_codes_lock() {
        let now = Instant::now();
        let mut p = Pairing::waiting("12345678");
        for _ in 0..MAX_FAILS {
            assert_eq!(p.admit(&msg(9, true, "00000000"), now), Verdict::Ignore);
        }
        // Даже верный код в паузе не принимается.
        assert_eq!(p.admit(&msg(9, true, "12345678"), now), Verdict::Ignore);
        let later = now + LOCK + Duration::from_secs(1);
        assert_eq!(
            p.admit(&msg(9, true, "/start 12345678"), later),
            Verdict::Paired(9)
        );
        assert_eq!(p.chat(), Some(9));
        assert_eq!(p.admit(&msg(8, true, "привет"), later), Verdict::Ignore);
    }

    #[test]
    fn codes_have_fixed_width() {
        assert_eq!(new_code().len(), CODE_DIGITS as usize);
    }
}
