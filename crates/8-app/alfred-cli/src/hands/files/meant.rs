//! Документы, из которых хозяин ждёт ответа или нового текста ([`alfred_exec::FileHands::meant`]): «глянь в
//! файле консультации», «собери из записок в папке поездка», «сравни сметы».

use std::path::{Path, PathBuf};

use alfred_exec::{FolderNamed, known_by_first_word, named_by_source, named_in};
use alfred_files::{KnownFolder, Shell, natural};
use alfred_fuzzy::{begins_with_name, fullest, same_name, says};
use alfred_intent::{FileSaid, FolderSaid, Need, Source, folders_said};

use super::FsHands;
use super::pdf::{is_paper, papers};
use super::words::same_place;

/// Больше документов сразу не читается: какие из них нужны, решит мозг.
const MANY: usize = 6;

/// Больше названных папок сразу не показывается.
const MANY_FOLDERS: usize = 3;

/// Документ с именем без расширения.
type Named = (String, PathBuf);

fn with_name(path: PathBuf) -> Option<Named> {
    Some((path.file_stem()?.to_string_lossy().into_owned(), path))
}

fn in_folder(dir: &Path) -> Vec<Named> {
    papers(dir).into_iter().filter_map(with_name).collect()
}

/// Папки, с имени которых начинается `said`: названное полнее важнее.
fn all_called(said: &str, dirs: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    fullest(dirs, |dir| {
        begins_with_name(said, &dir.file_name()?.to_string_lossy())
    })
}

/// Такая папка, если она одна.
fn called(said: &str, dirs: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    let mut same = all_called(said, dirs);
    same.pop().filter(|_| same.is_empty())
}

/// Папки, лежащие прямо в `dir`.
fn dirs_in(dir: &Path) -> impl Iterator<Item = PathBuf> {
    let inside = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let inside = inside.filter(|f| f.file_type().is_ok_and(|kind| kind.is_dir()));
    inside.map(|f| f.path())
}

/// То же среди открытой папки и лежащих прямо в ней.
fn called_near(said: &str, open: &Path) -> Option<PathBuf> {
    called(said, dirs_in(open).chain([open.to_path_buf()]))
}

