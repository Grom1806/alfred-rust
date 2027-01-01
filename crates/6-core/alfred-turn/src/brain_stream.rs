//! Адаптер: события мозга → куски текста для `TurnEngine::run_plan`.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use alfred_claude::{BrainError, BrainEvent, CliSession, TurnStats};
use alfred_exec::CancelToken;
use alfred_plan::CUT;

/// Как часто проверяется отмена: ожидание события не длиннее этого шага.
const RECV_STEP: Duration = Duration::from_millis(250);

/// Общий предел ожидания ответа мозга по умолчанию.
const DEFAULT_DEADLINE: Duration = Duration::from_secs(60);

/// Чем закончилось чтение потока мозга.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrainOutcome {
    /// Поток ещё не закончился.
    Running,
    /// Ход закончен; в статистике вид ошибки, если она была (`error_kind`).
    Finished(TurnStats),
    /// План дописан строкой `done`, хвост хода отпущен: статистики токенов у этого хода нет.
    Ended,
    /// Процесс мозга завершился или закрыл вывод до конца хода.
    Closed,
    /// Хозяин отменил ход.
    Cancelled,
    /// Вышел общий предел ожидания.
    DeadlineExceeded,
    /// Сбой чтения событий (не закрытие процесса и не тайм-аут шага).
    Failed,
}

impl BrainOutcome {
    /// Мозг не договорил: дело не закончено, а последняя строка могла прийти не целиком.
    #[must_use]
    pub const fn is_cut(&self) -> bool {
        match self {
            Self::Finished(stats) => stats.is_error,
            Self::Closed | Self::DeadlineExceeded | Self::Failed => true,
            Self::Running | Self::Ended | Self::Cancelled => false,
        }
    }
}

/// Итератор кусков текста ответа мозга для `run_plan`.
///
/// Отдаёт `TextDelta` по мере прихода. Полный `Text` отдаётся один раз и только если
/// дельт не было совсем (иначе это дубль уже отданного). Кончается на `Done`, закрытии,
/// отмене, сбое или по общему пределу ожидания. Шаг ожидания короткий, поэтому
/// отмена замечается быстро.
pub struct BrainChunks<'a> {
    session: &'a mut CliSession,
    cancel: &'a CancelToken,
    started: Instant,
    /// Общий предел ожидания хода; можно менять до первого `next`.
    pub deadline: Duration,
    seen_delta: bool,
    /// Недописанная строка плана (после последнего перевода строки).
    tail: String,
    outcome: BrainOutcome,
    /// События, уже прочитанные заранее (спекулятивный ход): отдаются раньше живых.
    buffered: VecDeque<BrainEvent>,
}

impl<'a> BrainChunks<'a> {
    /// Читает события уже отправленного хода; предел ожидания 60 с.
    pub fn new(session: &'a mut CliSession, cancel: &'a CancelToken) -> Self {
        Self {
            session,
            cancel,
            started: Instant::now(),
            deadline: DEFAULT_DEADLINE,
            seen_delta: false,
            tail: String::new(),
            outcome: BrainOutcome::Running,
            buffered: VecDeque::new(),
        }
    }

    /// То же, но сначала отдаёт уже накопленные события хода, затем читает живые.
    pub fn with_buffered(
        session: &'a mut CliSession,
        cancel: &'a CancelToken,
        buffered: Vec<BrainEvent>,
    ) -> Self {
        let mut chunks = Self::new(session, cancel);
        chunks.buffered = buffered.into();
        chunks
    }

    /// Итог чтения; до конца потока это [`BrainOutcome::Running`].
    #[must_use]
    pub fn outcome(&self) -> BrainOutcome {
        self.outcome
    }

    /// Дочитывает хвост хода без выдачи текста.
    ///
    /// Нужна, когда план остановился раньше мозга (`done`, отказ защиты): иначе
    /// невычитанные события этого хода достались бы следующему ходу тёплой сессии.
    pub fn finish(&mut self) -> BrainOutcome {
        while self.next().is_some() {}
        self.outcome
    }

    /// Выбор шага: событие, которое сразу даёт кусок, или `None` и продолжение цикла.
    fn on_event(&mut self, event: BrainEvent) -> Option<Box<str>> {
        match event {
            BrainEvent::TextDelta(t) => {
                self.seen_delta = true;
                match t.rfind('\n') {
                    Some(i) => t[i + 1..].clone_into(&mut self.tail),
                    None => self.tail.push_str(&t),
                }
                Some(t.into_boxed_str())
            }
            // Текстовый блок закончен, а в хвосте ровно `done` без перевода строки: строка
            // дописана, ждать конца потока (`result`) незачем. Любой другой хвост не трогаем:
            // недописанное действие не исполняется.
            BrainEvent::Text(_)
                if self.seen_delta && self.tail.trim().eq_ignore_ascii_case("done") =>
            {
                self.tail.clear();
                Some("\n".into())
            }
            BrainEvent::Text(t) if !self.seen_delta => Some(t.into_boxed_str()),
            BrainEvent::Done(stats) => {
                self.outcome = BrainOutcome::Finished(stats);
                None
            }
            BrainEvent::Closed => {
                self.outcome = BrainOutcome::Closed;
                None
            }
            // Готовность, инструменты, дубль текста и битые строки плану не нужны.
            _ => None,
        }
    }
}

impl Iterator for BrainChunks<'_> {
    type Item = Box<str>;

    fn next(&mut self) -> Option<Box<str>> {
        while self.outcome == BrainOutcome::Running {
            if self.cancel.is_cancelled() {
                self.outcome = BrainOutcome::Cancelled;
                break;
            }
            let Some(left) = self.deadline.checked_sub(self.started.elapsed()) else {
                self.outcome = BrainOutcome::DeadlineExceeded;
                break;
            };
            if let Some(event) = self.buffered.pop_front() {
                if let Some(chunk) = self.on_event(event) {
                    return Some(chunk);
                }
                continue;
            }
            match self.session.recv_timeout(left.min(RECV_STEP)) {
                Ok(event) => {
                    if let Some(chunk) = self.on_event(event) {
                        return Some(chunk);
                    }
                }
                Err(BrainError::Timeout) => {}
                Err(BrainError::ProcessExited { .. }) => self.outcome = BrainOutcome::Closed,
                Err(_) => self.outcome = BrainOutcome::Failed,
            }
        }
        // Ответ оборван, а последняя строка недописана: её начало исполнять нельзя.
        if self.outcome.is_cut() && !self.tail.is_empty() {
            self.tail.clear();
            return Some(CUT.into());
        }
        None
    }
}
