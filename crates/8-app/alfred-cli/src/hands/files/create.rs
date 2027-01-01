//! Куда лечь новому и как его создать вместе с вложенной папкой и откатом.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use alfred_exec::{FileDone, HandsError, UndoFn};
use alfred_files::{Done, FilesError, KnownFolder, Scope, Shell, Undo};

use super::FsHands;
use super::place::SEEN;
use super::words::{full_path, is_here, map_err, same_place};

/// Куда лечь новому: папка, откуда она взялась для защиты и что добавить в ответ.
type Place = (PathBuf, Scope, &'static str);

impl<S: Shell + Send + Sync + 'static> FsHands<S> {
    /// Куда положить новое: известная папка или папка по имени. Не названа - та, на которую
    /// хозяин смотрит в Проводнике, а без него рабочий стол; тогда ответ говорит, где новое.
    fn place(&self, folder: &str) -> Result<Place, HandsError> {
        let path = |k| {
            let path = self.folder_path(k).map(Path::to_path_buf);
            path.ok_or(HandsError::NotFound)
        };
        let folder = folder.trim();
        if is_here(folder) {
            return Ok(match (self.front_folder)() {
                // Папка перед хозяином может быть и вне известных: системные защита не пустит.
                Some(front) => (front, Scope::Explicit, " в открытой папке"),
                None => (
                    path(KnownFolder::Desktop)?,
                    Scope::InRoots,
                    " на рабочем столе",
                ),
            });
        }
        let dir = match (self.made(folder), KnownFolder::from_name(folder)) {
            (Some((made, true)), _) if made.is_dir() => made,
            _ if let Some(dir) = self.exact_path(folder) => dir,
            (_, Some(known)) => path(known)?,
            (_, None) => self.dest(folder, false)?,
        };
        let scope = self.reach(None, &dir)?;
        Ok((dir, scope, ""))
    }

    /// Создать новое в `folder`. «Рабочий стол/Отпуск»: папка внутри известной, нет её -
    /// создаётся вместе с новым.
    pub(super) fn within(
        &self,
        name: &str,
        folder: &str,
        make: impl FnOnce(&Path, Scope) -> Result<Done, FilesError>,
    ) -> Result<FileDone, HandsError> {
        let make = |dir: &Path, scope| {
            let done = make(dir, scope)?;
            self.remember(name, &done.path);
            Ok(done)
        };
        let Some(New {
            dir,
            scope,
            place,
            drop_dir,
        }) = self.nested(folder)?
        else {
            let (dir, scope, at) = self.place(folder)?;
            let mut done = self.run(make(&dir, scope))?;
            done.name = format!("{}{at}", done.name).into();
            return Ok(done);
        };
        let built = make(&dir, scope);
        if built.is_err() {
            drop_dir();
        }
        let mut done = self.run(built)?;
        done.undo = with_dir(done.undo, drop_dir);
        done.name = format!("{}{place}", done.name).into();
        Ok(done)
    }

    /// Папка «место/имя»: готовая или созданная сейчас. `None`: место не вложенное.
    fn nested(&self, folder: &str) -> Result<Option<New>, HandsError> {
        // Полный путь называет папку сам, а место делится у последней.
        let split = folder.rsplit_once(['/', '\\']);
        let nested =
            |(parent, _): &(&str, &str)| is_here(parent.trim()) || full_path(folder).is_none();
        let Some((parent, sub)) = split.filter(nested) else {
            return Ok(None);
        };
        // Новой может быть только последняя папка: остальные лежат на диске.
        if parent.contains(['/', '\\']) && self.exact_path(parent).is_none() {
            return Err(HandsError::NotFound);
        }
        let (parent, scope, place) = self.place(parent)?;
        let (dir, new) = self
            .ops
            .subdir(&parent, sub.trim(), scope)
            .map_err(|e| map_err(&e))?;
        // «Создай в 2026 папку май»: про «2026» дальше тоже могут сказать «перенеси туда».
        self.remember(sub.trim(), &dir);
        let (made, ops) = (dir.clone(), Arc::clone(&self.ops));
        // Пустую новую папку убрать, непустую отмена не тронет.
        let drop_dir = move || {
            if new {
                let _ = ops.undo(&Undo::CreatedDir { path: made.clone() });
            }
        };
        Ok(Some(New {
            dir,
            scope,
            place,
            drop_dir: Box::new(drop_dir),
        }))
    }

    /// Положить готовый файл в `dest`. «Загрузки/Фото»: нет в «Загрузках» папки «Фото», она создаётся
    /// тут же, как для нового файла. Мозг тратил на это лишний круг (25.12).
    pub(super) fn put_in(
        &self,
        dest: &str,
        found: Result<PathBuf, HandsError>,
        put: impl FnOnce(&Path) -> Result<FileDone, HandsError>,
    ) -> Result<FileDone, HandsError> {
        // «Загрузки/отчёт.pdf» это имя файла, а не новой папки.
        let missing = matches!(found, Err(HandsError::NotFound))
            && !names_file(dest)
            && !self.has_alike(dest);
        let new = if missing { self.nested(dest)? } else { None };
        let Some(New { dir, drop_dir, .. }) = new else {
            let mut done = put(&found?)?;
            if let Some(place) = unexpected(dest) {
                done.name = format!("{} в «{place}»", done.name).into();
            }
            return Ok(done);
        };
        let built = put(&dir);
        if built.is_err() {
            drop_dir();
        }
        let mut done = built?;
        done.undo = with_dir(done.undo, drop_dir);
        Ok(done)
    }

    /// Есть ли рядом папка с похожим именем: вторая, с опиской, хозяину не нужна.
    fn has_alike(&self, dest: &str) -> bool {
        let Some((parent, sub)) = dest.rsplit_once(['/', '\\']) else {
            return false;
        };
        let Ok((parent, ..)) = self.place(parent) else {
            return false;
        };
        let alike = self.index.near(sub.trim(), true, SEEN);
        alike
            .iter()
            .any(|hit| hit.path.parent().is_some_and(|at| same_place(at, &parent)))
    }
}

