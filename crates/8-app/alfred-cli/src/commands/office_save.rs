//! Файл после правки: «… и сохрани PDF на рабочий стол», «… и сохрани копию в папку Отчёты».

use std::borrow::Cow;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use alfred_files::KnownFolder;

/// Почему не сохранено, когда правка вышла не вся.
pub(crate) const NOT_WHOLE: &str = "сначала нужна вся правка";
/// Хозяин просил PDF, а мозг макета о нём забыл.
pub(crate) const FORGOTTEN: &str = "эту часть я пропустил, повторите её";
const NO_FOLDER: &str = "не нашёл такую папку";

/// Хозяин отвечает на это папкой, в которой лежит нужная: «та, что в документах».
const SEVERAL: &str = "таких папок несколько. Скажите, в какой папке лежит нужная";
/// На сколько папок вглубь ищется названная и сколько папок для этого читается.
const DEEP: usize = 4;
const READ: usize = 5000;
const SEARCH: Duration = Duration::from_secs(2);

/// Просьба сохранить, у которой имя и папка уже названы: `write_file имя > папка | [open]`.
#[cfg(all(windows, feature = "brain"))]
pub(crate) fn asked(name: &str, folder: &str) -> alfred_office::SaveRequest {
    use alfred_office::{SaveAs, SaveRequest};

    let pdf = name.to_lowercase().ends_with(".pdf");
    let named = |s: &str| Some(s.trim().to_owned()).filter(|s| !s.is_empty());
    SaveRequest {
        kind: if pdf { SaveAs::Pdf } else { SaveAs::Copy },
        pdf_too: false,
        file: named(name),
        folder: named(folder),
        title: None,
    }
}

/// Просьба о PDF, который лёг бы рядом с копией. `topic`: слова просьбы, мозг макета мог его забыть.
#[cfg(all(windows, feature = "brain"))]
pub(crate) fn pdf_beside(
    ask: &alfred_office::SaveRequest,
    topic: &str,
) -> Option<alfred_office::SaveRequest> {
    use alfred_office::{SaveAs, SaveRequest, wants_pdf_too};

    (ask.kind == SaveAs::Copy && (ask.pdf_too || wants_pdf_too(topic))).then(|| SaveRequest {
        kind: SaveAs::Pdf,
        pdf_too: false,
        ..ask.clone()
    })
}

/// Куда файл лёг, вслух. Занятое имя не затирается, и хозяин об этом слышит.
pub(crate) fn placed(said: &str, numbered: bool) -> String {
    if numbered {
        format!("{said}, такое имя там уже было, добавил цифру")
    } else {
        said.to_owned()
    }
}

