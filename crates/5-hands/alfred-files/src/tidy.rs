//! Раскладка файлов папки по видам: «картинки», «документы» и так далее.
//!
//! Берётся только верхний уровень папки. Подпапки, ярлыки, ссылки, скрытое и файлы без понятного
//! вида остаются на месте. Недокачанное и занятое другой программой пропускается и считается.
//! Перенос и защита те же, что у обычного переноса файла, поэтому занятое имя получает «(2)».

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::FilesError;
use crate::kind::Kind;
use crate::ops::{FileOps, Undo};
use crate::pathutil::fs_path;
use crate::safety::{Role, Scope};
use crate::shell::Shell;
use alfred_fuzzy::same_word;

/// Папка назначения и виды файлов, которые в неё идут.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    folder: String,
    kinds: &'static [Kind],
}

/// Чем кончилась раскладка.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sorted {
    /// Сколько файлов перенесено.
    pub moved: usize,
    /// По скольким папкам.
    pub folders: usize,
    /// Сколько подходящих файлов пропущено: не докачаны, заняты или не поддались переносу.
    pub skipped: usize,
    /// Остановлено хозяином на полпути; перенесённое лежит в записи отмены.
    pub stopped: bool,
    /// Одна запись отмены на всё.
    pub undo: Undo,
}

/// Всё, что зовут документом.
pub(crate) const DOCS: &[Kind] = &[Kind::Doc, Kind::Sheet, Kind::Pdf, Kind::Slides];

/// Слова, которыми называют вид файлов. Падеж и число узнаёт [`same_word`], а «видеокарта», «фотокнига» и
/// «tabletten» начинаются так же, но это имена, а не виды.
const NAMES: &[(&[&str], &[Kind])] = &[
    (
        &[
            "картинка",
            "картинок",
            "фото",
            "фотография",
            "фотка",
            "изображение",
            "picture",
            "photo",
            "image",
        ],
        &[Kind::Image],
    ),
    (&["документ", "document"], DOCS),
    (
        &[
            "видео",
            "видеофайл",
            "видеозапись",
            "видеоролик",
            "ролик",
            "фильм",
            "video",
        ],
        &[Kind::Video],
    ),
    (
        &[
            "аудио",
            "аудиофайл",
            "аудиозапись",
            "звук",
            "звуковой",
            "музыка",
            "музыкальный",
            "нашид",
            "audio",
            "music",
            "sound",
        ],
        &[Kind::Audio],
    ),
    (&["архив", "archive", "zip"], &[Kind::Archive]),
    (
        &[
            "таблица",
            "эксель",
            "sheet",
            "spreadsheet",
            "table",
            "excel",
        ],
        &[Kind::Sheet],
    ),
    (
        &["презентация", "слайд", "presentation", "slide"],
        &[Kind::Slides],
    ),
    (&["pdf", "пдф"], &[Kind::Pdf]),
    (
        &["текст", "текстовый", "text", "word", "ворд", "вордовский"],
        &[Kind::Doc],
    ),
    (
        &["программа", "установщик", "program", "installer"],
        &[Kind::Exe],
    ),
    (&["код", "скрипт", "code", "script"], &[Kind::Code]),
];

/// Папки, когда хозяин виды не назвал. Программ и кода здесь нет: рядом с ними лежат файлы,
/// без которых они не работают.
const USUAL: [&str; 5] = ["Картинки", "Документы", "Видео", "Аудио", "Архивы"];

/// Недокачанные и временные файлы.
const UNFINISHED: &[&str] = &[
    "crdownload",
    "part",
    "partial",
    "tmp",
    "download",
    "opdownload",
    "aria2",
    "!ut",
    "!qb",
];

/// Файл ещё качается или пишется. Имя в любом регистре.
#[must_use]
pub fn unfinished(name: &str) -> bool {
    let end = name.rsplit_once('.').map(|(_, e)| e.to_lowercase());
    end.is_some_and(|e| UNFINISHED.contains(&&*e))
}

/// Имена, под которыми лежит недокачанное этого файла («фильм.mkv.part»).
pub fn unfinished_names(name: &str) -> impl Iterator<Item = String> {
    UNFINISHED.iter().map(move |e| format!("{name}.{e}"))
}