/// «В папку фото» ложится в «Изображения»: где искать свои снимки, хозяин должен услышать (25.12).
fn unexpected(dest: &str) -> Option<&'static str> {
    let place = KnownFolder::from_whole_name(dest).filter(|p| *p == KnownFolder::Pictures)?;
    (!dest.trim().to_lowercase().starts_with("изображ")).then(|| place.title())
}

/// То же для мозга: по имени каталога («pictures») он зовёт сами «Изображения», а «фото» ещё и
/// обычное имя новой папки.
pub(super) fn nicknamed(dest: &str) -> Option<&'static str> {
    unexpected(dest).filter(|_| KnownFolder::from_home_name(dest.trim()).is_none())
}

/// Кончается ли место видом файла: «отчёт.pdf», но не «Версия 1.2».
fn names_file(dest: &str) -> bool {
    let ext = Path::new(dest.trim()).extension().and_then(|e| e.to_str());
    ext.is_some_and(|e| {
        e.len() <= 4
            && e.starts_with(|c: char| c.is_ascii_alphabetic())
            && e.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

/// Папка для нового и как её убрать, если новой она и осталась пустой.
struct New {
    dir: PathBuf,
    scope: Scope,
    place: &'static str,
    drop_dir: Box<dyn Fn() + Send + Sync>,
}

/// «Верни как было» убирает и папку, если в ней больше ничего нет.
fn with_dir(undo: Option<UndoFn>, drop_dir: Box<dyn Fn() + Send + Sync>) -> Option<UndoFn> {
    undo.map(|file| -> UndoFn {
        Box::new(move || {
            let back = file()?;
            drop_dir();
            Ok(back)
        })
    })
}
