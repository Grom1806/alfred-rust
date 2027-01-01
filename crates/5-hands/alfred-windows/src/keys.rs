//! Ключи в Диспетчере учётных данных Windows: свои и старого Альфреда (Python, библиотека
//! `keyring`).
//!
//! Свой ключ хозяин даёт сам, он лежит в цели `Alfred 2/<имя>`.
//!
//! Раскладка старой программы: служба `alfred`; запись с именем `__index__` хранит JSON-список
//! меток вида `elevenlabs#1`; сам ключ лежит под именем-меткой. Первая запись службы живёт в цели
//! `alfred`, остальные (с другим именем) в составной цели `<имя>@alfred`. Пароль в UTF-16-LE.
//! Свежий ключ провайдера: последняя метка с его префиксом в индексе.
//!
//! Ключ читается только в момент вызова, на ПК хозяина; он не попадает ни в `Debug`, ни в ошибки.

use std::fmt;

/// Служба старого Альфреда в `keyring`.
#[cfg_attr(not(windows), allow(dead_code))]
const SERVICE: &str = "alfred";
/// Имя записи-индекса.
#[cfg_attr(not(windows), allow(dead_code))]
const INDEX_USER: &str = "__index__";
/// Приставка своих записей: со старой программой они не пересекаются.
#[cfg_attr(not(windows), allow(dead_code))]
const OWN: &str = "Alfred 2/";
/// Предел длины метки и провайдера: настоящие метки короткие.
const NAME_MAX: usize = 64;

/// Секрет: байты UTF-8, затираются нулями при освобождении, `Debug` их не показывает.
pub struct Secret(Box<[u8]>);

impl Secret {
    #[cfg_attr(not(windows), allow(dead_code))]
    fn from_string(s: String) -> Self {
        Self(s.into_bytes().into_boxed_slice())
    }

    /// Значение для передачи сетевому клиенту. Не печатать и не журналировать.
    #[must_use]
    pub fn expose(&self) -> &str {
        // Байты пришли из `String`, так что это всегда верный UTF-8; иначе пусто.
        std::str::from_utf8(&self.0).unwrap_or("")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// Почему ключ не прочитан. Текст значения сюда не попадает.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    /// Имя провайдера содержит недопустимые символы.
    #[error("недопустимое имя провайдера")]
    InvalidName,
    /// Диспетчер учётных данных ответил ошибкой (код HRESULT).
    #[error("Диспетчер учётных данных вернул ошибку {0:#010x}")]
    Os(i32),
    /// Пароль в записи не разбирается как UTF-16.
    #[error("пароль в записи не разбирается")]
    Encoding,
}

/// Метка или провайдер: ASCII-буквы, цифры, `# _ - .`, не пусто, не длиннее предела.
fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= NAME_MAX
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'#' | b'_' | b'-' | b'.'))
}

/// Свежая метка провайдера: последняя в индексе с префиксом `<провайдер>#`.
/// Битый JSON или метки с недопустимыми символами дают `None` / пропуск.
#[cfg_attr(not(windows), allow(dead_code))]
fn pick_label(index_json: &str, provider: &str) -> Option<String> {
    let labels: Vec<String> = serde_json::from_str(index_json).ok()?;
    let prefix = format!("{provider}#");
    labels
        .into_iter()
        .rev()
        .find(|l| l.starts_with(&prefix) && valid_name(l))
}

/// Цели записи в порядке проверки: сама служба, затем `<имя>@служба`.
#[cfg_attr(not(windows), allow(dead_code))]
fn target_names(username: &str) -> [String; 2] {
    [SERVICE.to_owned(), format!("{username}@{SERVICE}")]
}

/// Какая цель подходит записи: служба, если имя пользователя в ней совпало, иначе составная.
/// Чистая часть логики `keyring` (`_resolve_credential`), проверяется на любой ОС.
#[cfg_attr(not(windows), allow(dead_code))]
fn matches_user(record_user: &str, username: &str) -> bool {
    record_user == username
}

/// UTF-16-LE байты в строку; нечётная длина или непарные суррогаты — ошибка. Промежуточное затирается.
#[cfg_attr(not(windows), allow(dead_code))]
fn decode_utf16le(mut bytes: Vec<u8>) -> Result<String, KeyError> {
    let res = if bytes.len().is_multiple_of(2) {
        let mut units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        let s = String::from_utf16(&units).map_err(|_| KeyError::Encoding);
        units.fill(0);
        s
    } else {
        Err(KeyError::Encoding)
    };
    bytes.fill(0);
    res
}

#[cfg(windows)]
impl From<crate::sys::cred::CredFail> for KeyError {
    fn from(e: crate::sys::cred::CredFail) -> Self {
        let crate::sys::cred::CredFail::Os(code) = e;
        Self::Os(code)
    }
}

/// Имя своей записи.
#[cfg(windows)]
fn own_target(name: &str) -> Result<String, KeyError> {
    let is_good = valid_name(name);
    is_good
        .then(|| format!("{OWN}{name}"))
        .ok_or(KeyError::InvalidName)
}

/// Ключ, который хозяин дал самому Альфреду. `Ok(None)`: не давал. Вне Windows всегда `Ok(None)`.
///
/// # Errors
/// [`KeyError::InvalidName`] для плохого имени, [`KeyError::Os`] при сбое системы,
/// [`KeyError::Encoding`], если в записи не UTF-16.
#[cfg(windows)]
pub fn own_key(name: &str) -> Result<Option<Secret>, KeyError> {
    let Some(rec) = crate::sys::cred::read_generic(&own_target(name)?)? else {
        return Ok(None);
    };
    Ok(Some(Secret::from_string(decode_utf16le(rec.blob)?)))
}

