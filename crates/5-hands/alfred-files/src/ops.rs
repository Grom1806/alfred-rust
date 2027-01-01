//! Операции над файлами. Каждая возвращает [`Done`] с записью [`Undo`].
//!
//! Правила: защита проверяется до любого действия; имена не перезаписываются (занято -
//! «имя (2)»); удаление только в корзину; отмена повторно проходит защиту.
//!
//! Пределы отмены: перемещение и переименование откатываются, если исходное место свободно
//! (иначе файл вернётся с суффиксом «(2)») и если это тот же объект (размер и время изменения
//! те же, что сразу после операции); копия и созданная папка уходят в корзину (папка - только
//! если пуста); удаление возвращается из Корзины на прежний путь. Занятый прежний путь не
//! перезаписывается: отмена отказывает с пояснением.
//! Файл, перенесённый между дисками, откатывается копированием; исходник при этом остаётся
//! в корзине.

use std::borrow::Cow;
use std::fs;
use std::io::{Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};

use crate::error::{FilesError, Refusal};
use crate::kind::Kind;
use crate::pathutil::{check_name, clean, fs_path, starts_with, unique_in};
use crate::safety::{Guard, Role, Scope};
use crate::shell::{Shell, move_path};
pub(crate) use copy::{Copied, copy_whole};
pub use record::{Done, Mark, Undo};
pub(crate) use record::{mark, stamps};

/// Простой текст, который Альфред пишет сам.
pub const TEXT_EXTS: [&str; 4] = ["txt", "md", "csv", "log"];

/// Простой ли это текст по расширению.
fn is_text_ext(ext: &str) -> bool {
    TEXT_EXTS.iter().any(|t| ext.eq_ignore_ascii_case(t))
}

/// Записать в файл `now` вместо `was`; до байта `at` они одинаковы. Файл остаётся тем же самым: права
/// и метка скачанного при нём. Не дописалось до конца: прежнее кладётся обратно.
fn rewrite(path: &Path, at: usize, was: &[u8], now: &[u8]) -> std::io::Result<()> {
    let mut file = fs::OpenOptions::new().write(true).open(fs_path(path))?;
    let mut put = |bytes: &[u8]| {
        file.seek(SeekFrom::Start(at as u64))?;
        file.write_all(&bytes[at..])?;
        file.set_len(bytes.len() as u64)?;
        file.sync_all()
    };
    put(now).inspect_err(|_| {
        let _ = put(was);
    })
}

/// Имя нового текстового файла: без текстового расширения будет `.txt`.
pub fn text_name(name: &str) -> Result<Cow<'_, str>, FilesError> {
    let name = check_name(name)?;
    match name.rsplit_once('.') {
        Some((_, e)) if is_text_ext(e) => Ok(Cow::Borrowed(name)),
        // «Список 23.12» это имя с точкой, а «запуск.bat» текстом не бывает.
        Some((_, e)) if Kind::is_runnable_ext(e) => Err(FilesError::InvalidName),
        _ => Ok(Cow::Owned(format!("{name}.txt"))),
    }
}

/// Байты нового текстового файла. Без метки Excel читает CSV старой кодировкой, и русский текст в нём
/// становится кашей.
fn text_bytes(name: &str, text: &str) -> Vec<u8> {
    let csv = Path::new(name)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("csv"));
    let mark = if csv { "\u{feff}" } else { "" };
    [mark, text, "\n"].concat().into_bytes()
}

/// Исполнитель операций.
#[derive(Debug)]
pub struct FileOps<S: Shell> {
    guard: Guard,
    shell: S,
}

pub(crate) fn stat(path: &Path) -> Result<fs::Metadata, FilesError> {
    fs::symlink_metadata(fs_path(path)).map_err(FilesError::io("stat"))
}

/// Система отчиталась, но судим по диску: новое лежит на месте, прежнее пропало.
pub(crate) fn moved(from: &Path, to: &Path) -> Result<(), FilesError> {
    let left = |op| FilesError::Io {
        op,
        kind: std::io::ErrorKind::Other,
    };
    stat(to).map_err(|_| left("move_lost"))?;
    if stat(from).is_ok() {
        return Err(left("move_left"));
    }
    Ok(())
}

fn file_name(path: &Path) -> Result<&str, FilesError> {
    path.file_name()
        .and_then(|n| n.to_str())
        .ok_or(FilesError::InvalidName)
}

