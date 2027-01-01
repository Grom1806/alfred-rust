//! Адаптер: события любого мозга (`alfred_brains::Brain`) → куски текста для `run_plan`.
//!
//! Повторяет `alfred_turn::BrainChunks`, но читает не `CliSession`, а типаж мозга, то есть
//! и маршрутизатор: строка плана исполняется, как только дописана, откуда бы ни шёл ответ.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use alfred_brains::Brain as Model;
use alfred_claude::BrainEvent;
use alfred_domain::TurnEvent;
use alfred_turn::{BrainOutcome, CUT, CancelToken};

/// Как часто проверяется отмена: ожидание события не длиннее этого шага.
const RECV_STEP: Duration = Duration::from_millis(250);
/// Общий предел ожидания ответа: с откатом на другого провайдера он дольше, чем у одного CLI.
const DEFAULT_DEADLINE: Duration = Duration::from_secs(60);
/// Столько мозг может думать молча, прежде чем хозяин услышит, что о нём не забыли. Обычный ответ
/// приходит за 1-2 с, а если запасного мозга нет, первого слова ждут до 50 с.
const PATIENCE: Duration = Duration::from_secs(6);
/// Потолок всего хода.
const TOTAL_CAP: Duration = Duration::from_secs(600);

/// Итератор кусков текста ответа мозга для `run_plan`.
///
/// Отдаёт `TextDelta` по мере прихода; полный `Text` только если дельт не было совсем.
/// Кончается на `Done`, закрытии, отмене или по пределу ожидания.
pub struct RouterChunks<'a> {
    model: &'a mut dyn Model,
    cancel: &'a CancelToken,
    started: Instant,
    /// Какой это круг дела и через сколько от просьбы он начался.
    pub(crate) nth: u8,
    pub(crate) at: Duration,
    /// Сколько можно молчать мозгу между кусками ответа (отсчёт с каждого полученного куска и
    /// с каждого входа в `next`: время исполнения шагов плана не считается); можно менять до
    /// первого `next`.
    pub deadline: Duration,
    /// Потолок на весь ход, с запасом для большой работы (макет с самопроверкой).
    pub cap: Duration,
    seen_delta: bool,
    /// Недописанная строка плана (после последнего перевода строки).
    tail: String,
    /// Из этого ответа план уже получил целую строку и мог её исполнить.
    whole: bool,
    /// Через сколько пришло первое слово.
    first: Option<Duration>,
    /// Сколько ждали мозг, без исполнения шагов.
    waited: Duration,
    /// Кто отвечает и сколько токенов прочитал: всего, из кэша, с записью в кэш.
    who: Option<(String, [u64; 3])>,
    /// Знаков в полученном ответе.
    letters: usize,
    /// Через сколько молчания отдать один пустой кусок.
    hush: Option<Duration>,
    outcome: BrainOutcome,
    /// События, прочитанные заранее (спекулятивный ход): отдаются раньше живых.
    buffered: VecDeque<BrainEvent>,
}

impl<'a> RouterChunks<'a> {
    /// Читает события уже начатого хода; сначала накопленные `buffered`, затем живые.
    pub fn new(
        model: &'a mut dyn Model,
        cancel: &'a CancelToken,
        mut buffered: Vec<BrainEvent>,
    ) -> Self {
        // Из накопленного ещё ничего не исполнено: ответ, который мозг начал заново, просто забыт.
        if let Some(last) = buffered.iter().rposition(|e| *e == BrainEvent::Anew) {
            buffered.drain(..=last);
        }
        Self {
            model,
            cancel,
            started: Instant::now(),
            nth: 1,
            at: Duration::ZERO,
            deadline: DEFAULT_DEADLINE,
            cap: TOTAL_CAP,
            seen_delta: false,
            tail: String::new(),
            whole: false,
            first: None,
            waited: Duration::ZERO,
            who: None,
            letters: 0,
            hush: None,
            outcome: BrainOutcome::Running,
            buffered: buffered.into(),
        }
    }

