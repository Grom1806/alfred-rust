//! Родной Office: задание выполняется в отдельном STA-потоке (`sys/office.rs`), вызывающий ждёт
//! с отменой и не виснет вместе с программой. Вне Windows отвечает [`OfficeFail::Unavailable`].

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
#[cfg(windows)]
use std::sync::mpsc::{channel, sync_channel};
use std::time::{Duration, Instant};

use alfred_office::{
    App, ComError, DeckMap, Hold, Op, Options, Report, SaveRequest, SavedFile, Source, Spec,
    ThisFile,
};
#[cfg(windows)]
use alfred_office::{Com as _, patient::Patience};

/// Почему задание не выполнено.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OfficeFail {
    /// Не Windows.
    #[error("только на Windows")]
    Unavailable,
    /// До документа добраться не вышло: ничего не создано, можно идти обычным путём.
    #[error("{0}")]
    NotStarted(ComError),
    /// Программа перестала отвечать посреди работы: часть уже могла появиться.
    #[error("программа перестала отвечать")]
    Hung,
}

/// Установлена ли программа (зарегистрирован ли её класс COM).
#[must_use]
pub fn office_installed(app: App) -> bool {
    #[cfg(windows)]
    {
        crate::sys::office::installed(app.prog_id())
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        false
    }
}

/// Можно ли вставить у курсора хозяина. Не ответила за секунду — нет: пойдут прежние пути.
#[must_use]
pub fn office_cursor_free(app: App) -> bool {
    #[cfg(windows)]
    {
        let (reply, answer) = std::sync::mpsc::sync_channel(1);
        let started = std::thread::Builder::new()
            .name("alfred-office-look".into())
            .spawn(move || {
                let free =
                    crate::sys::office::with_com(|com| Ok(alfred_office::cursor_free(com, app)));
                let _ = reply.send(free);
            });
        started.is_ok()
            && matches!(
                answer.recv_timeout(std::time::Duration::from_secs(1)),
                Ok(Ok(true))
            )
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        false
    }
}

/// Задание, операции которого приходят, пока мозг ещё пишет. Поток Office выполняет каждую по
/// мере прихода ([`alfred_office::run_stream`]); брошенное без [`Self::finish`] останавливается.
#[derive(Debug)]
pub struct OfficeJob {
    ops: Option<Sender<Op>>,
    stop: Arc<AtomicBool>,
    steps: Arc<AtomicUsize>,
    answer: Receiver<Result<Report, ComError>>,
    /// Поток задания кончил: операций он больше не выполнит.
    ended: Arc<AtomicBool>,
}

