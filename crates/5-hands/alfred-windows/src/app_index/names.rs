//! Фильтры и алиасы названий программ: служебные ярлыки, слова производителя, произношение.

use alfred_fuzzy::Lexicon;

use super::{AppEntry, Launch};

/// Слова производителя: «Microsoft Word» должен находиться и как «Word».
pub(super) const VENDOR_WORDS: &[&str] = &[
    "microsoft",
    "google",
    "adobe",
    "jetbrains",
    "nvidia",
    "intel",
    "amd",
    "oracle",
    "apple",
    "mozilla",
    "autodesk",
    "corel",
    "valve",
    "epic",
    "blizzard",
    "ubisoft",
    "electronic",
    "arts",
    "yandex",
    "яндекс",
];
/// Общие слова, которые хозяин не произносит: «OBS Studio» → «обс».
pub(super) const GENERIC_WORDS: &[&str] = &[
    "studio",
    "desktop",
    "app",
    "for",
    "windows",
    "the",
    "launcher",
    "client",
    "classic",
    "community",
    "edition",
    "free",
];
/// Слова в названии ярлыка, по которым его отбрасывают (служебные, не сама программа).
pub(super) const NOISE_WORDS: &[&str] = &[
    "uninstall",
    "uninstaller",
    "help",
    "readme",
    "website",
    "справка",
    "сайт",
    "веб-сайт",
    "удалить",
    "удаление",
    "деинсталлировать",
    "documentation",
    "документация",
    "manual",
    "руководство",
    "license",
    "лицензия",
];

// ---------------------------------------------------------------- фильтры и алиасы

/// Служебный ярлык (удаление, справка, сайт), который не надо запускать по просьбе хозяина.
#[must_use]
pub fn is_noise(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .any(|w| NOISE_WORDS.contains(&w))
        || lower.contains("uninstall")
        || lower.contains("read me")
        || lower.contains("web site")
        || lower.contains("release notes")
}

/// Название без слов производителя («Microsoft Word» → «Word»).
#[must_use]
pub fn strip_vendor(name: &str) -> String {
    join_words(name, |w| VENDOR_WORDS.contains(&w))
}

/// Название без производителя, общих слов и версий («Adobe Photoshop 2026» → «Photoshop»).
pub(crate) fn strip_all(name: &str) -> String {
    join_words(name, |w| {
        VENDOR_WORDS.contains(&w)
            || GENERIC_WORDS.contains(&w)
            // «2026», «(64bit)».
            || w.trim_start_matches('(')
                .starts_with(|c: char| c.is_ascii_digit())
    })
}

pub(crate) fn join_words(name: &str, drop: impl Fn(&str) -> bool) -> String {
    let mut out = String::with_capacity(name.len());
    for w in name.split_whitespace() {
        if drop(&w.to_lowercase()) {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    out
}

/// Слова для программ, которые вслух называют иначе, чем они подписаны: основа названия (строчные
/// буквы, цифры и «+») и как её зовут. Звучание слух угадывает сам («клод» и Claude), здесь только
/// прозвища, русские имена и то, что читают по частям.
pub(super) const SPOKEN: &[(&str, &[&str])] = &[
    ("rustyfiles", &["растифайлс", "расти файлс", "растифайлз"]),
    ("discord", &["дс"]),
    ("steam", &["стим"]),
    ("teams", &["тимс", "тимз"]),
    ("obs", &["обс студио"]),
    ("premierepro", &["премьер", "премьер про"]),
    ("aftereffects", &["афтер эффектс", "афтер"]),
    ("claude", &["клод десктоп"]),
    ("chatgpt", &["гпт", "джипити"]),
    ("davinciresolve", &["давинчи", "да винчи", "давинчи резолв"]),
    ("powerpoint", &["павер поинт", "повер поинт", "пауэр поинт"]),
    ("onenote", &["ван ноут"]),
    ("notepad++", &["нотпад плюс плюс", "нотпад плюс"]),
    ("qbittorrent", &["торрент", "битторрент"]),
    ("visualstudiocode", &["вс код", "вэ эс код"]),
    (
        "vmwareworkstationpro",
        &[
            "виртуальная машина",
            "виртуальную машину",
            "виртуалка",
            "вмваре",
            "ви эм варе",
        ],
    ),
    ("фотографии", &["фотки", "галерея", "photos"]),
    ("photos", &["фотки", "галерея", "фотографии"]),
    ("fotos", &["фотки", "галерея", "фотографии"]),
    ("звукозапись", &["диктофон"]),
    ("voicerecorder", &["диктофон"]),
    ("soundrecorder", &["диктофон"]),
    ("audiorekorder", &["диктофон"]),
];

/// Алиасы записи: полное имя, без производителя, без производителя/общих слов/версий и
/// произношение из [`SPOKEN`].
pub(crate) fn aliases(name: &str) -> Vec<String> {
    let mut v = vec![name.to_owned()];
    for a in [strip_vendor(name), strip_all(name)] {
        if !a.is_empty() && !v.contains(&a) {
            v.push(a);
        }
    }
    let stem = |name: &str| -> String {
        name.chars()
            .filter(|c| c.is_alphanumeric() || *c == '+')
            .flat_map(char::to_lowercase)
            .collect()
    };
    let (whole, short) = (stem(name), stem(&strip_all(name)));
    if let Some((_, words)) = SPOKEN.iter().find(|(s, _)| *s == whole || *s == short) {
        v.extend(words.iter().map(|w| (*w).to_owned()));
    }
    v
}

pub(super) fn build_lexicon(entries: &[AppEntry]) -> Lexicon<usize> {
    let mut lex = Lexicon::new();
    for (i, e) in entries.iter().enumerate().filter(|(_, e)| !e.is_tool()) {
        let list = aliases(&e.name);
        let refs: Vec<&str> = list.iter().map(String::as_str).collect();
        lex.add_all(&refs, i);
    }
    lex
}

pub(super) fn sort_dedupe(mut entries: Vec<AppEntry>) -> Vec<AppEntry> {
    // При равных именах ярлык сильнее записи Магазина, а та сильнее программы без ярлыка:
    // стабильная сортировка + dedup.
    let rank = |e: &AppEntry| match e.launch {
        Launch::Shortcut(_) => 0,
        Launch::Aumid(_) => 1,
        Launch::Program(_) => 2,
    };
    entries.sort_by_cached_key(|e| (e.name.to_lowercase(), rank(e)));
    entries.dedup_by(|b, a| a.name.to_lowercase() == b.name.to_lowercase());
    entries
}
