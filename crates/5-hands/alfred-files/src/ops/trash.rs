//! Удаление в Корзину и возврат из неё.

use super::record::{Done, Undo};
use super::{FileOps, stat};
use crate::error::FilesError;
use crate::pathutil::fs_path;
use crate::safety::{Role, Scope};
use crate::shell::{Recycled, Shell};
use crate::tidy::busy;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

/// Все слова запроса есть в имени (целиком или по звучанию).
fn name_matches(name: &str, words: &[String]) -> bool {
    let name = name.to_lowercase();
    let mut keys: Vec<String> = Vec::new();
    for w in name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        let mut k = String::new();
        alfred_fuzzy::phonetic_key(w, &mut k);
        keys.push(k);
    }
    words.iter().all(|w| {
        if name.contains(w.as_str()) {
            return true;
        }
        let mut k = String::new();
        alfred_fuzzy::phonetic_key(w, &mut k);
        !k.is_empty() && keys.contains(&k)
    })
}

impl<S: Shell> FileOps<S> {
    /// Удалить: всегда в корзину, окончательного удаления нет.
    pub fn delete(&self, path: &Path, scope: Scope) -> Result<Done, FilesError> {
        let p = self.guard.check(path, scope, Role::Subject)?;
        stat(&p)?;
        // Почему не вышло, оболочка не говорит, а чаще всего файл просто открыт.
        let left = |op| FilesError::Io {
            op,
            kind: if p.is_file() && busy(&p) {
                ErrorKind::ResourceBusy
            } else {
                ErrorKind::Other
            },
        };
        let Recycled {
            original,
            stored,
            deleted_at,
        } = self.shell.recycle(&p).map_err(|e| match e {
            FilesError::Io {
                op,
                kind: ErrorKind::Other,
            } => left(op),
            e => e,
        })?;
        // Оболочка отчиталась, но судим по диску: занятый файл остаётся на месте.
        if stat(&p).is_ok() {
            return Err(left("recycle_left"));
        }
        Ok(Done {
            path: p,
            undo: Undo::Trashed {
                original,
                stored,
                deleted_at,
            },
        })
    }

    /// Вернуть из Корзины по имени («верни файл отчёт из корзины»). Берутся только записи, чей
    /// прежний путь лежит в ваших папках; из нескольких разных файлов выбирать не берусь.
    /// Занятый прежний путь не перезаписывается.
    pub fn restore_named(&self, query: &str, scope: Scope) -> Result<Done, FilesError> {
        let words: Vec<String> = query
            .split_whitespace()
            .map(str::to_lowercase)
            .filter(|w| !matches!(w.as_str(), "файл" | "папку" | "папка" | "из" | "корзины"))
            .collect();
        if words.is_empty() {
            return Err(FilesError::NotFound);
        }
        let mut found: Vec<Recycled> = Vec::new();
        for item in self.shell.trash_items()? {
            let Some(name) = item.original.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !name_matches(name, &words)
                || self
                    .guard
                    .check(&item.original, scope, Role::Destination)
                    .is_err()
            {
                continue;
            }
            // Одно и то же имя удаляли не раз: нужна самая свежая запись.
            match found.iter_mut().find(|r| r.original == item.original) {
                Some(r) if item.deleted_at > r.deleted_at => *r = item,
                Some(_) => {}
                None => found.push(item),
            }
        }
        match found.as_slice() {
            [] => Err(FilesError::NotFound),
            [one] => self.restore_one(one),
            many => Err(FilesError::Ambiguous(many.len())),
        }
    }

    pub(super) fn restore_one(&self, rec: &Recycled) -> Result<Done, FilesError> {
        // Прежний путь занят (или появился снова): ничего не затираем, хозяин решает сам.
        if fs::symlink_metadata(fs_path(&rec.original)).is_ok() {
            return Err(FilesError::UndoImpossible(
                "на прежнем месте уже лежит файл с таким именем, не перезаписываю",
            ));
        }
        let restored = self.shell.restore(rec)?;
        Ok(Done {
            path: restored,
            undo: Undo::Nothing,
        })
    }
}
