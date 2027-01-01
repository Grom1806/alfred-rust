//! Отмена выполненной операции: защита проверяется заново.

use super::record::{Done, Undo, mark, stamps};
use super::{FileOps, file_name, rewrite, stat};
use crate::error::FilesError;
use crate::pathutil::{fs_path, unique_in};
use crate::safety::{Role, Scope};
use crate::shell::{Recycled, Shell, move_path};
use std::fs;
use std::path::PathBuf;

/// Возвращено, и вернуть сам возврат нечем.
const fn gone(path: PathBuf) -> Done {
    Done {
        path,
        undo: Undo::Nothing,
    }
}

impl<S: Shell> FileOps<S> {
    /// Положить `now` в файл, текст которого заменён делом `made`, если с тех пор он тот же.
    pub(super) fn edited(&self, made: &Undo, now: &[u8]) -> Result<PathBuf, FilesError> {
        let Undo::Edited {
            path, mark: then, ..
        } = made
        else {
            return Err(FilesError::UndoImpossible("отменять нечего"));
        };
        let p = self.guard.check(path, Scope::Explicit, Role::Subject)?;
        let was = fs::read(fs_path(&p)).map_err(FilesError::io("read"))?;
        if then.is_none() || mark(&p) != *then {
            return Err(FilesError::UndoImpossible(
                "файл после этого изменили, поэтому не трогаю его",
            ));
        }
        rewrite(&p, 0, &was, now).map_err(FilesError::io("write"))?;
        Ok(p)
    }

    /// Отменить операцию. Возвращает запись для отмены самой отмены, где это возможно.
    pub fn undo(&self, undo: &Undo) -> Result<Done, FilesError> {
        match undo {
            Undo::Nothing => Err(FilesError::UndoImpossible("отменять нечего")),
            Undo::Moved {
                from,
                to,
                mark: was,
            } => {
                let to = self.guard.check(to, Scope::Explicit, Role::Subject)?;
                let from = self.guard.check(from, Scope::Explicit, Role::Destination)?;
                let meta =
                    stat(&to).map_err(|_| FilesError::UndoImpossible("объект уже перемещён"))?;
                // Только тот же объект: на новом месте мог появиться другой файл с тем же именем.
                if was.is_none() || mark(&to) != *was {
                    return Err(FilesError::UndoImpossible(
                        "после переноса файл изменили или заменили, поэтому не возвращаю его",
                    ));
                }
                let dir = from.parent().ok_or(FilesError::NotFound)?;
                let target = unique_in(dir, file_name(&from)?, meta.is_dir())?;
                move_path(&to, &target)?;
                let now = mark(&target);
                Ok(Done {
                    path: target.clone(),
                    undo: Undo::Moved {
                        from: to,
                        to: target,
                        mark: now,
                    },
                })
            }
            Undo::Copied {
                created,
                stamps: was,
            } => {
                let p = self.guard.check(created, Scope::Explicit, Role::Subject)?;
                if stamps(&p)? != *was {
                    return Err(FilesError::UndoImpossible(
                        "копию после копирования изменили, поэтому не трогаю её",
                    ));
                }
                self.delete(&p, Scope::Explicit)
            }
            Undo::Appended {
                path,
                at,
                added,
                mark: then,
            } => {
                let p = self.guard.check(path, Scope::Explicit, Role::Subject)?;
                if then.is_none() || mark(&p) != *then {
                    return Err(FilesError::UndoImpossible(
                        "файл после этого изменили, поэтому не трогаю его",
                    ));
                }
                let now = fs::read(fs_path(&p)).map_err(FilesError::io("undo_append"))?;
                let was = match (now.get(..*at), now.get(at + added..)) {
                    (Some(before), Some(after)) => [before, after].concat(),
                    _ => return Err(FilesError::UndoImpossible("в файле уже другое")),
                };
                rewrite(&p, *at, &now, &was).map_err(FilesError::io("undo_append"))?;
                Ok(Done {
                    path: p,
                    undo: Undo::Nothing,
                })
            }
            Undo::Edited { was, .. } => self.edited(undo, was).map(gone),
            Undo::CreatedDir { path } => {
                let p = self.guard.check(path, Scope::Explicit, Role::Subject)?;
                let empty = fs::read_dir(fs_path(&p))
                    .map_err(|_| FilesError::UndoImpossible("папки уже нет"))?
                    .next()
                    .is_none();
                if !empty {
                    return Err(FilesError::UndoImpossible("в папке уже появились файлы"));
                }
                self.delete(&p, Scope::Explicit)
            }
            Undo::Sorted { dir, steps } => {
                self.undo_sorted(steps)?;
                Ok(Done {
                    path: dir.clone(),
                    undo: Undo::Nothing,
                })
            }
            Undo::Trashed {
                original,
                stored,
                deleted_at,
            } => {
                let original = self
                    .guard
                    .check(original, Scope::Explicit, Role::Destination)?;
                self.restore_one(&Recycled {
                    original,
                    stored: stored.clone(),
                    deleted_at: *deleted_at,
                })
            }
        }
    }
}