/// То, по чему видно папку с проектом: её файлы нужны ей на своих местах.
const PROJECT: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    ".idea",
    ".vscode",
    "node_modules",
    "package.json",
    "cargo.toml",
    "pyproject.toml",
    "setup.py",
    "requirements.txt",
    "manage.py",
    "go.mod",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "composer.json",
    "gemfile",
    "pubspec.yaml",
    "cmakelists.txt",
    "makefile",
    "dockerfile",
    "docker-compose.yml",
    "project.godot",
];
const PROJECT_EXT: &[&str] = &[
    "sln",
    "slnx",
    "csproj",
    "vcxproj",
    "xcodeproj",
    "uproject",
    "code-workspace",
    "prproj",
    "aep",
];

/// Вид, названный целиком: «картинки», «все документы», «текстовые файлы». С условием («картинки
/// с котами», «не картинки») не вид: условия выполнить нечем, а переехало бы всё.
fn group(name: &str) -> Option<Group> {
    let low = name.to_lowercase();
    let words: Vec<&str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !matches!(*w, "" | "все" | "всё" | "all" | "the"))
        .collect();
    let ([word] | [word, "файлы" | "files"] | ["файлы" | "files", word]) = words[..]
    else {
        return None;
    };
    let (_, kinds) = NAMES
        .iter()
        .find(|(names, _)| names.iter().any(|n| same_word(word, n)))?;
    let name = words.join(" ");
    let mut rest = name.chars();
    let folder = rest.next()?.to_uppercase().chain(rest).collect();
    Some(Group { folder, kinds })
}

/// Виды по одному названию: «картинки», «все документы».
pub(crate) fn kinds_named(name: &str) -> Option<&'static [Kind]> {
    group(name).map(|g| g.kinds)
}

/// Просьба разложить всё: то же, что не назвать видов.
const ALL: &[&str] = &[
    "",
    "файлы",
    "все файлы",
    "всё",
    "все",
    "files",
    "all files",
    "all",
];

/// Виды словами хозяина: «картинки, документы». Пусто или «все файлы» - обычный набор. `None`: среди слов есть
/// непонятное, раскладывать по догадке нельзя.
#[must_use]
pub fn groups(said: &str) -> Option<Vec<Group>> {
    if ALL.contains(&said.trim().to_lowercase().as_str()) {
        return Some(USUAL.iter().filter_map(|n| group(n)).collect());
    }
    let said: Option<Vec<Group>> = said
        .replace(" и ", ",")
        .replace(" and ", ",")
        .split([',', ';'])
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .map(group)
        .collect();
    said.filter(|groups| !groups.is_empty())
}