impl OfficeJob {
    /// Завести поток. Программа открывается с первой операцией.
    ///
    /// # Errors
    /// [`OfficeFail::Unavailable`] вне Windows, [`OfficeFail::NotStarted`] без потока.
    pub fn start(app: App, options: Options) -> Result<Self, OfficeFail> {
        #[cfg(windows)]
        {
            let stop = Arc::new(AtomicBool::new(false));
            let steps = Arc::new(AtomicUsize::new(0));
            let (ops, coming) = channel::<Op>();
            let (reply, answer) = sync_channel(1);
            let (flag, count) = (Arc::clone(&stop), Arc::clone(&steps));
            let ended = Arc::new(AtomicBool::new(false));
            let over = Arc::clone(&ended);
            std::thread::Builder::new()
                .name("alfred-office".into())
                .spawn(move || {
                    let done = crate::sys::office::with_com(|com| {
                        alfred_office::run_stream(
                            com,
                            app,
                            &mut || wait(&coming, &flag),
                            options,
                            &|| flag.load(Ordering::Relaxed),
                            &|| {
                                count.fetch_add(1, Ordering::Release);
                            },
                        )
                    });
                    over.store(true, Ordering::Release);
                    let _ = reply.send(done);
                })
                .map_err(|_| OfficeFail::NotStarted(ComError::Failed("нет потока".to_owned())))?;
            Ok(Self {
                ops: Some(ops),
                stop,
                steps,
                answer,
                ended,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (app, options);
            Err(OfficeFail::Unavailable)
        }
    }

    /// Отдать проверенные операции. После остановки они не выполняются.
    pub fn push(&self, ops: Vec<Op>) {
        if let Some(sender) = &self.ops {
            for op in ops {
                // Поток уже кончил с ошибкой: её отдаст `finish`.
                let _ = sender.send(op);
            }
        }
    }

    /// Дождаться, пока первые `sent` операций выполнены, не закрывая задания. `false`: стоп,
    /// задание кончилось раньше или программа молчит.
    #[must_use]
    pub fn settle(&self, sent: usize, cancelled: &dyn Fn() -> bool) -> bool {
        const STALL: Duration = Duration::from_secs(90);
        let (mut seen, mut since) = (0, Instant::now());
        loop {
            let ended = self.ended.load(Ordering::Acquire);
            let now = self.steps.load(Ordering::Acquire);
            if now >= sent {
                return true;
            }
            if cancelled() {
                self.stop();
                return false;
            }
            if now != seen {
                (seen, since) = (now, Instant::now());
            }
            if ended || since.elapsed() > STALL {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Рука хозяина: больше ничего не делать. Сделанное остаётся под «верни как было».
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Операций больше не будет (в том числе после ошибки мозга): дождаться конца.
    ///
    /// # Errors
    /// [`OfficeFail`], см. описания вариантов.
    pub fn finish(mut self, cancelled: &dyn Fn() -> bool) -> Result<Report, OfficeFail> {
        /// Столько без единой выполненной операции — программа зависла.
        const STALL: Duration = Duration::from_secs(90);

        self.ops = None;
        let (mut seen, mut since) = (0, Instant::now());
        loop {
            match self.answer.recv_timeout(Duration::from_millis(50)) {
                Ok(done) => return done.map_err(OfficeFail::NotStarted),
                Err(RecvTimeoutError::Disconnected) => return Err(OfficeFail::Hung),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if cancelled() {
                self.stop();
            }
            let now = self.steps.load(Ordering::Relaxed);
            if now != seen {
                (seen, since) = (now, Instant::now());
            } else if since.elapsed() > STALL {
                self.stop();
                return Err(OfficeFail::Hung);
            }
        }
    }
}

/// Дело оборвано без [`OfficeJob::finish`] («стоп», рука хозяина, ошибка): остановить и дождаться
/// конца, чтобы «верни как было» уже было заведено (`alfred_office::take_fresh`).
impl Drop for OfficeJob {
    fn drop(&mut self) {
        if self.ops.take().is_some() {
            self.stop();
            let _ = self.answer.recv_timeout(Duration::from_secs(10));
        }
    }
}

/// Следующая операция; `None` — их больше не будет или хозяин остановил.
#[cfg(windows)]
fn wait(coming: &Receiver<Op>, stop: &AtomicBool) -> Option<Op> {
    loop {
        // После «стоп» операции ещё принимаются, пока канал не закрыт (`finish` и Drop закрывают):
        // они не выполняются, но запоминаются для «доделай».
        if stop.load(Ordering::Relaxed) {
            return coming.recv().ok();
        }
        match coming.recv_timeout(Duration::from_millis(50)) {
            Ok(op) => return Some(op),
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Выполнить задание в открытой (или запущенной) программе.
///
/// # Errors
/// [`OfficeFail`], см. описания вариантов.
pub fn run_office(
    app: App,
    spec: Spec,
    options: Options,
    cancelled: &dyn Fn() -> bool,
) -> Result<Report, OfficeFail> {
    let job = OfficeJob::start(app, options)?;
    job.push(spec.ops);
    job.finish(cancelled)
}

/// Запустить программу заранее (см. `alfred_office::warm`), никого не дожидаясь.
pub fn office_warm(app: App) {
    #[cfg(windows)]
    {
        let _ = std::thread::Builder::new()
            .name("alfred-office-warm".into())
            .spawn(move || {
                let _ = crate::sys::office::with_com(|com| {
                    alfred_office::warm(com, app);
                    Ok(())
                });
            });
    }
    #[cfg(not(windows))]
    {
        let _ = app;
    }
}

/// Карта открытой презентации (см. `alfred_office::deck_map`). `None` — читать нечего или
/// программа 15 секунд молчит.
#[must_use]
pub fn office_deck_map(last_job: bool) -> Option<DeckMap> {
    #[cfg(windows)]
    {
        let (reply, answer) = sync_channel(1);
        std::thread::Builder::new()
            .name("alfred-office-map".into())
            .spawn(move || {
                let map =
                    crate::sys::office::with_com(|com| alfred_office::deck_map(com, last_job));
                let _ = reply.send(map.ok().flatten());
            })
            .ok()?;
        answer.recv_timeout(Duration::from_secs(15)).ok().flatten()
    }
    #[cfg(not(windows))]
    {
        let _ = last_job;
        None
    }
}

/// Карта открытого документа Word (см. `alfred_office::document_map`). `None` — читать нечего или
/// программа 15 секунд молчит.
#[must_use]
pub fn office_document_map() -> Option<DeckMap> {
    #[cfg(windows)]
    {
        let (reply, answer) = sync_channel(1);
        std::thread::Builder::new()
            .name("alfred-office-map".into())
            .spawn(move || {
                let map = crate::sys::office::with_com(alfred_office::document_map);
                let _ = reply.send(map.ok().flatten());
            })
            .ok()?;
        answer.recv_timeout(Duration::from_secs(15)).ok().flatten()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Карта открытого листа Excel для мозга (см. `alfred_office::sheet_map`); `of_job` — листа
/// последнего дела, даже если хозяин уже на другом.
///
/// # Errors
/// Чем занят Excel; `None` — не открыт или молчит 2 секунды.
pub fn excel_map(brief: bool, of_job: bool) -> Result<(String, Option<u64>), Option<Hold>> {
    #[cfg(windows)]
    {
        let (reply, answer) = sync_channel(1);
        std::thread::Builder::new()
            .name("alfred-office-map".into())
            .spawn(move || {
                let map = crate::sys::office::with_com(|com| {
                    let map = if of_job {
                        alfred_office::job_map(com, brief).map(|map| (map, None))
                    } else {
                        alfred_office::sheet_map(com, brief)
                    };
                    Ok(map.ok_or_else(|| com.patience().and_then(Patience::hold)))
                });
                let _ = reply.send(map.unwrap_or(Err(None)));
            })
            .map_err(|_| None)?;
        answer
            .recv_timeout(Duration::from_secs(2))
            .unwrap_or(Err(None))
    }
    #[cfg(not(windows))]
    {
        let _ = (brief, of_job);
        Err(None)
    }
}

/// Ответ на вопрос об открытом листе: числа в нём считает Excel, лист не меняется (см.
/// `alfred_office::sheet_answer`).
///
/// # Errors
/// Чем занят Excel; `None` — не посчиталось, лист другой или Excel молчит.
pub fn excel_answer(pin: Option<u64>, text: &str) -> Result<String, Option<Hold>> {
    #[cfg(windows)]
    {
        let text = text.to_owned();
        let (reply, answer) = sync_channel(1);
        std::thread::Builder::new()
            .name("alfred-office-answer".into())
            .spawn(move || {
                let said = crate::sys::office::with_com(|com| {
                    Ok(alfred_office::sheet_answer(com, pin, &text)
                        .ok_or_else(|| com.patience().and_then(Patience::hold)))
                });
                let _ = reply.send(said.unwrap_or(Err(None)));
            })
            .map_err(|_| None)?;
        answer
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or(Err(None))
    }
    #[cfg(not(windows))]
    {
        let _ = (pin, text);
        Err(None)
    }
}

/// Новый файл с документа (см. `alfred_office::save_document`).
///
/// # Errors
/// Причина словами для хозяина.
pub fn office_save(
    app: App,
    ask: SaveRequest,
    folder: PathBuf,
    source: Source,
) -> Result<SavedFile, &'static str> {
    #[cfg(windows)]
    {
        let (reply, answer) = sync_channel(1);
        std::thread::Builder::new()
            .name("alfred-office-save".into())
            .spawn(move || {
                let done = crate::sys::office::with_com(|com| {
                    let saved = alfred_office::save_document(com, app, &ask, &folder, source);
                    let hold = com.patience().and_then(Patience::hold);
                    Ok(saved.map_err(|why| hold.map_or(why, Hold::said)))
                })
                .unwrap_or(Err("программа не записала файл"));
                let _ = reply.send(done);
            })
            .map_err(|_| "нет потока")?;
        answer.recv_timeout(Duration::from_secs(60)).unwrap_or(Err(
            "программа долго сохраняет: проверьте, появился ли файл",
        ))
    }
    #[cfg(not(windows))]
    {
        let _ = (app, ask, folder, source);
        Err("только в Windows")
    }
}

/// Сохранить под своим именем документ, который Альфред только что правил (см.
/// `alfred_office::save_itself`).
///
/// # Errors
/// Причина словами для хозяина.
pub fn office_save_itself(app: App) -> Result<(), &'static str> {
    #[cfg(windows)]
    {
        let (reply, answer) = sync_channel(1);
        std::thread::Builder::new()
            .name("alfred-office-keep".into())
            .spawn(move || {
                let done = crate::sys::office::with_com(|com| {
                    let saved = alfred_office::save_itself(com, app);
                    let hold = com.patience().and_then(Patience::hold);
                    Ok(saved.map_err(|why| hold.map_or(why, Hold::said)))
                })
                .unwrap_or(Err("программа не записала файл"));
                let _ = reply.send(done);
            })
            .map_err(|_| "нет потока")?;
        answer.recv_timeout(Duration::from_secs(30)).unwrap_or(Err(
            "программа долго сохраняет: проверьте, не ждёт ли она вашего ответа",
        ))
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        Err("только в Windows")
    }
}

/// Дождаться, пока `file` встанет вперёд в программе `app`: большую таблицу она открывает и по
/// нескольку секунд. `false`: не встал.
#[must_use]
pub fn office_shows(app: App, file: ThisFile, cancel: &dyn Fn() -> bool) -> bool {
    #[cfg(windows)]
    {
        const LONGEST: Duration = Duration::from_secs(8);
        const STEP: Duration = Duration::from_millis(150);
        let until = std::time::Instant::now() + LONGEST;
        loop {
            let (reply, answer) = sync_channel(1);
            let asked = std::thread::Builder::new()
                .name("alfred-office-file".into())
                .spawn(move || {
                    let shown = crate::sys::office::with_com(|com| {
                        Ok(alfred_office::shows(com, app, file))
                    });
                    let _ = reply.send(shown.unwrap_or(false));
                });
            if asked.is_ok() && answer.recv_timeout(LONGEST).unwrap_or(false) {
                return true;
            }
            if cancel() || std::time::Instant::now() >= until {
                return false;
            }
            std::thread::sleep(STEP);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (app, file, cancel);
        false
    }
}

/// Проверка дел Excel или Word в своём скрытом процессе (см. `alfred_office::bench`); строки отчёта
/// уходят в `say`.
///
/// # Errors
/// Почему прогон не начался или прерван.
pub fn office_bench(
    suite: &alfred_office::bench::Suite,
    say: &mut dyn FnMut(&str),
) -> Result<(), &'static str> {
    #[cfg(windows)]
    {
        crate::sys::office_own::run(suite, say)
    }
    #[cfg(not(windows))]
    {
        let _ = (suite, say);
        Err("только в Windows")
    }
}

/// Свой скрытый Excel на много учебных заданий подряд.
#[derive(Debug)]
pub struct OfficeLessons {
    #[cfg(windows)]
    asked: std::sync::mpsc::Sender<crate::sys::office_own::Asked>,
    #[cfg(windows)]
    thread: std::thread::JoinHandle<(Result<(), &'static str>, Option<&'static str>)>,
}

impl OfficeLessons {
    /// Запустить; готов ли он, видно по первому [`Self::sit`].
    ///
    /// # Errors
    /// Нет потока или не Windows.
    pub fn open() -> Result<Self, &'static str> {
        #[cfg(windows)]
        {
            let (asked, inbox) = std::sync::mpsc::channel();
            let thread = std::thread::Builder::new()
                .name("alfred-office-lessons".into())
                .spawn(move || crate::sys::office_own::serve(App::Excel, &inbox))
                .map_err(|_| "нет потока")?;
            Ok(Self { asked, thread })
        }
        #[cfg(not(windows))]
        {
            Err("только в Windows")
        }
    }

    /// Одно задание. `None`: Excel не запустился, завис или в нём появилось чужое; почему, скажет
    /// [`Self::close`], и дальше нужен новый.
    #[must_use]
    pub fn sit(
        &self,
        lesson: alfred_office::bench::lessons::Lesson,
    ) -> Option<alfred_office::bench::Outcome> {
        #[cfg(windows)]
        {
            let (reply, answer) = sync_channel(1);
            let suite = alfred_office::bench::Suite::Lesson(Box::new(lesson));
            self.asked.send((suite, reply)).ok()?;
            answer.recv().ok()
        }
        #[cfg(not(windows))]
        {
            drop(lesson);
            None
        }
    }

    /// Закрыть. Второе в ответе: что сказать хозяину помимо итога.
    pub fn close(self) -> (Result<(), &'static str>, Option<&'static str>) {
        #[cfg(windows)]
        {
            drop(self.asked);
            self.thread
                .join()
                .unwrap_or((Err("учебный Excel сорвался"), None))
        }
        #[cfg(not(windows))]
        {
            (Err("только в Windows"), None)
        }
    }
}

/// Чего не хватает в таблице последнего дела по просьбе (см. `alfred_office::review`).
/// `None` — проверить не вышло: сбой, 20 секунд молчания или таблицу уже меняли. Это не «всё на
/// месте».
#[must_use]
pub fn review_office(request: &str) -> Option<Vec<String>> {
    #[cfg(windows)]
    {
        let request = request.to_owned();
        let (reply, answer) = sync_channel(1);
        std::thread::Builder::new()
            .name("alfred-office-check".into())
            .spawn(move || {
                let gaps = crate::sys::office::with_com(|com| alfred_office::review(com, &request));
                let _ = reply.send(gaps.ok());
            })
            .ok()?;
        answer.recv_timeout(Duration::from_secs(20)).ok().flatten()
    }
    #[cfg(not(windows))]
    {
        let _ = request;
        None
    }
}

/// Вернуть таблицу Excel, презентацию или документ Word, какими они были до дела номер `id` (см.
/// `alfred_office::take_fresh` и `alfred_office::take_fresh_document`).
///
/// # Errors
/// Причина словами для хозяина.
pub fn restore_office(id: u64) -> Result<bool, &'static str> {
    #[cfg(windows)]
    {
        use alfred_office::RestoreError as E;
        let (reply, answer) = sync_channel(1);
        std::thread::Builder::new()
            .name("alfred-office".into())
            .spawn(move || {
                let done = crate::sys::office::with_com(|com| {
                    let done = if alfred_office::is_document(id) {
                        alfred_office::restore_document(com, id).map(|()| true)
                    } else {
                        alfred_office::restore(com, id)
                    };
                    let held = com
                        .patience()
                        .filter(|p| done.is_err() && p.brief() && p.hold().is_some())
                        .map(Patience::wrote);
                    Ok((done, held))
                })
                .unwrap_or((Err(E::Failed), None));
                let _ = reply.send(done);
            })
            .map_err(|_| "нет потока")?;
        match answer.recv_timeout(Duration::from_secs(90)) {
            Ok((_, Some(true))) => Err(
                "вернул не всё: программа занята вводом или вопросом; копия до правок лежит в \
                 папке alfred-excel-undo",
            ),
            Ok((_, Some(false))) => Err(
                "программа занята вводом в ячейку или вопросом, ничего не возвращал; копия до \
                 правок лежит в папке alfred-excel-undo",
            ),
            Ok((done, None)) if alfred_office::is_document(id) => done.map_err(|e| match e {
                E::Gone => "вернуть уже нечего: после этого в документе было другое дело",
                E::NoBook => "этого документа сейчас нет среди открытых",
                E::Changed => "документ меняли после меня, не трогаю",
                _ => "не вышло вернуть: нажмите Ctrl+Z в самом документе",
            }),
            Ok((done, None)) => done.map_err(|e| match e {
                E::Gone => "копия таблицы уже удалена",
                E::NoBook => "этой таблицы сейчас нет среди открытых",
                E::Changed => "таблицу меняли после меня, не перезаписываю",
                E::NoDeck => "этой презентации сейчас нет среди открытых",
                E::DeckChanged => "презентацию меняли после меня, не трогаю",
                E::SomeKept => "убрал не всё: слайды, которые вы меняли, остались",
                E::Partly => {
                    "вернул не всё: сложное оформление могло остаться новым; копия до правок \
                     лежит в папке alfred-excel-undo"
                }
                E::Unfiltered => "вернул всё, кроме отбора строк: поставьте его заново",
                E::CopyKept => "таблицу вернул, а копию листа вы меняли, она осталась",
                E::Failed => "не вышло вернуть; копия лежит в папке alfred-excel-undo",
            }),
            Err(_) => Err("программа перестала отвечать"),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = id;
        Err("только в Windows")
    }
}