impl<S: Shell> FileOps<S> {
    /// Исполнитель с охранником и платформенным слоем.
    #[must_use]
    pub fn new(guard: Guard, shell: S) -> Self {
        Self { guard, shell }
    }

    /// Платформенный слой.
    #[must_use]
    pub fn shell(&self) -> &S {
        &self.shell
    }

    pub(crate) const fn guard(&self) -> &Guard {
        &self.guard
    }

    /// Охранник (например, чтобы добавить корень).
    pub fn guard_mut(&mut self) -> &mut Guard {
        &mut self.guard
    }

    fn read_check(&self, path: &Path, scope: Scope) -> Result<PathBuf, FilesError> {
        if !path.is_absolute() {
            return Err(FilesError::Refused(Refusal::NotAbsolute));
        }
        let p = clean(path);
        if scope == Scope::InRoots && !self.guard.in_roots(&p) {
            return Err(FilesError::Refused(Refusal::OutsideRoots));
        }
        stat(&p)?;
        Ok(p)
    }

    /// Открыть программой по умолчанию. Программы и скрипты (`.exe`, `.js`, `.vbs`, `.lnk`, `.url`...) не запускаются отсюда: запуск приложений - дело другого слоя.
    pub fn open(&self, path: &Path, scope: Scope) -> Result<Done, FilesError> {
        let p = self.read_check(path, scope)?;
        // Windows отбрасывает точки и пробелы в конце имени («a.exe.» это a.exe) и принимает
        // потоки «a.txt:x.exe»: смотрим на имя уже без хвоста и отказываем при двоеточии.
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .trim_end_matches(['.', ' ']);
        let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
        if !p.is_dir() && (name.contains(':') || Kind::is_runnable_ext(ext)) {
            return Err(FilesError::Refused(Refusal::Executable));
        }
        self.shell.open(&p)?;
        Ok(Done {
            path: p,
            undo: Undo::Nothing,
        })
    }

    /// Полный путь файла хозяина, чтобы отдать его другой программе. Сам файл не читается.
    ///
    /// # Errors
    /// Файла нет, это папка или он не в папках хозяина.
    pub fn place(&self, path: &Path, scope: Scope) -> Result<PathBuf, FilesError> {
        let p = self.read_check(path, scope)?;
        if p.is_file() {
            Ok(p)
        } else {
            Err(FilesError::NotFound)
        }
    }

    /// Программа ли это, которую можно запустить после «да» хозяина ([`Self::launch`]).
    #[must_use]
    pub fn is_program(path: &Path) -> bool {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
        !name.contains(':') && Kind::is_program_ext(ext) && path.is_file()
    }

    /// Запустить скачанную программу. Согласие хозяина спрашивает вызывающий; предупреждения
    /// Windows остаются, на них отвечает хозяин.
    ///
    /// # Errors
    /// Это не программа, файла нет или он не в папках хозяина.
    pub fn launch(&self, path: &Path) -> Result<Done, FilesError> {
        let p = self.read_check(path, Scope::InRoots)?;
        if !Self::is_program(&p) {
            return Err(FilesError::Refused(Refusal::Executable));
        }
        self.shell.open(&p)?;
        Ok(Done {
            path: p,
            undo: Undo::Nothing,
        })
    }

    /// Показать в проводнике.
    pub fn reveal(&self, path: &Path, scope: Scope) -> Result<Done, FilesError> {
        let p = self.read_check(path, scope)?;
        self.shell.reveal(&p)?;
        Ok(Done {
            path: p,
            undo: Undo::Nothing,
        })
    }

    /// Папка, в которую можно класть: существует и не под защитой.
    ///
    /// # Errors
    /// Отказ защиты или папки нет.
    pub fn dest_dir(&self, dir: &Path, scope: Scope) -> Result<PathBuf, FilesError> {
        let d = self.guard.check(dir, scope, Role::Destination)?;
        if !stat(&d)?.is_dir() {
            return Err(FilesError::NotFound);
        }
        Ok(d)
    }

    /// Копировать в папку `dest_dir`.
    pub fn copy(&self, src: &Path, dest_dir: &Path, scope: Scope) -> Result<Done, FilesError> {
        self.copy_counted(src, dest_dir, None, scope)
            .map(|(done, _)| done)
    }