    /// Мозг долго не начинает отвечать: один раз прийти с пустым куском, чтобы было кому сказать об
    /// этом хозяину.
    pub(crate) const fn tells_silence(&mut self) {
        self.hush = Some(PATIENCE);
    }

    /// Итог чтения; до конца потока это `Running`.
    #[must_use]
    pub fn outcome(&self) -> BrainOutcome {
        self.outcome
    }

    /// Этот круг дела для журнала.
    #[must_use]
    pub fn round(&self) -> TurnEvent {
        let ms = |d: Duration| u32::try_from(d.as_millis()).unwrap_or(u32::MAX);
        let (model, tokens) = self.who.clone().map_or_else(
            || (self.model.info().name, [0; 3]),
            |(name, tokens)| (name.into(), tokens),
        );
        let [context, cached, stored] = tokens.map(|n| u32::try_from(n).unwrap_or(u32::MAX));
        TurnEvent::Round {
            n: self.nth,
            at_ms: ms(self.at),
            first_ms: self.first.map(ms),
            wait_ms: ms(self.waited),
            ms: ms(self.started.elapsed()),
            context,
            cached,
            stored,
            letters: u32::try_from(self.letters).unwrap_or(u32::MAX),
            model,
        }
    }

    /// Дочитывает хвост хода без выдачи текста: иначе он достался бы следующему ходу.
    pub fn finish(&mut self) -> BrainOutcome {
        while self.next().is_some() {}
        self.outcome
    }

    /// Отпускает хвост хода, когда план остановился раньше мозга (`done`, отказ защиты): вместо
    /// ожидания `Done` провайдер сам дочитает его перед следующим ходом. После отмены или
    /// предела ожидания хвост по-прежнему дочитывается и прерывается вызывающим (`abort_turn`).
    pub fn release(&mut self) -> BrainOutcome {
        if self.outcome == BrainOutcome::Running && !self.cancel.is_cancelled() {
            self.model.release();
            self.outcome = BrainOutcome::Ended;
            return self.outcome;
        }
        self.finish()
    }

    fn note_tail(&mut self, t: &str) {
        match t.rfind('\n') {
            Some(i) => t[i + 1..].clone_into(&mut self.tail),
            None => self.tail.push_str(t),
        }
    }

    fn on_event(&mut self, event: BrainEvent) -> Option<Box<str>> {
        if matches!(event, BrainEvent::TextDelta(_) | BrainEvent::Text(_)) {
            self.first.get_or_insert_with(|| self.started.elapsed());
        }
        match event {
            BrainEvent::Started {
                model,
                context_tokens,
                cache_read_tokens,
                cache_creation_tokens,
            } => {
                self.who = Some((
                    model,
                    [context_tokens, cache_read_tokens, cache_creation_tokens],
                ));
                None
            }
            BrainEvent::TextDelta(t) => {
                self.seen_delta = true;
                self.letters += t.chars().count();
                self.whole |= t.contains('\n');
                self.note_tail(&t);
                Some(t.into_boxed_str())
            }
            // Связь оборвалась, и мозг ответил заново другими шагами. Сделанное по прежнему ответу
            // второй раз не делается: мозг смотрит на экран и продолжает отсюда.
            BrainEvent::Anew => {
                self.tail.clear();
                // Отвечать заново может другой мозг, а он не всякий пишет по кускам (Codex).
                self.seen_delta = false;
                let next = if self.whole { "look\n" } else { "" };
                Some(format!("{CUT}\n{next}").into())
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
            BrainEvent::Text(t) if !self.seen_delta => {
                self.letters += t.chars().count();
                Some(t.into_boxed_str())
            }
            BrainEvent::Done(stats) => {
                self.outcome = BrainOutcome::Finished(stats);
                None
            }
            BrainEvent::Closed => {
                self.outcome = BrainOutcome::Closed;
                None
            }
            _ => None,
        }
    }
}

impl Iterator for RouterChunks<'_> {
    type Item = Box<str>;

