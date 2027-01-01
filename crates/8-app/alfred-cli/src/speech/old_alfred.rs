//! Настройки старого Альфреда (Python): папка, голос `ElevenLabs` из `config.local.yaml`/`config.yaml`.
//! Ключи отсюда не читаются: они лежат в Диспетчере учётных данных (см. `alfred_windows::old_alfred_key`).
//! Чистая логика без устройств, проверяется на любой ОС.

use std::path::{Path, PathBuf};

/// Путь в YAML старого Альфреда: `tts` → `elevenlabs` → `voice`.
const VOICE_PATH: [&str; 3] = ["tts", "elevenlabs", "voice"];

/// Что нашлось про голос в настройках старого Альфреда.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OldVoice {
    /// Непустой идентификатор голоса.
    Found(String),
    /// Ключ в настройках есть, но значение пустое.
    Empty,
    /// Настроек или ключа нет.
    Missing,
}

/// Папка старого Альфреда по умолчанию: `<домашняя>\Desktop\alfred`.
/// Имя пользователя не зашито: домашняя папка берётся из `USERPROFILE`.
pub(crate) fn default_dir(userprofile: Option<std::ffi::OsString>) -> Option<PathBuf> {
    let home = PathBuf::from(userprofile.filter(|h| !h.is_empty())?);
    Some(home.join("Desktop").join("alfred"))
}

/// Убрать пробелы по краям и пару одинаковых кавычек.
fn unquote(v: &str) -> &str {
    let v = v.trim();
    for q in ['"', '\''] {
        if let Some(inner) = v.strip_prefix(q).and_then(|r| r.strip_suffix(q)) {
            return inner;
        }
    }
    v
}

/// Отрезать комментарий: `#` вне кавычек в начале или после пробела.
fn strip_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut prev_space = true;
    for (i, c) in line.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '#' && prev_space => return &line[..i],
            Some(_) | None => {}
        }
        prev_space = c.is_whitespace();
    }
    line
}

/// Значение по вложенному пути из простого YAML (отступы, `ключ: значение`, кавычки, комментарии).
/// Списки и многострочные значения не поддерживаются: нужен один скаляр.
/// `None` — пути нет; `Some("")` — путь есть, значение пустое.
pub(crate) fn yaml_get(text: &str, path: &[&str]) -> Option<String> {
    // Стек открытых блоков: (отступ, ключ).
    let mut stack: Vec<(usize, &str)> = Vec::new();
    for raw in text.lines() {
        let line = strip_comment(raw);
        let body = line.trim_start();
        if body.is_empty() || body.starts_with('-') {
            continue;
        }
        let indent = line.len() - body.len();
        let Some((key, value)) = body.split_once(':') else {
            continue;
        };
        let key = unquote(key);
        while stack.last().is_some_and(|&(i, _)| i >= indent) {
            stack.pop();
        }
        let value = unquote(value);
        let on_path = stack.len() < path.len()
            && stack.iter().zip(path).all(|(&(_, k), p)| k == *p)
            && path[stack.len()] == key;
        if !on_path {
            // Не наш путь: блок всё равно открываем, чтобы отступы считались верно.
            stack.push((indent, key));
            continue;
        }
        if stack.len() + 1 == path.len() {
            return Some(value.to_owned());
        }
        stack.push((indent, key));
    }
    None
}

/// Голос из одного файла настроек.
fn voice_from_text(text: &str) -> OldVoice {
    match yaml_get(text, &VOICE_PATH) {
        Some(v) if !v.is_empty() => OldVoice::Found(v),
        Some(_) => OldVoice::Empty,
        None => OldVoice::Missing,
    }
}

