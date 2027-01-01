//! Большие дела: разложить, переименовать, скопировать файлы папки или собрать из них таблицу.

use std::path::{Path, PathBuf};
use std::sync::PoisonError;
use std::time::{Duration, Instant};

use alfred_domain::{BinSet, EachRule, EachWork, Target};
use alfred_exec::{
    CancelToken, EachDone, EachTold, EachVerb, ForeignText, HandsError, UndoFn, names_passwords,
};
use alfred_files::{EachJob, EachLog, Item, Moment, Pattern, Scope, Shell, Undo, Which};
use alfred_pdf::{Answer, Job, Taken};

use super::origin::Origin;
use super::pdf::is_paper;
use super::words::{is_here, map_err};
use super::{FsHands, NAME_CHARS};

/// Столько документов читается ради одной таблицы.
const MAX_PAPERS: usize = 200;
/// Дольше документы не читаются: остальное называется числом.
const READ_LIMIT: Duration = Duration::from_mins(2);
/// Столько снимков смотрит один помощник: упадёт на битом, остальные не пострадают.
const PHOTOS: usize = 200;

const NOTHING: HandsError =
    HandsError::Failed("в этой папке ничего не подошло под условие, файлы не тронул");
const NO_PAPERS: HandsError = HandsError::Failed("в этой папке нет документов, которые я читаю");
const MANY_PAPERS: HandsError =
    HandsError::Failed("документов больше двухсот, за один раз столько не читаю: сузьте условие");
const NO_LABELS: HandsError = HandsError::Failed(
    "ни в одном документе нет таких подписей: прочитайте один и возьмите подписи оттуда",
);
const COUNT_GONE: HandsError =
    HandsError::Failed("этот список уже устарел, ничего не тронул: повторите просьбу");
/// Столько счётов для Корзины ждут «да» хозяина.
const BIN_SETS: usize = 4;
/// Столько имён звучит перед Корзиной.
const BIN_NAMES: usize = 10;
const NO_TABLE: HandsError = HandsError::Failed("таблица не собралась");

/// Последнее большое дело: чем сверить «готово».
pub(super) struct Last {
    places: Vec<PathBuf>,
    /// Файлы должны были уйти со своих мест, а не лечь на них.
    gone: bool,
    failed: usize,
}

const fn moment(at: Taken) -> Moment {
    Moment {
        year: at.year,
        month: at.month,
        day: at.day,
        hour: at.hour,
        minute: at.minute,
        second: at.second,
    }
}

/// Имена перед Корзиной: «Вот они: setup.exe, zoom.msi и ещё 4.»
fn names_for_bin(names: &[String]) -> ForeignText {
    let first: Vec<_> = names.iter().take(BIN_NAMES).map(|n| short(n)).collect();
    let more = match names.len() - first.len() {
        0 => String::new(),
        n => format!(" и ещё {n}"),
    };
    let them = if names.len() == 1 {
        "Вот он"
    } else {
        "Вот они"
    };
    ForeignText::new(format!("{them}: {}{more}.", first.join(", ")))
}

fn short(name: &str) -> Box<str> {
    let mut cut: String = name.chars().take(NAME_CHARS).collect();
    if cut.len() < name.len() {
        cut.push('…');
    }
    cut.into()
}