    fn next(&mut self) -> Option<Box<str>> {
        // Молчание мозга считается от входа сюда: пока исполнялся предыдущий шаг, часы стоят.
        let mut heard = Instant::now();
        while self.outcome == BrainOutcome::Running {
            if self.cancel.is_cancelled() {
                self.outcome = BrainOutcome::Cancelled;
                break;
            }
            let (Some(quiet), Some(total)) = (
                self.deadline.checked_sub(heard.elapsed()),
                self.cap.checked_sub(self.started.elapsed()),
            ) else {
                self.outcome = BrainOutcome::DeadlineExceeded;
                break;
            };
            let left = quiet.min(total);
            let from_buffer = !self.buffered.is_empty();
            let event = self.buffered.pop_front().or_else(|| {
                let asked = Instant::now();
                let event = self.model.next_event(left.min(RECV_STEP));
                self.waited += asked.elapsed();
                event
            });
            if event.is_some() {
                heard = Instant::now();
            } else if self.first.is_none() && self.hush.is_some_and(|h| self.waited >= h) {
                self.hush = None;
                return Some(Box::default());
            }
            if let Some(mut chunk) = event.and_then(|e| self.on_event(e)) {
                // Накопленный заранее кусок целиком: несколько строк плана в одном куске, чтобы
                // независимые запуски ушли вместе, а не по одному.
                if from_buffer {
                    let mut text = String::from(chunk);
                    while let Some(BrainEvent::TextDelta(t)) = self.buffered.front() {
                        self.letters += t.chars().count();
                        text.push_str(t);
                        let t = t.clone();
                        self.note_tail(&t);
                        self.buffered.pop_front();
                    }
                    chunk = text.into_boxed_str();
                }
                return Some(chunk);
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

#[cfg(test)]
pub(crate) mod fake {
    //! Поддельный мозг для тестов: отдаёт заготовленные события по очереди.

    use super::{BrainEvent, Duration, Model};
    use alfred_brains::{BrainRequest, ModelError, ModelInfo, Trust};
    use std::collections::VecDeque;

    pub(crate) struct Scripted {
        pub(crate) name: &'static str,
        pub(crate) trust: Trust,
        pub(crate) events: VecDeque<BrainEvent>,
        pub(crate) fail_start: bool,
        pub(crate) requests: Vec<BrainRequest>,
    }

    impl Scripted {
        pub(crate) fn new(name: &'static str, events: Vec<BrainEvent>) -> Self {
            Self {
                name,
                trust: Trust::Subscription,
                events: events.into(),
                fail_start: false,
                requests: Vec::new(),
            }
        }
    }

    impl Model for Scripted {
        fn start(&mut self, req: &BrainRequest) -> Result<(), ModelError> {
            if self.fail_start {
                return Err(ModelError::NoProvider);
            }
            self.requests.push(req.clone());
            Ok(())
        }
        fn next_event(&mut self, _timeout: Duration) -> Option<BrainEvent> {
            self.events.pop_front()
        }
        fn interrupt(&mut self) {
            // Прерванный ход кончается итогом, как у настоящего.
            self.events = [BrainEvent::Done(alfred_claude::TurnStats::default())].into();
        }
        fn info(&self) -> ModelInfo {
            ModelInfo {
                name: self.name.into(),
                trust: self.trust,
                ctx_tokens: 1000,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Scripted;
    use super::*;
    use alfred_claude::TurnStats;

    fn done() -> BrainEvent {
        BrainEvent::Done(TurnStats::default())
    }

    #[test]
    fn step_execution_time_is_not_brain_silence() {
        let mut m = Scripted::new(
            "a",
            vec![
                BrainEvent::TextDelta("open a\n".into()),
                BrainEvent::TextDelta("open b\n".into()),
                done(),
            ],
        );
        let cancel = CancelToken::new();
        let mut c = RouterChunks::new(&mut m, &cancel, Vec::new());
        c.deadline = Duration::from_millis(100);
        assert!(c.next().is_some());
        // Исполнение шага дольше срока молчания: мозг при этом не молчал.
        std::thread::sleep(Duration::from_millis(250));
        assert!(c.next().is_some());
        assert_ne!(c.outcome(), BrainOutcome::DeadlineExceeded);
    }

    #[test]
    fn a_long_silence_before_the_first_word_is_told_once() {
        let cancel = CancelToken::new();
        let mut m = Scripted::new("a", Vec::new());
        let mut c = RouterChunks::new(&mut m, &cancel, Vec::new());
        c.deadline = Duration::from_millis(50);
        c.hush = Some(Duration::ZERO);
        assert_eq!(c.next().as_deref(), Some(""));
        assert_eq!(c.next(), None);
        // Слово уже было: молчание дальше значит, что мозг пишет или дело идёт.
        let word = vec![BrainEvent::TextDelta("open a\n".into())];
        let mut m = Scripted::new("a", word);
        let mut c = RouterChunks::new(&mut m, &cancel, Vec::new());
        c.deadline = Duration::from_millis(50);
        c.hush = Some(Duration::ZERO);
        assert_eq!(c.next().as_deref(), Some("open a\n"));
        assert_eq!(c.next(), None);
    }

    #[test]
    fn deltas_stream_and_duplicate_text_is_dropped() {
        let mut m = Scripted::new(
            "a",
            vec![
                BrainEvent::TextDelta("open ".into()),
                BrainEvent::TextDelta("notepad\n".into()),
                BrainEvent::Text("open notepad\n".into()),
                done(),
            ],
        );
        let cancel = CancelToken::new();
        let mut c = RouterChunks::new(&mut m, &cancel, Vec::new());
        let got: Vec<Box<str>> = c.by_ref().collect();
        assert_eq!(got, ["open ".into(), "notepad\n".into()] as [Box<str>; 2]);
        assert!(matches!(c.outcome(), BrainOutcome::Finished(_)));
    }

    #[test]
    fn done_without_newline_is_released_at_block_end_but_open_action_is_not() {
        let cancel = CancelToken::new();
        let mut m = Scripted::new(
            "a",
            vec![
                BrainEvent::TextDelta("open notepad\ndone".into()),
                BrainEvent::Text("open notepad\ndone".into()),
                done(),
            ],
        );
        let got: Vec<Box<str>> = RouterChunks::new(&mut m, &cancel, Vec::new()).collect();
        assert_eq!(got.last().map(|s| &**s), Some("\n"));
        let mut m = Scripted::new(
            "a",
            vec![
                BrainEvent::TextDelta("open notep".into()),
                BrainEvent::Text("open notep".into()),
                done(),
            ],
        );
        let got: Vec<Box<str>> = RouterChunks::new(&mut m, &cancel, Vec::new()).collect();
        assert_eq!(got, ["open notep".into()] as [Box<str>; 1]);
    }

    /// Обрыв посреди «`delete_file` отчёт старый» не должен удалить «отчёт».
    #[test]
    fn a_line_cut_by_a_broken_answer_is_cancelled() {
        let cancel = CancelToken::new();
        let half = || BrainEvent::TextDelta("open a\ndelete_file отчёт".into());
        let failed = BrainEvent::Done(TurnStats {
            is_error: true,
            ..TurnStats::default()
        });
        for (end, cut) in [(BrainEvent::Closed, true), (failed, true), (done(), false)] {
            let mut m = Scripted::new("a", vec![half(), end]);
            let got: Vec<Box<str>> = RouterChunks::new(&mut m, &cancel, Vec::new()).collect();
            assert_eq!(got.last().is_some_and(|c| &**c == CUT), cut, "{got:?}");
        }
    }

    /// Мозг ответил заново иначе: исполненное не повторяется, план просит взглянуть на экран. Пока
    /// не исполнено ничего, новый ответ идёт как обычный.
    #[test]
    fn another_answer_after_a_break_is_not_run_on_top_of_the_first() {
        let cancel = CancelToken::new();
        let delta = |t: &str| BrainEvent::TextDelta(t.into());
        let again = |first: &str| vec![delta(first), BrainEvent::Anew, delta("focus Поле\n")];
        let text = |mut live: Vec<BrainEvent>, early: Vec<BrainEvent>| {
            live.push(done());
            let mut m = Scripted::new("a", live);
            let chunks = RouterChunks::new(&mut m, &cancel, early);
            chunks.map(String::from).collect::<String>()
        };
        assert_eq!(
            text(again("type Привет\npress От"), Vec::new()),
            format!("type Привет\npress От{CUT}\nlook\nfocus Поле\n")
        );
        assert_eq!(
            text(again("type При"), Vec::new()),
            format!("type При{CUT}\nfocus Поле\n")
        );
        assert_eq!(text(Vec::new(), again("type Привет\n")), "focus Поле\n");
    }

    /// Запасной мозг пишет ответ одним куском, а не по словам: его ответ не теряется.
    #[test]
    fn a_whole_answer_after_a_break_is_heard() {
        let cut = BrainEvent::TextDelta("say При".into());
        let whole = BrainEvent::Text("say Готово.\n".into());
        let mut m = Scripted::new("a", vec![cut, BrainEvent::Anew, whole, done()]);
        let cancel = CancelToken::new();
        let got: String = RouterChunks::new(&mut m, &cancel, Vec::new()).collect();
        assert_eq!(got, format!("say При{CUT}\nsay Готово.\n"));
    }

    #[test]
    fn full_text_is_used_when_no_deltas() {
        let mut m = Scripted::new("a", vec![BrainEvent::Text("done\n".into()), done()]);
        let cancel = CancelToken::new();
        let mut c = RouterChunks::new(&mut m, &cancel, Vec::new());
        assert_eq!(c.next().as_deref(), Some("done\n"));
    }

    #[test]
    fn buffered_events_come_first() {
        let mut m = Scripted::new("a", vec![BrainEvent::TextDelta("live\n".into()), done()]);
        let cancel = CancelToken::new();
        let buf = vec![BrainEvent::TextDelta("early\n".into())];
        let got: Vec<Box<str>> = RouterChunks::new(&mut m, &cancel, buf).collect();
        assert_eq!(got, ["early\n".into(), "live\n".into()] as [Box<str>; 2]);
    }

    #[test]
    fn buffered_deltas_come_as_one_chunk() {
        let mut m = Scripted::new("a", vec![BrainEvent::TextDelta("live\n".into()), done()]);
        let cancel = CancelToken::new();
        let buf = vec![
            BrainEvent::TextDelta("open a\n".into()),
            BrainEvent::TextDelta("open b\n".into()),
        ];
        let got: Vec<Box<str>> = RouterChunks::new(&mut m, &cancel, buf).collect();
        assert_eq!(
            got,
            ["open a\nopen b\n".into(), "live\n".into()] as [Box<str>; 2]
        );
    }

    #[test]
    fn release_does_not_wait_for_done_but_cancel_still_drains() {
        let mut m = Scripted::new("a", vec![BrainEvent::TextDelta("done\n".into()), done()]);
        let cancel = CancelToken::new();
        let mut c = RouterChunks::new(&mut m, &cancel, Vec::new());
        assert_eq!(c.next().as_deref(), Some("done\n"));
        assert_eq!(c.release(), BrainOutcome::Ended);
        let mut m = Scripted::new("a", vec![done()]);
        cancel.cancel();
        let mut c = RouterChunks::new(&mut m, &cancel, Vec::new());
        assert_eq!(c.release(), BrainOutcome::Cancelled);
    }

    #[test]
    fn closed_and_cancel_end_the_stream() {
        let mut m = Scripted::new("a", vec![BrainEvent::Closed]);
        let cancel = CancelToken::new();
        let mut c = RouterChunks::new(&mut m, &cancel, Vec::new());
        assert_eq!(c.finish(), BrainOutcome::Closed);
        let mut m = Scripted::new("a", vec![done()]);
        cancel.cancel();
        let mut c = RouterChunks::new(&mut m, &cancel, Vec::new());
        assert_eq!(c.finish(), BrainOutcome::Cancelled);
    }
}
