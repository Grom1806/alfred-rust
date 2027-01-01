//! Текст хозяина внутри действия: имя кнопки, печатаемый текст, путь по меню.
//!
//! Правило приватности: такой текст не попадает ни в журнал намерений, ни в события хода.
//! Поэтому [`Target`] при записи отдаёт только длину и короткий отпечаток, а в `Debug`
//! печатает одну длину. Сам текст доступен лишь исполнителю через [`Target::as_str`].

use std::fmt;

use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeStruct;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Текст хозяина, который нельзя записывать (см. описание модуля).
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Target(Box<str>);

/// До такой длины (в символах) отпечаток не пишется, только длина.
const MAX_SHORT_NO_HASH: usize = 10;

/// FNV-1a на 32 бита: быстрый отпечаток без зависимостей. Нужен только чтобы отличить две записи
/// журнала друг от друга. Это не криптография: короткую фразу из словаря по нему можно подобрать,
/// поэтому в журнал идёт лишь он и длина, а не текст.
const fn fnv1a(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    let mut i = 0;
    while i < bytes.len() {
        h ^= bytes[i] as u32;
        h = h.wrapping_mul(0x0100_0193);
        i += 1;
    }
    h
}

impl Target {
    /// Обернуть текст хозяина.
    pub fn new(text: &str) -> Self {
        Self(text.into())
    }

    /// Текст. Только для исполнителя: в журнал и сообщения не передавать.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Длина в символах.
    pub fn len(&self) -> usize {
        self.0.chars().count()
    }

    /// Пуст ли текст.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Target(len={})", self.len())
    }
}

/// Восемь шестнадцатеричных цифр отпечатка на стеке.
fn hex8(mut v: u32) -> [u8; 8] {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = [b'0'; 8];
    for slot in out.iter_mut().rev() {
        *slot = DIGITS[(v & 0xf) as usize];
        v >>= 4;
    }
    out
}

impl Serialize for Target {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let len = self.len();
        // Короткий текст (пин, код, пароль) по 32-битному отпечатку подбирается мгновенно:
        // для него в журнал идёт только длина. Старые строки с `h` читаются как раньше.
        if len <= MAX_SHORT_NO_HASH {
            let mut st = s.serialize_struct("Target", 1)?;
            st.serialize_field("len", &len)?;
            return st.end();
        }
        let hex = hex8(fnv1a(self.0.as_bytes()));
        let mut st = s.serialize_struct("Target", 2)?;
        st.serialize_field("len", &len)?;
        // Цифры ASCII, значит это всегда верная строка.
        st.serialize_field("h", std::str::from_utf8(&hex).unwrap_or(""))?;
        st.end()
    }
}

/// Читается обратно в пустую заглушку: текста в записи нет и взять его неоткуда.
/// Для сверки после сбоя этого достаточно: она ничего не повторяет.
impl<'de> Deserialize<'de> for Target {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Target;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("отпечаток текста {len, h}")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Target, A::Error> {
                let mut seen = false;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "len" => {
                            map.next_value::<usize>()?;
                            seen = true;
                        }
                        _ => {
                            map.next_value::<de::IgnoredAny>()?;
                        }
                    }
                }
                if seen {
                    Ok(Target(Box::from("")))
                } else {
                    Err(de::Error::missing_field("len"))
                }
            }
        }
        d.deserialize_map(V)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_only_length_and_hash() {
        let t = Target::new("секретный пароль");
        let j = serde_json::to_string(&t).unwrap_or_default();
        assert!(j.starts_with(r#"{"len":16,"h":""#), "{j}");
        assert!(!j.contains("секрет") && !j.contains("пароль"), "{j}");
        assert_eq!(j.len(), r#"{"len":16,"h":"xxxxxxxx"}"#.len());
    }

    #[test]
    fn debug_prints_length_only() {
        assert_eq!(format!("{:?}", Target::new("привет")), "Target(len=6)");
    }

    #[test]
    fn same_text_same_hash_different_text_different_hash() {
        let h = |s: &str| serde_json::to_string(&Target::new(s)).unwrap_or_default();
        assert_eq!(h("длинная фраза а"), h("длинная фраза а"));
        assert_ne!(h("длинная фраза а"), h("длинная фраза б"));
        // Короткое: только длина, без отпечатка (пин из четырёх цифр иначе подбирается).
        assert_eq!(h("1234"), r#"{"len":4}"#);
        assert_eq!(h("1234"), h("5678"));
        // Старая строка с отпечатком читается.
        assert!(serde_json::from_str::<Target>(r#"{"len":4,"h":"deadbeef"}"#).is_ok());
    }

    #[test]
    fn roundtrips_to_redacted_placeholder() {
        let j = serde_json::to_string(&Target::new("текст")).unwrap_or_default();
        let back: Result<Target, _> = serde_json::from_str(&j);
        assert_eq!(back.map(|t| t.is_empty()).ok(), Some(true));
    }
}
