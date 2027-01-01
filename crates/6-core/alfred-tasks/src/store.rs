//! Журнал задач: JSONL, только дописывание; каждая запись сбрасывается на диск до действия.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::task::{NewTask, Step, StepState, Task, TaskId, TaskState};

const FILE: &str = "tasks.jsonl";

/// Ошибка хранилища.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// Ввод-вывод.
    #[error("ошибка ввода-вывода: {0}")]
    Io(#[from] io::Error),
    /// Запись не сериализуется.
    #[error("не удалось закодировать запись: {0}")]
    Encode(#[from] serde_json::Error),
    /// Нет такой задачи.
    #[error("нет такой задачи")]
    NoTask,
}

#[derive(Debug, Serialize, Deserialize)]
enum Record {
    Created(Task),
    State {
        id: TaskId,
        state: TaskState,
        cursor: usize,
    },
    Step {
        id: TaskId,
        idx: usize,
        state: StepState,
        attempts: u32,
        code: Option<u16>,
    },
    Reset(TaskId),
    /// Цикл повторяющейся задачи закончен: шаги в «не начат», указатель в начало и новое
    /// состояние (срок следующего запуска) одной записью. Сбой между сбросом и сроком иначе
    /// оставил бы задачу «в работе» с чистыми шагами, и цикл повторился бы сразу.
    Rearm {
        id: TaskId,
        state: TaskState,
    },
    /// Итог шага вместе с новым состоянием задачи и указателем: одна запись, поэтому сбой
    /// не оставит «шаг сделан, а указатель старый».
    Finish {
        id: TaskId,
        idx: usize,
        step: StepState,
        attempts: u32,
        code: Option<u16>,
        state: TaskState,
        cursor: usize,
    },
}

/// Хранилище задач: состояние в памяти плюс журнал на диске.
#[derive(Debug)]
pub struct TaskStore {
    path: PathBuf,
    file: File,
    tasks: BTreeMap<TaskId, Task>,
    next_id: u64,
    lines: usize,
}

impl TaskStore {
    /// Открыть (создав каталог) и восстановить состояние из журнала. Битая последняя
    /// строка (обрыв записи при сбое) пропускается.
    pub fn open(dir: &Path) -> Result<Self, StoreError> {
        fs::create_dir_all(dir)?;
        let path = dir.join(FILE);
        let mut tasks = BTreeMap::new();
        let mut lines = 0;
        if let Ok(f) = File::open(&path) {
            for line in BufReader::new(f).lines() {
                let line = line?;
                if let Ok(rec) = serde_json::from_str::<Record>(&line) {
                    apply(&mut tasks, rec);
                    lines += 1;
                }
            }
        }
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let next_id = tasks.keys().next_back().map_or(1, |id| id.0 + 1);
        Ok(Self {
            path,
            file,
            tasks,
            next_id,
            lines,
        })
    }

    /// Все задачи.
    pub fn tasks(&self) -> impl Iterator<Item = &Task> {
        self.tasks.values()
    }

    /// Задача по номеру.
    pub fn get(&self, id: TaskId) -> Option<&Task> {
        self.tasks.get(&id)
    }

    /// Записано строк в журнале (для решения о сжатии).
    pub fn journal_lines(&self) -> usize {
        self.lines
    }

    /// Создать задачу в состоянии `state`.
    pub fn create(
        &mut self,
        new: NewTask,
        created: i64,
        state: TaskState,
    ) -> Result<TaskId, StoreError> {
        let id = TaskId(self.next_id);
        let task = Task {
            id,
            title: new.title,
            created,
            state,
            steps: new.steps,
            cursor: 0,
            schedule: new.schedule,
            owner_visible_progress: new.owner_visible_progress,
        };
        self.commit(Record::Created(task))?;
        self.next_id += 1;
        Ok(id)
    }

    /// Сменить состояние и указатель шага.
    pub fn set_state(
        &mut self,
        id: TaskId,
        state: TaskState,
        cursor: usize,
    ) -> Result<(), StoreError> {
        self.require(id)?;
        self.commit(Record::State { id, state, cursor })
    }

    /// Сменить состояние шага (запись намерения: `StepState::Running`).
    pub fn set_step(
        &mut self,
        id: TaskId,
        idx: usize,
        state: StepState,
        attempts: u32,
        code: Option<u16>,
    ) -> Result<(), StoreError> {
        let ok = self.tasks.get(&id).is_some_and(|t| idx < t.steps.len());
        if !ok {
            return Err(StoreError::NoTask);
        }
        self.commit(Record::Step {
            id,
            idx,
            state,
            attempts,
            code,
        })
    }

    /// Записать итог шага, состояние задачи и указатель одной записью.
    #[allow(clippy::too_many_arguments)]
    pub fn finish_step(
        &mut self,
        id: TaskId,
        idx: usize,
        step: StepState,
        attempts: u32,
        code: Option<u16>,
        state: TaskState,
        cursor: usize,
    ) -> Result<(), StoreError> {
        let ok = self.tasks.get(&id).is_some_and(|t| idx < t.steps.len());
        if !ok {
            return Err(StoreError::NoTask);
        }
        self.commit(Record::Finish {
            id,
            idx,
            step,
            attempts,
            code,
            state,
            cursor,
        })
    }

    /// Сбросить все шаги в «не начат» и указатель в начало (для повторяющихся).
    pub fn reset(&mut self, id: TaskId) -> Result<(), StoreError> {
        self.require(id)?;
        self.commit(Record::Reset(id))
    }

    /// Закончить цикл повторяющейся задачи: сброс шагов, указатель в начало и срок следующего
    /// запуска - одной записью на диск (метка «цикл выполнен» не отделима от следующего срока).
    pub fn rearm(&mut self, id: TaskId, state: TaskState) -> Result<(), StoreError> {
        self.require(id)?;
        self.commit(Record::Rearm { id, state })
    }

    /// Сжать журнал: одна запись на живую задачу, завершённые и отменённые убираются.
    /// Пишется во временный файл и подменяется целиком, поэтому сбой не теряет журнал.
    pub fn compact(&mut self) -> Result<(), StoreError> {
        self.tasks.retain(|_, t| !t.is_terminal());
        let tmp = self.path.with_extension("jsonl.tmp");
        let mut out = File::create(&tmp)?;
        for t in self.tasks.values() {
            let mut line = serde_json::to_vec(&Record::Created(t.clone()))?;
            line.push(b'\n');
            out.write_all(&line)?;
        }
        out.sync_all()?;
        drop(out);
        fs::rename(&tmp, &self.path)?;
        self.file = OpenOptions::new().append(true).open(&self.path)?;
        self.lines = self.tasks.len();
        Ok(())
    }

    fn require(&self, id: TaskId) -> Result<(), StoreError> {
        if self.tasks.contains_key(&id) {
            Ok(())
        } else {
            Err(StoreError::NoTask)
        }
    }

    /// Дописать запись, сбросить на диск и только потом применить в памяти.
    fn commit(&mut self, rec: Record) -> Result<(), StoreError> {
        let mut line = serde_json::to_vec(&rec)?;
        line.push(b'\n');
        self.file.write_all(&line)?;
        self.file.sync_data()?;
        self.lines += 1;
        apply(&mut self.tasks, rec);
        Ok(())
    }
}

fn apply(tasks: &mut BTreeMap<TaskId, Task>, rec: Record) {
    match rec {
        Record::Created(t) => {
            tasks.insert(t.id, t);
        }
        Record::State { id, state, cursor } => {
            if let Some(t) = tasks.get_mut(&id) {
                t.state = state;
                t.cursor = cursor;
            }
        }
        Record::Step {
            id,
            idx,
            state,
            attempts,
            code,
        } => {
            if let Some(s) = tasks.get_mut(&id).and_then(|t| t.steps.get_mut(idx)) {
                s.state = state;
                s.attempts = attempts;
                s.result_summary_code = code;
            }
        }
        Record::Finish {
            id,
            idx,
            step,
            attempts,
            code,
            state,
            cursor,
        } => {
            apply(
                tasks,
                Record::Step {
                    id,
                    idx,
                    state: step,
                    attempts,
                    code,
                },
            );
            apply(tasks, Record::State { id, state, cursor });
        }
        Record::Reset(id) => {
            if let Some(t) = tasks.get_mut(&id) {
                t.cursor = 0;
                for s in &mut t.steps {
                    *s = Step::new(s.line.as_str(), s.idempotent);
                }
            }
        }
        Record::Rearm { id, state } => {
            apply(tasks, Record::Reset(id));
            apply(
                tasks,
                Record::State {
                    id,
                    state,
                    cursor: 0,
                },
            );
        }
    }
}

#[cfg(test)]
pub(crate) fn temp_dir(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "alfred-tasks-{tag}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&d);
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::WaitFor;

    #[test]
    fn replay_restores_state() {
        let dir = temp_dir("replay");
        let id = {
            let mut s = TaskStore::open(&dir).unwrap();
            let id = s
                .create(
                    NewTask::new("секрет", None).step("say привет", true),
                    10,
                    TaskState::Pending,
                )
                .unwrap();
            s.set_step(id, 0, StepState::Running, 1, None).unwrap();
            s.set_state(id, TaskState::Waiting(WaitFor::Owner), 0)
                .unwrap();
            id
        };
        let s = TaskStore::open(&dir).unwrap();
        let t = s.get(id).unwrap();
        assert_eq!(t.steps[0].state, StepState::Running);
        assert_eq!(t.state, TaskState::Waiting(WaitFor::Owner));
        assert_eq!(t.title.as_str(), "секрет");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn torn_last_line_is_skipped() {
        let dir = temp_dir("torn");
        {
            let mut s = TaskStore::open(&dir).unwrap();
            s.create(NewTask::new("a", None), 1, TaskState::Pending)
                .unwrap();
        }
        let mut f = OpenOptions::new()
            .append(true)
            .open(dir.join(FILE))
            .unwrap();
        f.write_all(b"{\"State\":{\"id\":1,\"sta").unwrap();
        let s = TaskStore::open(&dir).unwrap();
        assert_eq!(s.tasks().count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compaction_drops_finished_and_shrinks() {
        let dir = temp_dir("compact");
        let mut s = TaskStore::open(&dir).unwrap();
        let a = s
            .create(
                NewTask::new("a", None).step("done", true),
                1,
                TaskState::Pending,
            )
            .unwrap();
        let b = s
            .create(
                NewTask::new("b", None).step("done", true),
                1,
                TaskState::Pending,
            )
            .unwrap();
        for i in 0..20 {
            s.set_step(a, 0, StepState::Running, i, None).unwrap();
        }
        s.set_state(a, TaskState::Done, 1).unwrap();
        let before = s.journal_lines();
        s.compact().unwrap();
        assert!(s.journal_lines() < before);
        assert!(s.get(a).is_none());
        // после сжатия дописывание продолжает работать, а номера не повторяются
        s.set_state(b, TaskState::Paused, 0).unwrap();
        let c = s
            .create(NewTask::new("c", None), 2, TaskState::Pending)
            .unwrap();
        drop(s);
        let s = TaskStore::open(&dir).unwrap();
        assert_eq!(s.get(b).unwrap().state, TaskState::Paused);
        assert!(s.get(c).is_some());
        assert!(c > b);
        let _ = fs::remove_dir_all(&dir);
    }
}