impl<S: Shell + Send + Sync + 'static> FsHands<S> {
    pub(super) fn each_job(
        &self,
        rule: &EachRule,
        cancel: &CancelToken,
    ) -> Result<EachDone, HandsError> {
        if let Some(set) = rule.binning() {
            return self.bin_agreed(set, cancel);
        }
        let folder = rule.folder.as_str().trim();
        let dir = self.which_folder(folder)?;
        if rule.counts_only() {
            return self.count_for_bin(&dir, rule.which.as_str());
        }
        // Папка перед хозяином бывает и вне известных: системные защита не пустит.
        let scope = if is_here(folder) {
            Scope::Explicit
        } else {
            self.reach(None, &dir)?
        };
        let which = Which::parse(rule.which.as_str()).map_err(|e| map_err(&e))?;
        let picked = self
            .ops
            .pick_each(&dir, &which, scope)
            .map_err(|e| map_err(&e))?;
        let (items, skipped) = (picked.items, picked.skipped);
        if items.is_empty() {
            return Err(NOTHING);
        }
        let (job, pattern) = match &rule.work {
            EachWork::Move(p) => (EachJob::Move, p),
            EachWork::Copy(p) => (EachJob::Copy, p),
            EachWork::Rename(p) => (EachJob::Rename, p),
            EachWork::Table { name, columns } => {
                return self.each_table((&dir, scope), items, skipped, (name, columns), cancel);
            }
            EachWork::Recycle(_) => return Err(COUNT_GONE),
        };
        self.each_file(
            (&dir, scope),
            items,
            skipped,
            (job, pattern.as_str()),
            cancel,
        )
    }

    /// Что ушло бы в Корзину. Список остаётся здесь до «да» хозяина.
    fn count_for_bin(&self, dir: &Path, which: &str) -> Result<EachDone, HandsError> {
        let which = Which::parse(which).map_err(|e| map_err(&e))?;
        let counted = self
            .ops
            .count_for_bin(dir, which)
            .map_err(|e| map_err(&e))?;
        let names = counted.names();
        if names.is_empty() {
            return Err(NOTHING);
        }
        let mut told = EachTold {
            total: names.len(),
            skipped: counted.skipped,
            names: names_for_bin(&names),
            ..EachTold::new(EachVerb::Binned)
        };
        let mut sets = self.bin_sets.lock().unwrap_or_else(PoisonError::into_inner);
        let id = sets.last().map_or(1, |(id, _)| id.wrapping_add(1));
        told.waits = Some(BinSet {
            id,
            files: names.len(),
            bytes: counted.bytes,
        });
        if sets.len() >= BIN_SETS {
            sets.remove(0);
        }
        sets.push((id, counted));
        drop(sets);
        // Пока не убрано, «готово» этим делом не доказать.
        self.keep_last(Vec::new(), names.len());
        Ok(EachDone { told, undo: None })
    }

    /// «Да» сказано: уходит ровно посчитанное, и только один раз.
    fn bin_agreed(&self, set: BinSet, cancel: &CancelToken) -> Result<EachDone, HandsError> {
        let mut sets = self.bin_sets.lock().unwrap_or_else(PoisonError::into_inner);
        let at = sets.iter().position(|(id, counted)| {
            (*id, counted.names().len(), counted.bytes) == (set.id, set.files, set.bytes)
        });
        let (_, counted) = sets.remove(at.ok_or(COUNT_GONE)?);
        drop(sets);
        let done = self.ops.bin_counted(&counted, &|| cancel.is_cancelled());
        let told = EachTold {
            total: set.files,
            done: done.gone.len(),
            changed: done.changed,
            failed: done.failed,
            skipped: counted.skipped,
            left: done.left,
            stopped: done.left > 0 && cancel.is_cancelled(),
            ..EachTold::new(EachVerb::Binned)
        };
        let mut last = self
            .each_last
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *last = Some(Last {
            failed: told.changed + told.failed + told.left,
            gone: true,
            places: done.gone,
        });
        drop(last);
        let _ = self.index.rebuild();
        Ok(EachDone {
            told,
            undo: self.back(done.undo),
        })
    }

    fn each_file(
        &self,
        (dir, scope): (&Path, Scope),
        mut items: Vec<Item>,
        skipped: usize,
        (job, pattern): (EachJob, &str),
        cancel: &CancelToken,
    ) -> Result<EachDone, HandsError> {
        let verb = match job {
            EachJob::Move => EachVerb::Moved,
            EachJob::Copy => EachVerb::Copied,
            EachJob::Rename => EachVerb::Renamed,
        };
        let (base, pattern) = if job == EachJob::Rename {
            (dir.to_path_buf(), pattern)
        } else {
            self.each_base(dir, pattern)
        };
        let pattern = Pattern::parse(pattern).map_err(|e| map_err(&e))?;
        let mut told = EachTold {
            total: items.len(),
            skipped,
            ..EachTold::new(verb)
        };
        if pattern.wants_taken() {
            self.dates(&mut items, cancel);
        }
        if cancel.is_cancelled() {
            told.stopped = true;
            return Ok(EachDone { told, undo: None });
        }
        let stop = || cancel.is_cancelled();
        let (done, log) = self
            .ops
            .run_each(
                &items,
                (job, &pattern),
                (&base, scope),
                &self.each_log,
                &stop,
            )
            .map_err(|e| map_err(&e))?;
        told.done = done.done;
        told.ready = done.ready;
        told.undated = done.undated;
        told.failed = done.failed;
        told.twins = done.twins;
        told.left = done.left;
        told.stopped = done.left > 0 && cancel.is_cancelled();
        told.example = done.example.map(|(was, now)| (short(&was), short(&now)));
        self.keep_last(done.places, done.failed + done.left);
        let _ = self.index.rebuild();
        Ok(EachDone {
            told,
            undo: self.back_with_log(done.undo, log),
        })
    }

    /// Откуда считаются папки образца: «документы/счета» ведёт в «Документы», остальное внутрь
    /// самой папки. Готовая подпапка с таким именем важнее известной.
    fn each_base<'a>(&self, dir: &Path, pattern: &'a str) -> (PathBuf, &'a str) {
        let inside = (dir.to_path_buf(), pattern);
        let (first, rest) = pattern.split_once(['/', '\\']).unwrap_or((pattern, ""));
        if rest.trim().is_empty() || dir.join(first.trim()).is_dir() {
            return inside;
        }
        match self.known(first.trim()) {
            Some(Ok(known)) if known != dir => (known, rest),
            _ => inside,
        }
    }

    /// Даты съёмки из самих снимков. Читает их помощник: битый снимок уронит его, а не Альфреда.
    fn dates(&self, items: &mut [Item], cancel: &CancelToken) {
        let started = Instant::now();
        let stop = || cancel.is_cancelled() || started.elapsed() > READ_LIMIT;
        for part in items.chunks_mut(PHOTOS) {
            self.dates_of(part, &stop);
        }
    }

    fn dates_of(&self, items: &mut [Item], stop: &dyn Fn() -> bool) {
        if stop() {
            return;
        }
        let paths = items.iter().map(|i| i.path.clone()).collect();
        match (self.pdf_work)(&Job::Taken(paths), stop) {
            Some(Answer::Taken(days)) => {
                for (item, day) in items.iter_mut().zip(days) {
                    item.taken = day.map(moment);
                }
            }
            // Один из них ломает помощника: ищем его пополам.
            Some(_) if items.len() > 1 => {
                let (a, b) = items.split_at_mut(items.len() / 2);
                self.dates_of(a, stop);
                self.dates_of(b, stop);
            }
            _ => {}
        }
    }

    fn each_table(
        &self,
        (dir, scope): (&Path, Scope),
        items: Vec<Item>,
        mut skipped: usize,
        (name, columns): (&Target, &[(Target, Target)]),
        cancel: &CancelToken,
    ) -> Result<EachDone, HandsError> {
        let mut papers: Vec<PathBuf> = items.into_iter().map(|i| i.path).collect();
        papers.retain(|p| is_paper(p));
        let all = papers.len();
        papers.retain(|p| !names_passwords(&file_name(p)));
        skipped += all - papers.len();
        match papers.len() {
            0 => return Err(NO_PAPERS),
            n if n > MAX_PAPERS => return Err(MANY_PAPERS),
            _ => {}
        }
        let mut told = EachTold {
            total: papers.len(),
            skipped,
            ..EachTold::new(EachVerb::Tabled)
        };
        let mut rows = Vec::with_capacity(papers.len());
        let mut found = false;
        let started = Instant::now();
        for paper in &papers {
            if started.elapsed() > READ_LIMIT {
                break;
            }
            let answer = (self.pdf_work)(&Job::Read(paper.clone()), &|| cancel.is_cancelled());
            let mut row = vec![file_name(paper)];
            match answer {
                None => {
                    told.stopped = true;
                    told.left = papers.len();
                    return Ok(EachDone { told, undo: None });
                }
                Some(Answer::Text(text)) if !text.parts.iter().all(String::is_empty) => {
                    let label = |(_, label): &(_, Target)| alfred_pdf::pull(&text, label.as_str());
                    let pulled: Vec<_> = columns.iter().map(label).collect();
                    told.blank += usize::from(pulled.iter().any(|p| p.value.is_empty()));
                    told.unsure += usize::from(pulled.iter().any(|p| p.several));
                    found |= pulled.iter().any(|p| !p.value.is_empty());
                    row.extend(pulled.into_iter().map(|p| p.value));
                    told.done += 1;
                }
                // Скан, битый или под паролем: строка остаётся, чтобы было видно, чего нет.
                Some(_) => told.failed += 1,
            }
            rows.push(row);
        }
        if !found {
            return Err(NO_LABELS);
        }
        told.left = papers.len() - rows.len();
        let named = columns.iter().map(|(name, _)| name.as_str().to_owned());
        let header: Vec<String> = std::iter::once("Файл".to_owned()).chain(named).collect();
        let bytes = alfred_pdf::table(&header, &rows).ok_or(NO_TABLE)?;
        // Таблица из скачанного остаётся скачанной: закрытое для чтения не откроется через неё.
        let origin = Origin::of(papers.iter().map(PathBuf::as_path));
        let done = self
            .ops
            .write_book(dir, name.as_str(), &bytes, origin.mark().as_deref(), scope)
            .map_err(|e| map_err(&e))?;
        self.remember(name.as_str(), &done.path);
        self.keep_last(vec![done.path.clone()], told.failed + told.left);
        let made = self.finish(&done);
        told.table = Some(made.name);
        Ok(EachDone {
            told,
            undo: made.undo,
        })
    }

    fn keep_last(&self, places: Vec<PathBuf>, failed: usize) {
        let mut last = self
            .each_last
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *last = Some(Last {
            places,
            gone: false,
            failed,
        });
    }

    /// Сверить последнее дело с диском: пусто, если всё на месте.
    pub(super) fn each_check(&self) -> Option<String> {
        let last = self
            .each_last
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let last = last.as_ref()?;
        let wrong = |p: &&PathBuf| p.is_file() == last.gone;
        let gone = last.places.iter().filter(wrong).count();
        Some(match gone + last.failed {
            0 => String::new(),
            n => format!("{n} not done"),
        })
    }

    /// Откат, после которого запись о прежних именах больше не нужна.
    fn back_with_log(&self, undo: Undo, log: Option<PathBuf>) -> Option<UndoFn> {
        let back = self.back(undo)?;
        Some(Box::new(move || {
            let done = back()?;
            if let Some(log) = log {
                EachLog::forget(&log);
            }
            Ok(done)
        }))
    }

    /// Дело прошлого запуска по записи на диске.
    pub(super) fn each_left(&self) -> Option<(usize, UndoFn)> {
        let (log, undo) = self.each_log.last()?;
        let Undo::Sorted { steps, .. } = &undo else {
            return None;
        };
        let moved = |u: &&Undo| matches!(u, Undo::Moved { .. });
        let files = steps.iter().filter(moved).count();
        Some((files, self.back_with_log(undo, Some(log))?))
    }
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}