    /// То же под именем `name`, если оно дано, и сколько ссылок внутри папки не скопировано: о неполной копии хозяину говорят.
    pub fn copy_counted(
        &self,
        src: &Path,
        dest_dir: &Path,
        name: Option<&str>,
        scope: Scope,
    ) -> Result<(Done, usize), FilesError> {
        let s = self.guard.check(src, scope, Role::Destination)?;
        let d = self.dest_dir(dest_dir, scope)?;
        let meta = stat(&s)?;
        if meta.is_dir() && starts_with(&d, &s) {
            return Err(FilesError::IntoItself);
        }
        let name = name.map_or_else(|| file_name(&s), check_name)?;
        let target = unique_in(&d, name, meta.is_dir())?;
        let copied = copy_whole(&s, &target)?;
        // Отпечаток не снялся: копия есть, но отмена её не тронет.
        let stamps = stamps(&target).unwrap_or_default();
        let done = Done {
            path: target.clone(),
            undo: Undo::Copied {
                created: target,
                stamps,
            },
        };
        Ok((done, copied.skipped))
    }

    /// Переместить в папку `dest_dir`.
    pub fn move_to(&self, src: &Path, dest_dir: &Path, scope: Scope) -> Result<Done, FilesError> {
        let s = self.guard.check(src, scope, Role::Subject)?;
        let d = self.dest_dir(dest_dir, scope)?;
        let meta = stat(&s)?;
        if meta.is_dir() && starts_with(&d, &s) {
            return Err(FilesError::IntoItself);
        }
        if s.parent() == Some(d.as_path()) {
            return Ok(Done {
                path: s,
                undo: Undo::Nothing,
            });
        }
        let target = unique_in(&d, file_name(&s)?, meta.is_dir())?;
        move_path(&s, &target)?;
        moved(&s, &target)?;
        let mark = mark(&target);
        Ok(Done {
            path: target.clone(),
            undo: Undo::Moved {
                from: s,
                to: target,
                mark,
            },
        })
    }

    /// Переименовать (новое имя - одно имя без путей).
    pub fn rename(&self, src: &Path, new_name: &str, scope: Scope) -> Result<Done, FilesError> {
        let new_name = check_name(new_name)?;
        let s = self.guard.check(src, scope, Role::Subject)?;
        let meta = stat(&s)?;
        let dir = s.parent().ok_or(FilesError::NotFound)?;
        let current = file_name(&s)?;
        if current == new_name {
            return Ok(Done {
                path: s,
                undo: Undo::Nothing,
            });
        }
        let case_only = cfg!(windows) && current.to_lowercase() == new_name.to_lowercase();
        let target = if case_only {
            dir.join(new_name)
        } else {
            unique_in(dir, new_name, meta.is_dir())?
        };
        move_path(&s, &target)?;
        // Сменился один регистр букв: на Windows это то же самое место.
        if !case_only {
            moved(&s, &target)?;
        }
        let mark = mark(&target);
        Ok(Done {
            path: target.clone(),
            undo: Undo::Moved {
                from: s,
                to: target,
                mark,
            },
        })
    }

    /// Создать папку `name` внутри `parent`.
    pub fn create_dir(&self, parent: &Path, name: &str, scope: Scope) -> Result<Done, FilesError> {
        let name = check_name(name)?;
        let p = self.dest_dir(parent, scope)?;
        let target = unique_in(&p, name, true)?;
        fs::create_dir(fs_path(&target)).map_err(FilesError::io("mkdir"))?;
        Ok(Done {
            path: target.clone(),
            undo: Undo::CreatedDir { path: target },
        })
    }

    /// Папка `name` внутри `parent`: готовая или только что созданная (тогда второе `true`).
    pub fn subdir(
        &self,
        parent: &Path,
        name: &str,
        scope: Scope,
    ) -> Result<(PathBuf, bool), FilesError> {
        let ready = self.dest_dir(parent, scope)?.join(check_name(name)?);
        match self.dest_dir(&ready, scope) {
            Err(FilesError::NotFound) => Ok((self.create_dir(parent, name, scope)?.path, true)),
            found => found.map(|dir| (dir, false)),
        }
    }

    /// Записать новый текстовый файл `name` в папку `dir`. Расширение только текстовое, без него
    /// `.txt`; готовый файл не затирается, занятое имя получает «(2)».
    pub fn write_text(
        &self,
        dir: &Path,
        name: &str,
        text: &str,
        scope: Scope,
    ) -> Result<Done, FilesError> {
        let name = text_name(name)?;
        self.write_new(dir, &name, &[&text_bytes(&name, text)], None, scope)
    }