impl<S: Shell + Send + Sync + 'static> FsHands<S> {
    /// Названное после слова «файл» ищется везде, а лежащее в папке перед хозяином важнее тёзок. Прочие
    /// источники лежат в папке, которую он назвал сам, а не назвал, так в открытой.
    pub(super) fn meant_papers(&self, said: &FileSaid<'_>, from: &[Source<'_>]) -> Vec<PathBuf> {
        let open = (self.front_folder)();
        let named = from.iter().filter(|s| s.folder && !s.said.is_empty());
        let named: Vec<_> = named
            .map(|s| self.folder_said(s.said, open.as_deref()))
            .collect();
        let told = !named.is_empty();
        // Названной папки не видно: в открытой её файлов нет.
        let dirs: Vec<PathBuf> = if told {
            named.into_iter().flatten().collect()
        } else {
            open.iter().cloned().collect()
        };
        let near: Vec<Named> = dirs.iter().flat_map(|dir| in_folder(dir)).collect();
        let files = said.after.iter();
        let files: Vec<PathBuf> = files
            .filter_map(|name| {
                let whole = self.file_said(name, &dirs, &near);
                whole.or_else(|| known_by_first_word(name, &near).cloned())
            })
            .collect();
        let mut found = files.clone();
        // «Глянь в файле консультации по физике»: файл «физика» он не называл.
        for part in said.asked.iter().filter(|_| said.after.is_empty()) {
            let same = fullest(&near, |(name, _)| named_in(part, name));
            found.extend(same.into_iter().map(|(_, path)| path.clone()));
        }
        for source in from {
            let mut these: Vec<PathBuf> = named_by_source(source, &near, told)
                .into_iter()
                .cloned()
                .collect();
            // «Из всех отчётов», а открыта сама папка «Отчёты» или та, в которой она лежит.
            if these.is_empty()
                && source.need >= Need::Looked
                && !source.said.is_empty()
                && let Some(dir) = open
                    .as_deref()
                    .and_then(|dir| called_near(source.said, dir))
            {
                these = papers(&dir);
            }
            found.extend(these);
        }
        found.sort_by_cached_key(|path| natural(path));
        found.dedup();
        if found.len() > MANY { files } else { found }
    }

    /// Папки на виду: лежащие на рабочем столе, в документах, в загрузках и в открытой папке, и она сама.
    /// Известных здесь нет: что лежит в «Загрузках», к просьбе относится редко, а имён там много.
    fn folders_in_sight(&self) -> Vec<PathBuf> {
        let open = (self.front_folder)();
        let homes = [
            KnownFolder::Desktop,
            KnownFolder::Documents,
            KnownFolder::Downloads,
        ];
        let homes = homes.into_iter().filter_map(|home| self.folder_path(home));
        let mut near: Vec<PathBuf> = homes.chain(open.as_deref()).flat_map(dirs_in).collect();
        near.extend(open);
        near.retain(|dir| !self.is_known(dir));
        near.sort();
        near.dedup();
        near
    }

    fn is_known(&self, dir: &Path) -> bool {
        self.folders.iter().any(|(_, known)| same_place(known, dir))
    }

    /// Папки, которые назвал хозяин ([`alfred_exec::FileHands::named_folders`]).
    pub(super) fn folders_named(&self, said: &[FolderSaid<'_>]) -> Vec<FolderNamed> {
        let near = self.folders_in_sight();
        let mut found: Vec<FolderNamed> = Vec::new();
        for one in said {
            let mut same = all_called(one.said, near.iter().cloned());
            if same.is_empty() && one.sure {
                let far = self.folder_said(one.said, None);
                same.extend(far.filter(|dir| !self.is_known(dir)));
            }
            let alone = same.len() == 1;
            for dir in same {
                let folder = self.seen_now(&dir);
                if found.iter().all(|other| other.folder.place != folder.place) {
                    let inside = if alone { self.lies_in(&dir) } else { None };
                    found.push(FolderNamed { folder, inside });
                }
            }
        }
        found.truncate(MANY_FOLDERS);
        found
    }

    /// Зовут ли так целиком какой-то файл: «договор в Берлине» это имя, хотя папка «Берлин» тоже есть.
    pub(super) fn is_whole_name(&self, query: &str) -> bool {
        let named = self.index.named_by(query, false).into_iter();
        let mut named = named.filter_map(with_name);
        named.any(|(name, _)| same_name(query, &name, false))
    }

    /// «В Полке самый большой файл»: единственная такая папка на виду и просьба без неё.
    pub(super) fn within_named(&self, query: &str) -> Option<(PathBuf, String)> {
        let near = self.folders_in_sight();
        folders_said(query).into_iter().find_map(|one| {
            let dir = called(one.said, near.iter().cloned())?;
            let name = dir.file_name()?.to_string_lossy();
            // Сколько сказанного ушло на имя.
            let ends = one.said.match_indices(' ').map(|(at, _)| at);
            let end = ends
                .chain([one.said.len()])
                .find(|&end| begins_with_name(&one.said[..end], &name).is_some())?;
            let from = query.len() - one.said.len();
            let before = query[..from].trim_end();
            let before = before.rsplit_once(' ').map_or("", |(rest, _)| rest);
            let left = format!("{before} {}", &one.said[end..]);
            Some((dir, left.trim().to_owned()))
        })
    }

    /// Документ, с имени которого начинается `said`: где угодно, а из тёзок тот, что лежит в `dirs`.
    fn file_said(&self, said: &str, dirs: &[PathBuf], near: &[Named]) -> Option<PathBuf> {
        let elsewhere = |path: &PathBuf| {
            let here = |dir: &Path| dirs.iter().any(|near| same_place(dir, near));
            is_paper(path) && path.is_file() && !path.parent().is_some_and(here)
        };
        let far = self
            .index
            .named_by(said, false)
            .into_iter()
            .filter(elsewhere);
        let all = far.filter_map(with_name).chain(near.iter().cloned());
        let mut same = fullest(all, |(name, _)| begins_with_name(said, name));
        if same.len() > 1 {
            same.retain(|(_, path)| near.iter().any(|(_, close)| close == path));
        }
        same.pop().filter(|_| same.is_empty()).map(|(_, path)| path)
    }

    /// Папка, которую хозяин назвал: рядом с открытой, известная, единственная такая в его папках или
    /// единственная на виду, в имени которой это слово есть («в папке суздаль» и «Поездка в Суздаль»).
    fn folder_said(&self, said: &str, open: Option<&Path>) -> Option<PathBuf> {
        let known = || {
            let words: Vec<&str> = said.split_whitespace().collect();
            let first = |n: usize| self.known(&words.get(..n)?.join(" "))?.ok();
            first(2).or_else(|| first(1))
        };
        let partly = || {
            let word = said.split_whitespace().next()?;
            let holds = |dir: &PathBuf| {
                let name = dir.file_name().unwrap_or_default().to_string_lossy();
                says(word, &name).is_some()
            };
            let mut same = self.folders_in_sight();
            same.retain(holds);
            same.pop().filter(|_| same.is_empty())
        };
        let near = open.and_then(|open| called_near(said, open));
        near.or_else(known)
            .or_else(|| called(said, self.index.named_by(said, true)))
            .or_else(partly)
    }
}
