//! Исполнение плана: шаг за шагом, между шагами «стоп».

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::log::EachLog;
use super::plan::{Plan, Step};
use super::{EachDone, EachJob, Item, Pattern};
use crate::error::FilesError;
use crate::ops::{FileOps, Undo, copy_whole, mark, moved, stamps, stat};
use crate::pathutil::{fs_path, unique_in};
use crate::safety::{Role, Scope};
use crate::shell::{Shell, move_path};
use crate::tidy::busy;

/// Дольше дело не идёт: остальное называется числом.
const LIMIT: Duration = Duration::from_mins(2);
const NOT_KEPT: FilesError =
    FilesError::Rule("не смог записать прежние имена на диск, поэтому ничего не тронул");

/// Как хозяин увидит новое место: имя, а у разложенного ещё и папка.
fn shown(step: &Step, base: &Path, rename: bool) -> Option<(String, String)> {
    let name = |p: &Path| Some(p.file_name()?.to_string_lossy().into_owned());
    let to = if rename {
        name(&step.to)?
    } else {
        let rest = step.to.strip_prefix(base).ok()?;
        rest.to_string_lossy().into_owned()
    };
    Some((name(&step.from)?, to))
}

impl<S: Shell> FileOps<S> {
    /// Сделать одно и то же с отобранными файлами. `base`: папка, от которой считается образец.
    /// Шаги ложатся в `log` до первого переноса; без записи не переносится ничего.
    ///
    /// # Errors
    /// Образец даёт недопустимые имена, защита отказала, прежние имена не записались. Тогда ничего
    /// не тронуто; сбой на одном файле остальных не бросает и виден в счёте.
    pub fn run_each(
        &self,
        items: &[Item],
        (job, pattern): (EachJob, &Pattern),
        (base, scope): (&Path, Scope),
        log: &EachLog,
        stop: &dyn Fn() -> bool,
    ) -> Result<(EachDone, Option<PathBuf>), FilesError> {
        let base = self.dest_dir(base, scope)?;
        let plan = Plan::new(items, job, pattern, &base)?;
        for step in &plan.steps {
            if job != EachJob::Copy {
                self.guard().check(&step.from, scope, Role::Subject)?;
            }
            self.guard().check(&step.to, scope, Role::Destination)?;
        }
        self.run_plan(&plan, job, (&base, scope), log, stop)
    }

    /// Исполнить готовый план.
    pub(super) fn run_plan(
        &self,
        plan: &Plan,
        job: EachJob,
        (base, scope): (&Path, Scope),
        log: &EachLog,
        stop: &dyn Fn() -> bool,
    ) -> Result<(EachDone, Option<PathBuf>), FilesError> {
        let mut run = Run {
            done: EachDone {
                done: 0,
                ready: plan.ready,
                undated: plan.undated,
                failed: 0,
                twins: plan.twins,
                left: 0,
                example: None,
                places: Vec::new(),
                undo: Undo::Nothing,
            },
            undo: Vec::new(),
        };
        if plan.steps.is_empty() {
            return Ok((run.done, None));
        }
        let mut kept = None;
        let mut writing = None;
        if job != EachJob::Copy {
            let (path, file) = log.begin(&with_marks(plan)).map_err(|_| NOT_KEPT)?;
            kept = Some(path);
            writing = Some(file);
        }
        for (i, dir) in plan.dirs.iter().enumerate() {
            // Не создалась: её файлы не переедут, и счёт это покажет.
            if std::fs::create_dir(fs_path(dir)).is_ok() {
                run.undo.push(Undo::CreatedDir { path: dir.clone() });
                let _ = writing.as_mut().map(|w| w.done(i));
            }
        }
        let started = Instant::now();
        let mut hop: Option<&Path> = None;
        let mut home: Option<&Path> = None;
        for (i, step) in plan.steps.iter().enumerate() {
            // Пока файл под временным именем, круг доводится до конца.
            if hop.is_none() && (stop() || started.elapsed() > LIMIT) {
                run.done.left = plan.steps[i..].iter().filter(|s| !s.hop).count();
                break;
            }
            let landing = hop == Some(step.from.as_path());
            let undo = self.one(step, job, scope);
            if undo.is_ok() {
                let _ = writing.as_mut().map(|w| w.done(plan.dirs.len() + i));
            }
            if step.hop {
                // Имя занял чужой файл: дальше по кругу он не наш.
                hop = undo.is_ok().then_some(step.to.as_path());
                home = Some(step.from.as_path());
            } else if landing {
                hop = None;
                if let Some(home) = home.filter(|_| undo.is_err()) {
                    run.bring_back(&step.from, home);
                }
            }
            let ours = undo.is_ok();
            run.count(
                step,
                undo,
                shown(step, base, job == EachJob::Rename),
                landing,
            );
            if step.hop && !ours {
                run.done.left = plan.steps[i + 1..].iter().filter(|s| !s.hop).count();
                break;
            }
        }
        if !run.undo.is_empty() {
            run.done.undo = Undo::Sorted {
                dir: base.to_path_buf(),
                steps: run.undo,
            };
        }
        Ok((run.done, kept))
    }

