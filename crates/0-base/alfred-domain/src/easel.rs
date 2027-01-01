//! Программы, в которых рисуют.

/// Слова из имени программы целиком: `libreoffice-draw`, `corel-photo-paint`.
const WORDS: [&str; 13] = [
    "affinity",
    "aseprite",
    "canva",
    "corel",
    "draw",
    "figma",
    "gimp",
    "illustrator",
    "inkscape",
    "krita",
    "libresprite",
    "paint",
    "sketchbook",
];
/// Имена, написанные слитно.
const PIECES: [&str; 7] = [
    "coreldr",
    "clipstudio",
    "drawio",
    "mspaint",
    "paint3d",
    "paintdotnet",
    "photoshop",
];

/// Рисуют ли в этой программе: «нарисуй …» перед её окном это про её лист, а не про отдельную
/// картинку. Имя программы или файла.
#[must_use]
pub fn is_easel(name: &str) -> bool {
    let low = name.trim().to_lowercase();
    let file = low.rsplit(['\\', '/']).next().unwrap_or_default();
    let stem = file.strip_suffix(".exe").unwrap_or(file);
    PIECES.iter().any(|p| stem.contains(p))
        || stem
            .split(|c: char| !c.is_alphabetic())
            .any(|w| WORDS.contains(&w))
}

#[cfg(test)]
mod tests {
    use super::is_easel;

    #[test]
    fn drawing_programs_are_known_by_id_and_file() {
        for name in [
            "libreoffice-draw",
            "paint",
            "mspaint.exe",
            "krita",
            "gimp-3.0.exe",
            "Adobe Photoshop 2026",
            "coreldraw",
            "affinity-designer-2",
            "draw.io",
            "aseprite.exe",
        ] {
            assert!(is_easel(name), "{name}");
        }
        for name in [
            "libreoffice-writer",
            "winword",
            "google-chrome",
            "withdrawal",
            "notepad",
            "paintball-manager",
            "",
        ] {
            assert!(!is_easel(name), "{name}");
        }
    }
}
