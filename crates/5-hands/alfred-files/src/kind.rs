//! Класс файла по расширению.

use serde::{Deserialize, Serialize};

/// Класс файла.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    /// Текстовые документы.
    Doc,
    /// Таблицы.
    Sheet,
    /// PDF.
    Pdf,
    /// Презентации.
    Slides,
    /// Картинки.
    Image,
    /// Видео.
    Video,
    /// Звук.
    Audio,
    /// Архивы.
    Archive,
    /// Исходный код.
    Code,
    /// Программы и установщики.
    Exe,
    /// Папка.
    Folder,
    /// Всё остальное.
    Other,
}

impl Kind {
    /// Класс по расширению (без точки, любой регистр).
    #[must_use]
    pub fn from_ext(ext: &str) -> Self {
        let mut buf = [0u8; 8];
        let b = ext.as_bytes();
        if b.is_empty() || b.len() > buf.len() {
            return Self::Other;
        }
        for (d, s) in buf.iter_mut().zip(b) {
            *d = s.to_ascii_lowercase();
        }
        match &buf[..b.len()] {
            b"doc" | b"docx" | b"odt" | b"rtf" | b"txt" | b"md" | b"pages" => Self::Doc,
            b"xls" | b"xlsx" | b"ods" | b"csv" | b"numbers" => Self::Sheet,
            b"pdf" => Self::Pdf,
            b"ppt" | b"pptx" | b"odp" | b"key" => Self::Slides,
            b"png" | b"jpg" | b"jpeg" | b"gif" | b"bmp" | b"webp" | b"heic" | b"svg" | b"tif"
            | b"tiff" => Self::Image,
            b"mp4" | b"mkv" | b"avi" | b"mov" | b"wmv" | b"webm" | b"flv" => Self::Video,
            b"mp3" | b"wav" | b"flac" | b"ogg" | b"m4a" | b"aac" | b"opus" => Self::Audio,
            b"zip" | b"rar" | b"7z" | b"tar" | b"gz" | b"xz" | b"bz2" => Self::Archive,
            b"rs" | b"py" | b"js" | b"ts" | b"c" | b"cpp" | b"h" | b"java" | b"go" | b"cs"
            | b"html" | b"css" | b"json" | b"toml" | b"yaml" | b"yml" | b"sh" | b"ps1" => {
                Self::Code
            }
            b"exe" | b"msi" | b"bat" | b"cmd" | b"lnk" | b"appx" => Self::Exe,
            _ => Self::Other,
        }
    }

    /// Обычная программа или установщик: их скачивают, чтобы запустить. Скрипты и ярлыки сюда не
    /// входят: что они сделают, по имени не видно.
    #[must_use]
    pub fn is_program_ext(ext: &str) -> bool {
        ["exe", "msi", "msix", "msixbundle", "appx", "appxbundle"]
            .iter()
            .any(|e| ext.eq_ignore_ascii_case(e))
    }

    /// Расширение запускает код само, когда его «открывают» (`ShellExecute`): программы, скрипты
    /// Windows, ярлыки, установщики, ссылки. Архивы, html и обычные файлы кода открываются.
    #[must_use]
    pub fn is_runnable_ext(ext: &str) -> bool {
        const RUNNABLE: &[&str] = &[
            "exe",
            "com",
            "scr",
            "pif",
            "msi",
            "msp",
            "msix",
            "msixbundle",
            "appx",
            "appxbundle",
            "appinstaller",
            "bat",
            "cmd",
            "ps1",
            "psm1",
            "psd1",
            "ps1xml",
            "vbs",
            "vbe",
            "js",
            "jse",
            "wsf",
            "wsh",
            "hta",
            "py",
            "pyw",
            "pyz",
            "jar",
            "reg",
            "cpl",
            "msc",
            "lnk",
            "url",
            "inf",
            "gadget",
            "application",
            "settingcontent-ms",
            "sh",
            "scf",
            "library-ms",
            "searchconnector-ms",
        ];
        let ext = ext.trim().to_ascii_lowercase();
        RUNNABLE.contains(&ext.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes() {
        assert_eq!(Kind::from_ext("PDF"), Kind::Pdf);
        assert_eq!(Kind::from_ext("docx"), Kind::Doc);
        assert_eq!(Kind::from_ext("xlsx"), Kind::Sheet);
        assert_eq!(Kind::from_ext("JPeG"), Kind::Image);
        assert_eq!(Kind::from_ext("verylongext"), Kind::Other);
        assert_eq!(Kind::from_ext(""), Kind::Other);
    }

    #[test]
    fn scripts_and_programs_are_runnable_the_rest_opens() {
        for e in [
            "exe",
            "EXE",
            "js",
            "vbs",
            "wsf",
            "hta",
            "scr",
            "com",
            "pif",
            "jar",
            "reg",
            "cpl",
            "msc",
            "url",
            "py",
            "ps1",
            "bat",
            "cmd",
            "lnk",
            "msi",
            "application",
            "settingcontent-ms",
        ] {
            assert!(Kind::is_runnable_ext(e), "{e}");
        }
        for e in [
            "pdf", "docx", "txt", "zip", "html", "rs", "json", "iso", "png", "",
        ] {
            assert!(!Kind::is_runnable_ext(e), "{e}");
        }
    }
}
