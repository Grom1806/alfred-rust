//! Слова и сроки: отказы по-русски, имена для голоса и сравнения, путь, названный целиком.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use alfred_domain::{Day, Period};
use alfred_exec::HandsError;
use alfred_files::{FilesError, Kind, Refusal, TimeFilter};
use alfred_web::ForeignText;

use super::{FRESH_NAMES, NAME_CHARS};

/// Отказ защиты коротко и по-русски (без путей).
pub(super) const fn refusal_text(r: Refusal) -> &'static str {
    match r {
        Refusal::SystemPath => "это системный путь",
        Refusal::DriveRoot => "это корень диска",
        Refusal::OutsideRoots => "это вне ваших папок",
        Refusal::NotAbsolute => "нужен полный путь",
        Refusal::RootItself => "саму папку трогать нельзя",
        Refusal::Executable => "программы отсюда не запускаю",
    }
}

/// Ошибка файловой службы для хозяина: коротко, без путей и имён.
pub(super) fn map_err(e: &FilesError) -> HandsError {
    match e {
        FilesError::Refused(r) => HandsError::Refused(refusal_text(*r)),
        FilesError::NotFound => HandsError::NotFound,
        FilesError::InvalidName => HandsError::Failed("такое имя недопустимо"),
        FilesError::IntoItself => HandsError::Failed("папку нельзя положить внутрь себя"),
        FilesError::Io { kind, .. } => HandsError::Failed(match kind {
            ErrorKind::ResourceBusy => {
                "файл открыт в другой программе, сначала его надо закрыть там"
            }
            ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => {
                "Windows не разрешила: нет прав или внутри что-то открыто"
            }
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "на диске кончилось место",
            ErrorKind::InvalidFilename => "такое имя недопустимо",
            _ => "ошибка диска",
        }),
        FilesError::UndoImpossible(why) | FilesError::Rule(why) => HandsError::Failed(why),
        FilesError::NotRecyclable => HandsError::Refused(
            "не помещается в Корзину или её на этом диске нет, а насовсем я не удаляю",
        ),
        FilesError::MissedBin => {
            HandsError::Failed("Windows удалила его мимо Корзины, вернуть не смогу")
        }
        FilesError::Project => {
            HandsError::Refused("похоже на папку проекта, без файлов на местах он сломается")
        }
        FilesError::Ambiguous(n) => HandsError::Ambiguous(*n),
        FilesError::Unsupported => HandsError::Unavailable,
        FilesError::Cache => HandsError::Failed("индекс файлов повреждён"),
    }
}

/// Папка и новое имя копии: «Архив/смета 2.xlsx», «смета 2.xlsx». Имя узнаётся по виду файла, а вид
/// копии остаётся видом `src`. `None`: названа только папка, как бы она ни звалась.
pub(super) fn copy_name<'a>(src: &Path, dest: &'a str) -> Option<(&'a str, String)> {
    let dest = dest.trim();
    let (folder, name) = dest.rsplit_once(['/', '\\']).unwrap_or(("", dest));
    let (stem, said) = name.trim().rsplit_once('.')?;
    let ext = src.extension()?.to_str()?;
    let kind = |ext: &str| Kind::from_ext(&ext.to_lowercase());
    let same =
        ext.eq_ignore_ascii_case(said) || kind(said) != Kind::Other && kind(said) == kind(ext);
    (src.is_file() && same && !stem.is_empty()).then(|| (folder.trim(), format!("{stem}.{ext}")))
}

/// Новое имя файла `src`, которое не теряет его вида: «отчёт в итог», «скан в Rechnung 24.12.2026». Точка
/// в имени ещё не вид: видом считается то же окончание или другое известное, а у файла неизвестного
/// вида любое похожее («config.old»).
pub(super) fn with_kind(src: &Path, name: &str) -> String {
    let kind = |ext: &str| Kind::from_ext(&ext.to_lowercase());
    let said = name.rsplit_once('.').map_or("", |(_, said)| said);
    let like_one = (1..=5).contains(&said.len())
        && said.bytes().all(|b| b.is_ascii_alphanumeric())
        && said.bytes().any(|b| b.is_ascii_alphabetic());
    match src.extension().and_then(|e| e.to_str()) {
        Some(ext)
            if src.is_file()
                && !ext.eq_ignore_ascii_case(said)
                && kind(said) == Kind::Other
                && !(like_one && kind(ext) == Kind::Other) =>
        {
            format!("{name}.{ext}")
        }
        _ => name.to_owned(),
    }
}

/// Папка не названа: речь об открытой в Проводнике.
pub(super) fn is_here(folder: &str) -> bool {
    folder.is_empty() || folder.eq_ignore_ascii_case("here")
}

/// Срок хозяина для файловой службы.
pub(super) fn during(period: Period) -> TimeFilter {
    let date = |d: Day| (d.year, d.month, d.day);
    match period {
        Period::Today => TimeFilter::Today,
        Period::Yesterday => TimeFilter::Yesterday,
        Period::LastDays(n) => TimeFilter::LastDays(n.into()),
        Period::Ever => TimeFilter::Any,
        Period::Between(from, to) => TimeFilter::between(date(from), date(to)),
    }
}

/// Первые имена для голоса: «билет.pdf, кот.png и другие». Длинное имя обрезается.
pub(super) fn spoken_names(names: &[String]) -> ForeignText {
    let short = |n: &String| {
        // Ярлык хозяин видит без расширения.
        let n = n.strip_suffix(".lnk").unwrap_or(n);
        let mut cut: String = n.chars().take(NAME_CHARS).collect();
        if cut.len() < n.len() {
            cut.push('…');
        }
        cut
    };
    let first: Vec<String> = names.iter().take(FRESH_NAMES).map(short).collect();
    if first.is_empty() {
        return ForeignText::default();
    }
    let more = if names.len() > FRESH_NAMES {
        " и другие"
    } else {
        ""
    };
    ForeignText::new(format!("{}{more}.", first.join(", ")))
}

/// То же о папке, в которой лежит всё сразу: прозвучат только последние, и об этом сказано.
pub(super) fn spoken_latest(names: &[String]) -> ForeignText {
    let first = spoken_names(&names[..names.len().min(FRESH_NAMES)]);
    if names.len() <= FRESH_NAMES {
        return first;
    }
    ForeignText::new(format!("Последние: {}", first.expose()))
}

/// Имя для сравнения: без регистра, «ё» и лишних пробелов.
pub(super) fn plain(s: &str) -> String {
    let words: Vec<&str> = s.split_whitespace().collect();
    words.join(" ").to_lowercase().replace('ё', "е")
}

/// Полный путь, названный целиком: «C:\Users\…\план.txt», можно в кавычках. Сетевые пути
/// (`\\сервер\…`) сюда не проходят: одно обращение к ним отдаёт чужому серверу вход хозяина.
pub(super) fn full_path(query: &str) -> Option<PathBuf> {
    let text = query
        .trim()
        .trim_matches(|c| matches!(c, '"' | '«' | '»' | '\''));
    let slash = |c: char| matches!(c, '/' | '\\');
    if text.chars().take(2).filter(|c| slash(*c)).count() == 2 {
        return None;
    }
    let path = Path::new(text);
    path.is_absolute().then(|| path.to_path_buf())
}

/// Одно ли это место, как бы путь ни был записан.
pub(super) fn same_place(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}