    /// Записать другой текст в файл, который создал [`Self::write_text`]; `made`: его отмена. Правку
    /// после создания узнаём по отпечатку: такой файл уже не наш. Не наш и тот, где стоит этот же текст:
    /// просят второй такой.
    pub fn rewrite_text(&self, made: &Undo, text: &str) -> Result<Done, FilesError> {
        const NOT_OURS: FilesError = FilesError::Rule("файл уже не тот, что был создан");
        let Undo::Copied {
            created,
            stamps: then,
        } = made
        else {
            return Err(NOT_OURS);
        };
        let p = self.guard.check(created, Scope::Explicit, Role::Subject)?;
        let was = fs::read(fs_path(&p)).map_err(FilesError::io("read"))?;
        let now = text_bytes(file_name(&p)?, text);
        if was == now || then.is_empty() || stamps(&p)? != *then {
            return Err(NOT_OURS);
        }
        rewrite(&p, 0, &was, &now).map_err(FilesError::io("write"))?;
        if fs::read(fs_path(&p)).map_err(FilesError::io("read"))? != now {
            return Err(FilesError::Rule("записал, но в файле вижу другое"));
        }
        Ok(Done {
            undo: Undo::Copied {
                stamps: stamps(&p).unwrap_or_default(),
                created: p.clone(),
            },
            path: p,
        })
    }

    /// Заменить текст готового файла: `edit` по его байтам даёт новые. Прежний файл перед этим ложится
    /// копией в Корзину; не лёг, значит, и файл не тронут.
    pub fn replace_text(
        &self,
        path: &Path,
        edit: impl FnOnce(&[u8]) -> Result<Vec<u8>, FilesError>,
        scope: Scope,
    ) -> Result<Done, FilesError> {
        let p = self.guard.check(path, scope, Role::Subject)?;
        let before = mark(&p);
        let was = fs::read(fs_path(&p)).map_err(FilesError::io("read"))?;
        let now = edit(&was)?;
        if now == was {
            return Ok(Done {
                path: p,
                undo: Undo::Nothing,
            });
        }
        let dir = p.parent().ok_or(FilesError::NotFound)?;
        let (stem, ext) = file_name(&p)?.rsplit_once('.').unwrap_or_default();
        let kept = self.write_new(
            dir,
            &format!("{stem} (прежний).{ext}"),
            &[&was],
            None,
            scope,
        )?;
        self.delete(&kept.path, scope).inspect_err(|_| {
            // Эту копию только что создали здесь.
            let _ = fs::remove_file(fs_path(&kept.path));
        })?;
        if before.is_none() || mark(&p) != before {
            return Err(FilesError::Rule(
                "файл прямо сейчас меняет другая программа",
            ));
        }
        rewrite(&p, 0, &was, &now)
            .map_err(|_| FilesError::Rule("файл занят другой программой или закрыт для записи"))?;
        Self::now_edited(p, was, &now)
    }

    /// Ещё раз заменить текст, который заменило дело `made`: отмена по-прежнему вернёт самый первый.
    pub fn replace_again(&self, made: &Undo, now: &[u8]) -> Result<Done, FilesError> {
        let Undo::Edited { was, .. } = made else {
            return Err(FilesError::NotFound);
        };
        let p = self.edited(made, now)?;
        Self::now_edited(p, was.clone(), now)
    }

    /// Судим по диску: в файле то, что записали.
    fn now_edited(path: PathBuf, was: Vec<u8>, now: &[u8]) -> Result<Done, FilesError> {
        if fs::read(fs_path(&path)).map_err(FilesError::io("read"))? != now {
            return Err(FilesError::Rule("записал, но в файле вижу другое"));
        }
        Ok(Done {
            undo: Undo::Edited {
                mark: mark(&path),
                was,
                path: path.clone(),
            },
            path,
        })
    }

