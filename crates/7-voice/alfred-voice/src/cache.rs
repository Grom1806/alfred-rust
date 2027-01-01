//! Кэш готовых фраз Альфреда: звук коротких стандартных ответов («Готово.», «Открыл Блокнот.»)
//! лежит файлами PCM, и такой ответ начинает звучать сразу, без сети и синтеза.
//!
//! Что хранится, а что нет:
//! - только собственные фразы Альфреда из шаблонов ответов; слова хозяина сюда не попадают.
//!   Первая защита: вызывающий сам помечает фразу «стандартной» (`Tts::set_stock`) и только
//!   когда ответ собран кодом, а не мозгом. Вторая защита здесь: [`is_stock`] отвергает всё
//!   длиннее четырёх слов, с цифрами, кавычками и прочим, чего в шаблонах без подстановки нет;
//! - файл называется хэшем (текст, голос, модель, формат), а внутри только звук: по файлам
//!   текст не восстановить;
//! - общий размер ограничен (по умолчанию 20 МБ), лишнее удаляется с самых давних по времени
//!   последнего использования; каждое попадание обновляет время файла.
//!
//! `ALFRED_VOICE_CACHE=0` выключает кэш целиком.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Общий размер кэша по умолчанию: 20 МБ (около часа речи при 16 кГц).
pub const DEFAULT_CAP: u64 = 20 * 1024 * 1024;
/// Самый длинный звук одной фразы: 512 КБ (16 секунд). Дольше стандартных фраз не бывает.
pub const MAX_ENTRY: usize = 512 * 1024;
/// Больше слов стандартной фразы быть не может.
const MAX_WORDS: usize = 4;
/// Предел длины стандартной фразы в символах.
const MAX_CHARS: usize = 48;
/// Версия содержимого: смена настроек голоса или формата делает старые файлы чужими.
const FORMAT: &str = "pcm_16000/v1";
const EXT: &str = "pcm";

/// Можно ли фразу класть в кэш: короткая, из слов и простых знаков, без цифр и кавычек.
/// Это второй рубеж; первый — пометка вызывающего, что фраза из шаблона ответа.
#[must_use]
pub fn is_stock(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() || t.chars().count() > MAX_CHARS {
        return false;
    }
    let ok_chars = t
        .chars()
        .all(|c| c.is_alphabetic() || matches!(c, ' ' | '-' | '.' | ',' | '!' | '?'));
    ok_chars && t.split_whitespace().count() <= MAX_WORDS
}

/// Кэш звука фраз в одной папке.
#[derive(Debug, Clone)]
pub struct PhraseCache {
    dir: PathBuf,
    cap: u64,
}