/// Куда положить файл и как это назвать; `named`: папка, которую назвал хозяин. Папки только
/// известные или лежащие в них, и имя должно совпасть целиком: новая не заводится, похожая и чужой
/// путь не годятся. `known` отдаёт путь известной папки.
pub(crate) fn folder(
    named: Option<&str>,
    known: &dyn Fn(KnownFolder) -> Option<PathBuf>,
) -> Result<(PathBuf, Cow<'static, str>), &'static str> {
    const PLACES: [(KnownFolder, &str, &str); 3] = [
        (KnownFolder::Desktop, "desktop", "на рабочий стол"),
        (KnownFolder::Documents, "documents", "в документы"),
        (KnownFolder::Downloads, "downloads", "в загрузки"),
    ];
    let place = |name: &str| {
        let own = KnownFolder::from_whole_name(name);
        PLACES
            .iter()
            .find(|(place, code, _)| name.eq_ignore_ascii_case(code) || own == Some(*place))
    };
    // «documents/Отчёты», «Школа/География» или просто «Отчёты».
    let mut parts: Vec<&str> = named
        .unwrap_or("desktop")
        .split(['/', '\\'])
        .map(str::trim)
        .collect();
    let within = parts.first().and_then(|first| place(first));
    if let Some((place, _, said)) = within {
        parts.remove(0);
        if parts.is_empty() {
            let path = known(*place).ok_or("не нашёл папку для файла")?;
            return Ok((path, Cow::Borrowed(said)));
        }
    }
    let roots = PLACES
        .iter()
        .filter(|(place, ..)| within.is_none_or(|within| within.0 == *place))
        .filter_map(|(place, ..)| known(*place))
        .collect();
    let parts: Vec<String> = parts.iter().map(|part| part.to_lowercase()).collect();
    let mut found = search(roots, &parts);
    // «Документы/Отчёты» это папка прямо там, даже если глубже есть ещё одна.
    if within.is_some()
        && let Some(at) = found.iter().position(|(_, depth)| *depth == parts.len())
    {
        found = vec![found.swap_remove(at)];
    }
    match (found.pop(), found.pop()) {
        (Some((one, _)), None) => {
            let name = one.file_name().unwrap_or_default().to_string_lossy();
            let said = format!("в папку «{name}»");
            Ok((one, Cow::Owned(said)))
        }
        (Some(_), Some(_)) => Err(SEVERAL),
        _ => Err(NO_FOLDER),
    }
}

/// Папки, чей путь кончается на `parts`, и их глубина. По уровням: ближние видны раньше предела.
/// Ссылки на папки не раскрываются: `file_type` у них не папка.
fn search(roots: Vec<PathBuf>, parts: &[String]) -> Vec<(PathBuf, usize)> {
    let started = Instant::now();
    let mut found = Vec::new();
    let mut queue: VecDeque<(PathBuf, Vec<String>)> =
        roots.into_iter().map(|root| (root, Vec::new())).collect();
    for _ in 0..READ {
        let Some((dir, trail)) = queue.pop_front() else {
            break;
        };
        if started.elapsed() > SEARCH {
            break;
        }
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if name.starts_with('.') || !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let mut trail = trail.clone();
            trail.push(name);
            if trail.ends_with(parts) {
                found.push((entry.path(), trail.len()));
            }
            if trail.len() < DEEP {
                queue.push_back((entry.path(), trail));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_goes_only_to_a_folder_the_owner_really_has() {
        let root = std::env::temp_dir().join(format!("alfred-save-{}", std::process::id()));
        for dir in [
            "Desktop/Общее",
            "Documents/Отчёты",
            "Documents/Общее",
            "Documents/Школа/География",
            "Documents/Школа/Отчёты 2025",
            "Documents/Школа/Общее",
            "Downloads",
        ] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        let known = |place| {
            Some(root.join(match place {
                KnownFolder::Desktop => "Desktop",
                KnownFolder::Documents => "Documents",
                _ => "Downloads",
            }))
        };
        let at = |name| folder(name, &known).map(|(path, _)| path);
        assert_eq!(at(None).unwrap(), root.join("Desktop"));
        assert_eq!(at(Some("загрузки")).unwrap(), root.join("Downloads"));
        assert_eq!(at(Some("отчёты")).unwrap(), root.join("Documents/Отчёты"));
        let common = at(Some("documents/Общее"));
        assert_eq!(common.unwrap(), root.join("Documents/Общее"));
        let deep = root.join("Documents/Школа/География");
        assert_eq!(at(Some("география")).unwrap(), deep);
        let said = folder(Some("география"), &known).unwrap().1;
        assert_eq!(said, "в папку «География»");
        assert_eq!(
            at(Some("Школа/Общее")).unwrap(),
            root.join("Documents/Школа/Общее")
        );
        assert_eq!(at(Some("Общее")).unwrap_err(), SEVERAL);
        for bad in [
            "Географ",
            "",
            "Архив",
            "..",
            "documents/..",
            "C:/Windows",
            "/etc",
            "documents/a/b",
        ] {
            assert!(at(Some(bad)).is_err(), "{bad}");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}