    /// Дописать в готовый текстовый файл. `edit` по байтам файла говорит, с какого места и какие байты
    /// вставить; прежние остаются как были. Удалось, только если это видно на диске.
    pub fn add_text(
        &self,
        path: &Path,
        edit: impl FnOnce(&[u8]) -> Option<(usize, Vec<u8>)>,
        scope: Scope,
    ) -> Result<Done, FilesError> {
        /// Больше этого своих записей не бывает, а весь файл читается ради кодировки.
        const LIMIT: u64 = 16 << 20;
        let p = self.guard.check(path, scope, Role::Subject)?;
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
        let meta = stat(&p)?;
        if !meta.is_file() || !is_text_ext(ext) {
            return Err(FilesError::Rule("дописывать умею только в простой текст"));
        }
        if meta.len() > LIMIT {
            return Err(FilesError::Rule(
                "файл слишком большой, чтобы в него дописывать",
            ));
        }
        let before = mark(&p);
        let was = fs::read(fs_path(&p)).map_err(FilesError::io("read"))?;
        let (at, added) = edit(&was)
            .filter(|(at, _)| *at <= was.len())
            .ok_or(FilesError::Rule(
                "в кодировке этого файла такой текст не записать",
            ))?;
        let whole = [&was[..at], &added, &was[at..]].concat();
        // Чужая правка, сделанная после чтения, пропала бы под прежними строками.
        if mark(&p) != before {
            return Err(FilesError::Rule(
                "файл прямо сейчас меняет другая программа",
            ));
        }
        rewrite(&p, at, &was, &whole)
            .map_err(|_| FilesError::Rule("файл занят другой программой или закрыт для записи"))?;
        if fs::read(fs_path(&p)).map_err(FilesError::io("read"))? != whole {
            return Err(FilesError::Rule("записал, но в файле вижу другое"));
        }
        Ok(Done {
            undo: Undo::Appended {
                at,
                added: added.len(),
                mark: mark(&p),
                path: p.clone(),
            },
            path: p,
        })
    }

    /// Записать собранный PDF новым файлом в папку `dir`; занятое имя получает «(2)».
    /// `mark`: метка скачанного, если исходные были скачаны.
    pub fn write_pdf(
        &self,
        dir: &Path,
        name: &str,
        bytes: &[u8],
        mark: Option<&str>,
        scope: Scope,
    ) -> Result<Done, FilesError> {
        self.write_as((dir, name, "pdf"), bytes, mark, scope)
    }

    /// Записать новую книгу Excel; всё остальное как у [`Self::write_pdf`].
    pub fn write_book(
        &self,
        dir: &Path,
        name: &str,
        bytes: &[u8],
        mark: Option<&str>,
        scope: Scope,
    ) -> Result<Done, FilesError> {
        self.write_as((dir, name, "xlsx"), bytes, mark, scope)
    }

    /// Расширение ставится своё, повторно написанное в имени не удваивается.
    fn write_as(
        &self,
        (dir, name, ext): (&Path, &str, &str),
        bytes: &[u8],
        mark: Option<&str>,
        scope: Scope,
    ) -> Result<Done, FilesError> {
        let stem = match name.trim().rsplit_once('.') {
            Some((stem, e)) if e.eq_ignore_ascii_case(ext) => stem,
            _ => name.trim(),
        };
        let name = format!("{}.{ext}", check_name(stem)?);
        self.write_new(dir, &name, &[bytes], mark, scope)
    }

    /// Файл, который можно прочитать: лежит в папках хозяина или показан им самим.
    pub fn readable(&self, path: &Path, scope: Scope) -> Result<PathBuf, FilesError> {
        self.read_check(path, scope)
    }

    fn write_new(
        &self,
        dir: &Path,
        name: &str,
        parts: &[&[u8]],
        mark: Option<&str>,
        scope: Scope,
    ) -> Result<Done, FilesError> {
        let p = self.dest_dir(dir, scope)?;
        let target = unique_in(&p, name, false)?;
        let mut file = fs::File::create_new(fs_path(&target)).map_err(FilesError::io("write"))?;
        parts
            .iter()
            .try_for_each(|part| file.write_all(part))
            .map_err(|e| {
                // Оборванная запись не остаётся половиной файла: он только что создан здесь.
                let _ = fs::remove_file(fs_path(&target));
                FilesError::io("write")(e)
            })?;
        drop(file);
        // Не на всяком диске есть где хранить метку. Ставится до отпечатка: она меняет время файла.
        if let Some(mark) = mark {
            let mut place = fs_path(&target).as_os_str().to_owned();
            place.push(":Zone.Identifier");
            let _ = fs::write(place, mark);
        }
        Ok(Done {
            undo: Undo::Copied {
                // Отпечаток не снялся: файл есть, но отмена его не тронет.
                stamps: stamps(&target).unwrap_or_default(),
                created: target.clone(),
            },
            path: target,
        })
    }
}

mod copy;
mod record;
mod trash;
mod undo;