impl PhraseCache {
    /// Кэш в папке `dir` с пределом по умолчанию. Папка создаётся при первой записи.
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            cap: DEFAULT_CAP,
        }
    }

    /// То же, но `ALFRED_VOICE_CACHE=0` даёт `None`.
    #[must_use]
    pub fn from_env(dir: impl Into<PathBuf>) -> Option<Self> {
        match std::env::var("ALFRED_VOICE_CACHE") {
            Ok(v) if v.trim() == "0" => None,
            _ => Some(Self::new(dir)),
        }
    }

    /// Другой предел общего размера, байт.
    #[must_use]
    pub const fn with_cap(mut self, cap: u64) -> Self {
        self.cap = cap;
        self
    }

    /// Папка кэша.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Ключ фразы: хэш текста, голоса, модели и формата звука (32 шестнадцатеричных знака).
    #[must_use]
    pub fn key(text: &str, voice: &str, model: &str) -> String {
        let (mut a, mut b) = (0xcbf2_9ce4_8422_2325_u64, 0x8422_2325_cbf2_9ce4_u64);
        for part in [text.trim(), voice, model, FORMAT] {
            for &byte in part.as_bytes().iter().chain(&[0]) {
                a = (a ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
                b = (b.rotate_left(5) ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        format!("{a:016x}{b:016x}")
    }

    fn path(&self, key: &str) -> Option<PathBuf> {
        // Ключ приходит только из `key`, но путь собирается осторожно.
        key.bytes()
            .all(|b| b.is_ascii_hexdigit())
            .then(|| self.dir.join(format!("{key}.{EXT}")))
    }

    /// Звук фразы, если он есть. Попадание освежает время файла (для LRU).
    #[must_use]
    pub fn get(&self, key: &str) -> Option<Vec<u8>> {
        let path = self.path(key)?;
        let mut file = OpenOptions::new().read(true).write(true).open(&path).ok()?;
        let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
        if len == 0 || len > MAX_ENTRY || !len.is_multiple_of(2) {
            return None;
        }
        let mut pcm = Vec::with_capacity(len);
        file.read_to_end(&mut pcm).ok()?;
        let _ = file.set_modified(SystemTime::now());
        (pcm.len() == len).then_some(pcm)
    }

    /// Положить звук фразы. Чужой формат (пусто, нечётная длина, слишком длинно) отвергается.
    /// После записи кэш подрезается до предела.
    pub fn put(&self, key: &str, pcm: &[u8]) -> io::Result<()> {
        let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidInput, m.to_owned());
        let path = self.path(key).ok_or_else(|| bad("ключ"))?;
        if pcm.is_empty() || pcm.len() > MAX_ENTRY || !pcm.len().is_multiple_of(2) {
            return Err(bad("звук"));
        }
        fs::create_dir_all(&self.dir)?;
        let tmp = path.with_extension("tmp");
        let mut f = File::create(&tmp)?;
        f.write_all(pcm)?;
        f.flush()?;
        drop(f);
        fs::rename(&tmp, &path)?;
        self.trim();
        Ok(())
    }

    /// Удалить самые давние файлы, пока общий размер больше предела.
    fn trim(&self) {
        let Ok(rd) = fs::read_dir(&self.dir) else {
            return;
        };
        let mut files: Vec<(SystemTime, u64, PathBuf)> = rd
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|x| x == EXT || x == "tmp"))
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                m.is_file().then(|| {
                    (
                        m.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                        m.len(),
                        e.path(),
                    )
                })
            })
            .collect();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        if total <= self.cap {
            return;
        }
        files.sort_by_key(|f| f.0);
        for (_, len, path) in files {
            if total <= self.cap {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(len);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("alfred-cache-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn only_short_plain_phrases_are_stock() {
        assert!(is_stock("Готово."));
        assert!(is_stock("Открыл Блокнот."));
        assert!(is_stock("Курсор больше."));
        // Слова хозяина: цифры, кавычки, длина.
        assert!(!is_stock("Нажал «Сохранить»."));
        assert!(!is_stock("Громкость 30."));
        assert!(!is_stock("Открыл мой очень личный документ про зарплату."));
        assert!(!is_stock("Не вижу окна: «пароль»"));
        assert!(!is_stock(""));
    }

    #[test]
    fn put_get_roundtrip_and_bad_audio_is_refused() {
        let dir = tmp("rt");
        let c = PhraseCache::new(&dir);
        let k = PhraseCache::key("Готово.", "v1", "m1");
        assert_eq!(k.len(), 32);
        assert_ne!(k, PhraseCache::key("Готово.", "v2", "m1"));
        assert!(c.get(&k).is_none());
        c.put(&k, &[1, 2, 3, 4]).unwrap();
        assert_eq!(c.get(&k).unwrap(), [1, 2, 3, 4]);
        assert!(c.put(&k, &[1, 2, 3]).is_err());
        assert!(c.put(&k, &[]).is_err());
        assert!(c.put("../x", &[1, 2]).is_err());
        assert!(c.get("../x").is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn size_cap_drops_least_recently_used() {
        let dir = tmp("cap");
        let c = PhraseCache::new(&dir).with_cap(2000);
        let (a, b, d) = (
            PhraseCache::key("а", "v", "m"),
            PhraseCache::key("б", "v", "m"),
            PhraseCache::key("в", "v", "m"),
        );
        c.put(&a, &[0; 800]).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        c.put(&b, &[0; 800]).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        // Освежили «а»: теперь самая давняя «б».
        assert!(c.get(&a).is_some());
        std::thread::sleep(Duration::from_millis(30));
        c.put(&d, &[0; 800]).unwrap();
        assert!(c.get(&a).is_some());
        assert!(c.get(&b).is_none());
        assert!(c.get(&d).is_some());
        let total: u64 = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().metadata().unwrap().len())
            .sum();
        assert!(total <= 2000, "{total}");
        let _ = fs::remove_dir_all(&dir);
    }
}