    /// Один перенос на точное место: занято оно или файл держит программа, значит не вышло.
    fn one(&self, step: &Step, job: EachJob, scope: Scope) -> Result<Undo, FilesError> {
        let (from, to) = (&step.from, &step.to);
        let dir = to.parent().ok_or(FilesError::NotFound)?;
        self.dest_dir(dir, scope)?;
        if job == EachJob::Copy {
            if stat(to).is_ok() {
                return Err(FilesError::InvalidName);
            }
            copy_whole(from, to)?;
            return Ok(Undo::Copied {
                created: to.clone(),
                stamps: stamps(to)?,
            });
        }
        if busy(from) {
            return Err(FilesError::NotFound);
        }
        move_path(from, to)?;
        let place = |p: &Path| p.to_string_lossy().to_lowercase();
        // Сменился один регистр букв: на Windows это то же самое место.
        if place(from) != place(to) {
            moved(from, to)?;
        }
        Ok(Undo::Moved {
            from: from.clone(),
            to: to.clone(),
            mark: mark(to),
        })
    }
}

/// Все шаги для записи на диск. Отпечатки снимаются до переноса: он их не меняет.
fn with_marks(plan: &Plan) -> Vec<Undo> {
    let dirs = plan.dirs.iter();
    let mut all: Vec<Undo> = dirs
        .map(|path| Undo::CreatedDir { path: path.clone() })
        .collect();
    let mut hop: Option<&Step> = None;
    for step in &plan.steps {
        // Под временным именем ещё никого нет: это тот, кто под него уйдёт.
        let now = match hop {
            Some(first) if first.to == step.from => &first.from,
            _ => &step.from,
        };
        all.push(Undo::Moved {
            from: step.from.clone(),
            to: step.to.clone(),
            mark: mark(now),
        });
        if step.hop {
            hop = Some(step);
        }
    }
    all
}

struct Run {
    done: EachDone,
    undo: Vec<Undo>,
}

impl Run {
    /// Новое место не освободилось: файл держит другая программа. Под временным именем хозяин свой
    /// файл не нашёл бы, поэтому тот получает прежнее имя, а если оно уже отдано, то с номером.
    fn bring_back(&mut self, hop: &Path, home: &Path) {
        let back = home.parent().zip(home.file_name());
        let back = back.and_then(|(dir, name)| unique_in(dir, &name.to_string_lossy(), false).ok());
        let Some(back) = back.filter(|back| move_path(hop, back).is_ok()) else {
            return;
        };
        let hopped = |u: &Undo| matches!(u, Undo::Moved { to, .. } if to == hop);
        let Some(at) = self.undo.iter().rposition(hopped) else {
            return;
        };
        if back == home {
            self.undo.remove(at);
        } else {
            self.undo[at] = Undo::Moved {
                from: home.to_path_buf(),
                mark: mark(&back),
                to: back,
            };
        }
    }

    fn count(
        &mut self,
        step: &Step,
        undo: Result<Undo, FilesError>,
        shown: Option<(String, String)>,
        landing: bool,
    ) {
        match undo {
            Ok(undo) => {
                self.undo.push(undo);
                if step.hop {
                    return;
                }
                self.done.done += 1;
                self.done.places.push(step.to.clone());
                if !landing && self.done.example.is_none() {
                    self.done.example = shown;
                }
            }
            Err(_) => self.done.failed += usize::from(!step.hop),
        }
    }
}