/// Голос из папки старого Альфреда: `config.local.yaml`, затем `config.yaml`.
/// Непустое значение из первого файла сильнее; пустое не мешает взять следующий файл.
pub(crate) fn old_voice(dir: &Path) -> OldVoice {
    let mut result = OldVoice::Missing;
    for name in ["config.local.yaml", "config.yaml"] {
        let Ok(text) = std::fs::read_to_string(dir.join(name)) else {
            continue;
        };
        match voice_from_text(&text) {
            found @ OldVoice::Found(_) => return found,
            OldVoice::Empty => result = OldVoice::Empty,
            OldVoice::Missing => {}
        }
    }
    result
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const YAML: &str = "\
# настройки
language: ru   # язык

tts:
  provider: eleven
  elevenlabs:
    model: \"eleven_flash\"
    voice: \"abc123XYZ\"  # голос
  other:
    voice: nope
stt:
  voice: zzz
";

    #[test]
    fn reads_nested_quoted_value_with_comment() {
        assert_eq!(yaml_get(YAML, &VOICE_PATH).as_deref(), Some("abc123XYZ"));
    }

    #[test]
    fn single_quotes_and_plain() {
        let t = "tts:\n  elevenlabs:\n    voice: 'id_1'\n";
        assert_eq!(yaml_get(t, &VOICE_PATH).as_deref(), Some("id_1"));
        let t = "tts:\n    elevenlabs:\n        voice: plain-id\n";
        assert_eq!(yaml_get(t, &VOICE_PATH).as_deref(), Some("plain-id"));
    }

    #[test]
    fn missing_path_is_none() {
        assert_eq!(yaml_get("tts:\n  provider: x\n", &VOICE_PATH), None);
        assert_eq!(yaml_get("", &VOICE_PATH), None);
        // Тот же ключ в чужом блоке не считается.
        assert_eq!(
            yaml_get("stt:\n  elevenlabs:\n    voice: q\n", &VOICE_PATH),
            None
        );
    }

    #[test]
    fn empty_value_is_some_empty() {
        for t in [
            "tts:\n  elevenlabs:\n    voice:\n",
            "tts:\n  elevenlabs:\n    voice: \"\"\n",
            "tts:\n  elevenlabs:\n    voice: '' # нет\n",
        ] {
            assert_eq!(yaml_get(t, &VOICE_PATH).as_deref(), Some(""), "{t}");
        }
    }

    #[test]
    fn hash_inside_quotes_is_not_comment() {
        let t = "tts:\n  elevenlabs:\n    voice: \"a#b\"\n";
        assert_eq!(yaml_get(t, &VOICE_PATH).as_deref(), Some("a#b"));
    }

    #[test]
    fn voice_states() {
        assert_eq!(voice_from_text(YAML), OldVoice::Found("abc123XYZ".into()));
        assert_eq!(
            voice_from_text("tts:\n  elevenlabs:\n    voice: \"\"\n"),
            OldVoice::Empty
        );
        assert_eq!(voice_from_text("a: b\n"), OldVoice::Missing);
    }

    #[test]
    fn local_config_wins_and_empty_falls_back() {
        let dir = std::env::temp_dir().join(format!("alfred-old-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let w = |n: &str, c: &str| std::fs::write(dir.join(n), c).unwrap();
        assert_eq!(old_voice(&dir), OldVoice::Missing);
        w("config.yaml", "tts:\n  elevenlabs:\n    voice: base\n");
        assert_eq!(old_voice(&dir), OldVoice::Found("base".into()));
        w(
            "config.local.yaml",
            "tts:\n  elevenlabs:\n    voice: \"\"\n",
        );
        assert_eq!(old_voice(&dir), OldVoice::Found("base".into()));
        w(
            "config.local.yaml",
            "tts:\n  elevenlabs:\n    voice: mine\n",
        );
        assert_eq!(old_voice(&dir), OldVoice::Found("mine".into()));
        w("config.yaml", "");
        std::fs::remove_file(dir.join("config.local.yaml")).unwrap();
        assert_eq!(old_voice(&dir), OldVoice::Missing);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn default_dir_uses_profile() {
        let d = default_dir(Some("C:\\Users\\x".into())).unwrap();
        assert!(d.ends_with("Desktop/alfred") || d.ends_with("Desktop\\alfred"));
        assert!(d.starts_with("C:\\Users\\x"));
        assert_eq!(default_dir(None), None);
        assert_eq!(default_dir(Some(String::new().into())), None);
    }
}