/// Лежит ли прямо в папке то, по чему видно проект.
fn is_project(dir: &Path) -> Result<bool, FilesError> {
    for e in fs::read_dir(fs_path(dir)).map_err(FilesError::io("read_dir"))? {
        let name = e
            .map_err(FilesError::io("read_dir"))?
            .file_name()
            .to_string_lossy()
            .to_lowercase();
        let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
        if PROJECT.contains(&name.as_str()) || PROJECT_EXT.contains(&ext) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Папка для вида: из подходящих самая узкая («таблицы» раньше «документов»).
fn home_of(kind: Kind, groups: &[Group]) -> Option<usize> {
    (0..groups.len())
        .filter(|i| groups[*i].kinds.contains(&kind))
        .min_by_key(|i| groups[*i].kinds.len())
}

#[cfg(windows)]
pub(crate) fn hidden(_name: &str, meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    /// `FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM`.
    const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;
    meta.file_attributes() & HIDDEN_OR_SYSTEM != 0
}

#[cfg(not(windows))]
pub(crate) fn hidden(name: &str, _meta: &fs::Metadata) -> bool {
    name.starts_with('.')
}

/// Держит ли файл открытым другая программа. Содержимое не читается: просим только право
/// переноса и ни с кем его не делим, при чужом открытом файле Windows отказывает.
#[cfg(windows)]
pub(crate) fn busy(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt as _;
    /// Право `DELETE`: оно и нужно для переноса.
    const DELETE: u32 = 0x0001_0000;
    fs::OpenOptions::new()
        .access_mode(DELETE)
        .share_mode(0)
        .open(fs_path(path))
        .is_err()
}

/// Вне Windows открытый файл переносу не мешает.
#[cfg(not(windows))]
pub(crate) const fn busy(_path: &Path) -> bool {
    false
}

/// Что лежит в папке: файлы с понятным местом и сколько недокачанных.
struct Seen {
    files: Vec<(PathBuf, usize, u64)>,
    unfinished: usize,
}

fn look(dir: &Path, groups: &[Group]) -> Result<Seen, FilesError> {
    let mut seen = Seen {
        files: Vec::new(),
        unfinished: 0,
    };
    for e in fs::read_dir(fs_path(dir)).map_err(FilesError::io("read_dir"))? {
        let e = e.map_err(FilesError::io("read_dir"))?;
        let path = dir.join(e.file_name());
        let Ok(meta) = fs::symlink_metadata(fs_path(&path)) else {
            continue;
        };
        let name = e.file_name().to_string_lossy().to_lowercase();
        // «~$отчёт.docx» это отметка Office об открытом документе, а не документ.
        if !meta.is_file() || name.starts_with("~$") || hidden(&name, &meta) {
            continue;
        }
        let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
        if unfinished(&name) {
            seen.unfinished += 1;
            continue;
        }
        // Ярлыки не трогаем; `.key` бывает и презентацией, и ключом доступа.
        if matches!(ext, "lnk" | "url" | "key") {
            continue;
        }
        if let Some(home) = home_of(Kind::from_ext(ext), groups) {
            seen.files.push((path, home, meta.len()));
        }
    }
    seen.files.sort();
    Ok(seen)
}

impl<S: Shell> FileOps<S> {
    /// Разложить файлы верхнего уровня `dir` по подпапкам `groups`. Подпапка создаётся, только
    /// когда в неё есть что положить; готовая используется. `stop` спрашивается перед каждым
    /// файлом. Папка проекта и всё внутри неё не раскладываются.
    pub fn sort_by_kind(
        &self,
        dir: &Path,
        groups: &[Group],
        scope: Scope,
        stop: &dyn Fn() -> bool,
    ) -> Result<Sorted, FilesError> {
        let dir = self.free_dir(dir, scope)?;
        let seen = look(&dir, groups)?;
        let mut homes: Vec<Option<PathBuf>> = vec![None; groups.len()];
        let mut used = vec![false; groups.len()];
        let (mut steps, mut moved, mut skipped) = (Vec::new(), 0, seen.unfinished);
        let mut stopped = false;
        for (path, home, len) in seen.files {
            if stop() {
                stopped = true;
                break;
            }
            // Firefox держит пустой файл с готовым именем, пока качает рядом.
            if (len == 0 && seen.unfinished > 0) || busy(&path) {
                skipped += 1;
                continue;
            }
            let to = if let Some(to) = &homes[home] {
                to.clone()
            } else {
                let Ok((to, new)) = self.subdir(&dir, &groups[home].folder, scope) else {
                    skipped += 1;
                    continue;
                };
                if new {
                    steps.push(Undo::CreatedDir { path: to.clone() });
                }
                homes[home] = Some(to.clone());
                to
            };
            // Сбой на одном файле не бросает остальные и не теряет запись о перенесённых.
            match self.move_to(&path, &to, scope) {
                Ok(done) => {
                    steps.push(done.undo);
                    used[home] = true;
                    moved += 1;
                }
                Err(_) => skipped += 1,
            }
        }
        let undo = if steps.is_empty() {
            Undo::Nothing
        } else {
            Undo::Sorted { dir, steps }
        };
        Ok(Sorted {
            moved,
            folders: used.iter().filter(|u| **u).count(),
            skipped,
            stopped,
            undo,
        })
    }

    /// Папка, файлы которой можно раскладывать: не проект и не внутри проекта.
    pub(crate) fn free_dir(&self, dir: &Path, scope: Scope) -> Result<PathBuf, FilesError> {
        let dir = self.dest_dir(dir, scope)?;
        // Сама известная папка проверяется, только когда раскладывают её: случайный файл проекта
        // на рабочем столе не делает проектом всё под ним.
        for place in dir
            .ancestors()
            .take_while(|p| *p == dir || self.below_root(p))
        {
            if is_project(place)? {
                return Err(FilesError::Project);
            }
        }
        Ok(dir)
    }

    /// Внутри папок хозяина, но не сама такая папка.
    fn below_root(&self, path: &Path) -> bool {
        self.guard()
            .check(path, Scope::InRoots, Role::Subject)
            .is_ok()
    }

    /// Вернуть всё разложенное, с конца. Один изменённый файл не мешает вернуть остальные, но об
    /// этом говорится. Новая папка убирается, только если опустела.
    pub(crate) fn undo_sorted(&self, steps: &[Undo]) -> Result<(), FilesError> {
        let mut left = false;
        for step in steps.iter().rev() {
            let back = self.undo(step);
            left |= back.is_err() && !matches!(step, Undo::CreatedDir { .. });
        }
        if left {
            return Err(FilesError::UndoImpossible(
                "вернул не всё: часть файлов после раскладки изменили, открыли или убрали",
            ));
        }
        Ok(())
    }
}