/// Положить ключ хозяина в хранилище этого ПК; прежний заменяется.
///
/// # Errors
/// [`KeyError::InvalidName`] для плохого имени, [`KeyError::Os`] при сбое системы.
#[cfg(windows)]
pub fn keep_key(name: &str, key: &str) -> Result<(), KeyError> {
    let target = own_target(name)?;
    let mut blob: Vec<u8> = key.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let kept = crate::sys::cred::write_generic(&target, name, &mut blob);
    blob.fill(0);
    Ok(kept?)
}

/// Забыть ключ хозяина. Его и не было: тоже хорошо.
///
/// # Errors
/// [`KeyError::InvalidName`] для плохого имени, [`KeyError::Os`] при сбое системы.
#[cfg(windows)]
pub fn forget_key(name: &str) -> Result<(), KeyError> {
    Ok(crate::sys::cred::delete_generic(&own_target(name)?)?)
}

/// Пароль службы `alfred` для имени пользователя по правилам `keyring`.
#[cfg(windows)]
fn get_password(username: &str) -> Result<Option<String>, KeyError> {
    for target in target_names(username) {
        if let Some(rec) = crate::sys::cred::read_generic(&target)? {
            if target == SERVICE && !matches_user(&rec.user, username) {
                let mut blob = rec.blob;
                blob.fill(0);
                continue;
            }
            return decode_utf16le(rec.blob).map(Some);
        }
    }
    Ok(None)
}

/// Свежий ключ провайдера (`elevenlabs`, `anthropic`…) из хранилища старого Альфреда.
/// `Ok(None)`: индекса, метки или записи нет. Вне Windows всегда `Ok(None)`.
///
/// # Errors
/// [`KeyError::InvalidName`] для плохого имени провайдера, [`KeyError::Os`] при сбое системы,
/// [`KeyError::Encoding`], если пароль не UTF-16.
#[cfg(windows)]
pub fn old_alfred_key(provider: &str) -> Result<Option<Secret>, KeyError> {
    if !valid_name(provider) || provider.contains('#') {
        return Err(KeyError::InvalidName);
    }
    let Some(index) = get_password(INDEX_USER)? else {
        return Ok(None);
    };
    let Some(label) = pick_label(&index, provider) else {
        return Ok(None);
    };
    Ok(get_password(&label)?.map(Secret::from_string))
}

/// Вне Windows хранилища старого Альфреда нет.
///
/// # Errors
/// [`KeyError::InvalidName`] для плохого имени провайдера.
#[cfg(not(windows))]
pub fn old_alfred_key(provider: &str) -> Result<Option<Secret>, KeyError> {
    if !valid_name(provider) || provider.contains('#') {
        return Err(KeyError::InvalidName);
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn picks_last_label_of_provider() {
        let idx = r#"["elevenlabs#1","anthropic#1","elevenlabs#2"]"#;
        assert_eq!(
            pick_label(idx, "elevenlabs").as_deref(),
            Some("elevenlabs#2")
        );
        assert_eq!(pick_label(idx, "anthropic").as_deref(), Some("anthropic#1"));
        assert_eq!(pick_label(idx, "openai"), None);
    }

    #[test]
    fn prefix_must_match_whole_provider() {
        assert_eq!(pick_label(r#"["elevenlabs2#1"]"#, "elevenlabs"), None);
    }

    #[test]
    fn malformed_index_gives_none() {
        assert_eq!(pick_label("не json", "elevenlabs"), None);
        assert_eq!(pick_label(r#"{"a":1}"#, "elevenlabs"), None);
        assert_eq!(pick_label("[1,2]", "elevenlabs"), None);
    }

    #[test]
    fn skips_labels_with_bad_characters() {
        let idx = r#"["elevenlabs#1","elevenlabs#2@evil\\x"]"#;
        assert_eq!(
            pick_label(idx, "elevenlabs").as_deref(),
            Some("elevenlabs#1")
        );
    }

    #[test]
    fn builds_targets() {
        assert_eq!(
            target_names("elevenlabs#2"),
            ["alfred".to_owned(), "elevenlabs#2@alfred".to_owned()]
        );
        assert!(matches_user("a", "a"));
        assert!(!matches_user("a", "b"));
    }

    #[test]
    fn name_validation() {
        assert!(valid_name("elevenlabs#1"));
        assert!(!valid_name(""));
        assert!(!valid_name("a b"));
        assert!(!valid_name("a@b"));
        assert!(!valid_name(&"a".repeat(65)));
    }

    #[test]
    fn decodes_utf16le_and_rejects_odd() {
        let bytes: Vec<u8> = "ключ-1".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode_utf16le(bytes).unwrap(), "ключ-1");
        assert_eq!(decode_utf16le(vec![1, 2, 3]), Err(KeyError::Encoding));
        assert_eq!(decode_utf16le(vec![0x00, 0xD8]), Err(KeyError::Encoding));
    }

    #[test]
    fn secret_debug_hides_value_and_expose_works() {
        let s = Secret::from_string("sk-very-secret".to_owned());
        assert_eq!(format!("{s:?}"), "***");
        assert_eq!(s.expose(), "sk-very-secret");
    }

    #[test]
    fn secret_wipes_on_drop() {
        let mut s = Secret::from_string("abc".to_owned());
        s.0.fill(0);
        assert_eq!(s.expose(), "\0\0\0");
    }

    #[cfg(not(windows))]
    #[test]
    fn stub_returns_none_off_windows() {
        assert!(old_alfred_key("elevenlabs").unwrap().is_none());
        assert_eq!(old_alfred_key("a b").unwrap_err(), KeyError::InvalidName);
    }
}
