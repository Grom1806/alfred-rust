//! Известные папки пользователя: Windows спрашиваем у оболочки, в остальных системах берём из окружения.

use std::path::{Path, PathBuf};

use alfred_fuzzy::Lexicon;
use serde::{Deserialize, Serialize};

/// Известная папка.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KnownFolder {
    /// Рабочий стол.
    Desktop,
    /// Документы.
    Documents,
    /// Загрузки.
    Downloads,
    /// Изображения.
    Pictures,
    /// Музыка.
    Music,
    /// Видео.
    Videos,
}

impl KnownFolder {
    /// Все известные папки.
    pub const ALL: [Self; 6] = [
        Self::Desktop,
        Self::Documents,
        Self::Downloads,
        Self::Pictures,
        Self::Music,
        Self::Videos,
    ];

    /// Имя каталога под домашним (запасной вариант).
    const fn home_name(self) -> &'static str {
        match self {
            Self::Desktop => "Desktop",
            Self::Documents => "Documents",
            Self::Downloads => "Downloads",
            Self::Pictures => "Pictures",
            Self::Music => "Music",
            Self::Videos => "Videos",
        }
    }

    /// Название для хозяина.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Desktop => "Рабочий стол",
            Self::Documents => "Документы",
            Self::Downloads => "Загрузки",
            Self::Pictures => "Изображения",
            // Слова «музыка» Альфред не говорит.
            Self::Music => "Аудио",
            Self::Videos => "Видео",
        }
    }

    /// Ключ переменной XDG user-dirs.
    const fn xdg_var(self) -> &'static str {
        match self {
            Self::Desktop => "XDG_DESKTOP_DIR",
            Self::Documents => "XDG_DOCUMENTS_DIR",
            Self::Downloads => "XDG_DOWNLOAD_DIR",
            Self::Pictures => "XDG_PICTURES_DIR",
            Self::Music => "XDG_MUSIC_DIR",
            Self::Videos => "XDG_VIDEOS_DIR",
        }
    }

    /// Путь папки: оболочка Windows, иначе переменная XDG, иначе `<дом>/<Имя>`.
    #[must_use]
    pub fn resolve(self) -> Option<PathBuf> {
        #[cfg(windows)]
        if let Some(p) = crate::sys::known_folder(self) {
            return Some(p);
        }
        env_fallback(self, |k| std::env::var_os(k).map(PathBuf::from))
    }

    /// Папка по имени каталога, каким её пишет мозг: «downloads».
    #[must_use]
    pub fn from_home_name(name: &str) -> Option<Self> {
        let is_it = |folder: &Self| folder.home_name().eq_ignore_ascii_case(name);
        Self::ALL.into_iter().find(is_it)
    }

    /// Папка по русскому (или английскому) названию: «загрузки», «рабочий стол», «фото».
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        let mut lex = names_lexicon();
        let words: Vec<&str> = name.split_whitespace().collect();
        lex.best(&words).map(|m| m.value)
    }

    /// То же, но название это вся фраза: «видео», а не «видео с дачи».
    #[must_use]
    pub fn from_whole_name(name: &str) -> Option<Self> {
        let mut lex = names_lexicon();
        let words: Vec<&str> = name.split_whitespace().collect();
        lex.best(&words)
            .filter(|m| m.start == 0 && m.words_used == words.len())
            .map(|m| m.value)
    }
}

/// Запасной путь из окружения. `get` читает переменные (в тестах подменяется).
pub(crate) fn env_fallback(
    folder: KnownFolder,
    get: impl Fn(&str) -> Option<PathBuf>,
) -> Option<PathBuf> {
    if let Some(p) = get(folder.xdg_var()).filter(|p| p.is_absolute()) {
        return Some(p);
    }
    let home = get("HOME").or_else(|| get("USERPROFILE"))?;
    Some(home.join(folder.home_name()))
}

pub(crate) fn names_lexicon() -> Lexicon<KnownFolder> {
    let mut lex = Lexicon::new();
    lex.add_all(
        &["рабочий стол", "рабочего стола", "десктоп", "desktop"],
        KnownFolder::Desktop,
    );
    lex.add_all(
        &["документы", "документов", "мои документы", "documents"],
        KnownFolder::Documents,
    );
    lex.add_all(
        &[
            "загрузки",
            "загрузок",
            "скачанные",
            "скачанное",
            "downloads",
        ],
        KnownFolder::Downloads,
    );
    lex.add_all(
        &[
            "картинки",
            "картинок",
            "фото",
            "фотографии",
            "изображения",
            "pictures",
        ],
        KnownFolder::Pictures,
    );
    lex.add_all(&["музыка", "музыки", "music"], KnownFolder::Music);
    lex.add_all(&["видео", "видеозаписи", "videos"], KnownFolder::Videos);
    lex
}

/// Корни по умолчанию: все найденные известные папки (существующие).
#[must_use]
pub fn default_roots() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for f in KnownFolder::ALL {
        if let Some(p) = f.resolve().filter(|p| Path::new(p).is_dir())
            && !out.contains(&p)
        {
            out.push(p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pathutil::test_abs as abs;

    #[test]
    fn russian_names() {
        assert_eq!(
            KnownFolder::from_name("загрузки"),
            Some(KnownFolder::Downloads)
        );
        assert_eq!(
            KnownFolder::from_name("рабочий стол"),
            Some(KnownFolder::Desktop)
        );
        assert_eq!(
            KnownFolder::from_name("документы"),
            Some(KnownFolder::Documents)
        );
        assert_eq!(
            KnownFolder::from_name("картинки"),
            Some(KnownFolder::Pictures)
        );
        assert_eq!(KnownFolder::from_name("фото"), Some(KnownFolder::Pictures));
        assert_eq!(KnownFolder::from_name("видео"), Some(KnownFolder::Videos));
        assert_eq!(KnownFolder::from_name("музыка"), Some(KnownFolder::Music));
        assert_eq!(KnownFolder::from_name("банан"), None);
    }

    #[test]
    fn env_fallback_uses_xdg_then_home() {
        let get = |k: &str| match k {
            "XDG_DOWNLOAD_DIR" => Some(abs("/data/dl")),
            "HOME" => Some(abs("/home/u")),
            _ => None,
        };
        assert_eq!(
            env_fallback(KnownFolder::Downloads, get),
            Some(abs("/data/dl"))
        );
        assert_eq!(
            env_fallback(KnownFolder::Music, get),
            Some(abs("/home/u").join("Music"))
        );
        assert_eq!(env_fallback(KnownFolder::Music, |_| None), None);
    }
}
