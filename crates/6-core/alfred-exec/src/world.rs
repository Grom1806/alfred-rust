//! Исполнение действий «в мир»: сайты, файлы, память, дела.
//!
//! Порядок тот же, что у остальных рук: нет службы — отказ без записи; иначе намерение
//! в журнал, вызов, итог в журнал. Доказательства честные и слабее оконных: в них стоит
//! [`Proof::PageReached`] (Chrome ответил) или [`Proof::Reported`] (служба сама сообщила итог).
//! Чужой текст страницы дальше изложения не идёт: см. [`Detail::Page`].

mod files;
mod sites;

use crate::journal::not_logged;
use alfred_app_maps::private_path;
use alfred_desktop::Desktop;
use alfred_domain::{
    ActionKind, ActionOutcome, ActionRequest, AppId, Evidence, FailReason, Proof, TimersOp, WaitOp,
    WaitPick, WatchOp, WebAppOp, WebTabOp, WindowRef, WindowState,
};
use alfred_web::ForeignText;
use files::files;
pub use files::{NICKNAME, NOT_PLAIN, NOT_WORDS, STALE};
pub(crate) use sites::results;
use sites::{choices, fields_there, stand, stand_after};

use crate::screen::page::private_site;
use crate::services::answer::within;
use crate::services::{
    Detail, Drew, HandsError, Opened, PageAt, Planned, ReminderOff, Stored, WaitReport, WebHands,
};
use crate::settings::UndoEntry;
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Сколько символов страницы просим у Chrome: из них режется изложение для голоса.
const READ_CHARS: usize = 3000;
/// Длина изложения страницы для голоса, символов.
const SUMMARY_CHARS: usize = 400;
/// Раньше этого предложение не обрывается: слишком короткое изложение бесполезно.
const SUMMARY_MIN: usize = 80;

/// Доказательство без окна: служба `app` сама подтвердила итог.
fn evidence(app: &str, proof: Proof) -> Option<Evidence> {
    Some(Evidence {
        window: WindowRef::NONE,
        observed: WindowState::gone(AppId::new(app)?),
        proof,
    })
}

/// Успех от службы `app` с доказательством `proof`.
pub(crate) fn done(app: &str, proof: Proof) -> ActionOutcome {
    evidence(app, proof).map_or(ActionOutcome::Unknown, |evidence| ActionOutcome::Done {
        evidence,
    })
}

/// Откат удался, а закрытое отложено копией.
pub(crate) fn copy_kept(app: &str) -> ActionOutcome {
    done(app, Proof::CopyKept)
}

/// Успех «служба сообщила итог» (для отката файлов и дел).
pub(crate) fn reported(app: &str) -> ActionOutcome {
    done(app, Proof::Reported)
}

/// Делать было нечего: уже так.
pub(crate) fn already(app: &str, proof: Proof) -> ActionOutcome {
    evidence(app, proof).map_or(ActionOutcome::Unknown, |evidence| {
        ActionOutcome::AlreadyDone { evidence }
    })
}

/// Итог неудачи по ошибке службы.
pub(crate) fn failed(e: HandsError) -> ActionOutcome {
    ActionOutcome::Failed(match e {
        HandsError::NotFound => FailReason::NotFound,
        HandsError::Ambiguous(n) => return ActionOutcome::Ambiguous { candidates: n },
        HandsError::Unclear => return ActionOutcome::Unknown,
        HandsError::Unavailable => FailReason::LaunchFailed {
            detail: "служба недоступна".to_owned(),
        },
        HandsError::Refused(why) | HandsError::Failed(why) => FailReason::LaunchFailed {
            detail: why.to_owned(),
        },
    })
}

/// Служба не подключена: действие даже не начато.
pub(crate) fn missing(what: &str) -> ActionOutcome {
    ActionOutcome::Failed(FailReason::LaunchFailed {
        detail: format!("{what} не подключены"),
    })
}

const fn cancelled_before() -> ActionOutcome {
    ActionOutcome::Cancelled {
        before_start: true,
        observed: None,
    }
}

/// Почему страница не читается вслух.
const PRIVATE_PAGE: &str = "страница личная, вслух её не читаю";
/// Вслух идёт начало длинной страницы, а не вся.
const ONLY_START: &str = "Это только начало страницы.";

/// Изложение страницы для голоса: начало текста до конца предложения, не длиннее [`SUMMARY_CHARS`].
///
/// Результат остаётся чужим текстом ([`ForeignText`]): он только для голоса.
pub(crate) fn summary(page: &ForeignText) -> Option<ForeignText> {
    let text = page.expose().trim();
    if text.is_empty() {
        return None;
    }
    let cut = text
        .char_indices()
        .nth(SUMMARY_CHARS)
        .map_or(text.len(), |(i, _)| i);
    let head = &text[..cut];
    if cut == text.len() {
        return Some(ForeignText::new(head));
    }
    let min_byte = head
        .char_indices()
        .nth(SUMMARY_MIN)
        .map_or(head.len(), |(i, _)| i);
    // Сперва ищем конец предложения, затем границу слова, чтобы не обрывать посреди слова.
    let end = head
        .rmatch_indices(['.', '!', '?'])
        .map(|(i, _)| i + 1)
        .find(|&i| i >= min_byte)
        .or_else(|| head.rfind(char::is_whitespace).filter(|&i| i >= min_byte))
        .unwrap_or(head.len());
    Some(ForeignText::new(head[..end].trim_end()))
}

/// Узнаёт подробность дела раньше хозяина: в потоке этого дела, между записью намерения и записью
/// итога. Руки его ответа не ждут, поэтому вернуться он должен сразу.
pub type Observer = std::sync::Arc<dyn Fn(&Detail) + Send + Sync>;

impl<D, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Забрать подробность последнего действия «в мир»: найденные файлы, вспомненные факты,
    /// изложение страницы. Берётся один раз; пусто, если у действия подробностей нет.
    /// Подробность принадлежит потоку, который исполнял действие: брать её нужно в нём же.
    pub fn take_detail(&self) -> Option<Detail> {
        self.detail
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&std::thread::current().id())
    }

    /// Подключить того, кто показывает дела на экране, см. [`Observer`].
    #[must_use]
    pub fn with_observer(mut self, observer: Observer) -> Self {
        self.observer = Some(observer);
        self
    }

    pub(crate) fn put_detail(&self, d: Detail) {
        if let Some(tell) = &self.observer {
            tell(&d);
        }
        self.detail
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(std::thread::current().id(), d);
    }

    /// Имя файла, который этот шаг только что открыл.
    pub(crate) fn opened_file(&self) -> Option<Box<str>> {
        let details = self
            .detail
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match details.get(&std::thread::current().id()) {
            Some(Detail::File(name) | Detail::Opened(name, _)) => Some(name.clone()),
            _ => None,
        }
    }

    /// Журнал вокруг вызова: намерение до, итог после.
    pub(crate) fn logged(
        &self,
        req: &ActionRequest,
        call: impl FnOnce() -> ActionOutcome,
    ) -> ActionOutcome {
        if let Err(e) = self.log.begin(req) {
            return not_logged(&e);
        }
        let outcome = call();
        self.log.finish(req.id, &outcome);
        outcome
    }

    /// Итог открытия страницы.
    pub(crate) fn opened(r: Result<Opened, HandsError>) -> ActionOutcome {
        match r {
            Ok(o) if o.already => already("web", Proof::PageReached),
            // Страница ещё грузится: Chrome принял адрес, но дождаться не вышло.
            Ok(o) if !o.loaded => done("web", Proof::Dispatched),
            Ok(_) => done("web", Proof::PageReached),
            Err(e) => failed(e),
        }
    }

    /// Поставленный таймер или напоминание: «верни как было» снимет именно его.
    fn planned(&self, planned: Planned) -> ActionOutcome {
        self.undo.push(UndoEntry::File(planned.undo));
        reported("tasks")
    }
}

/// Выполнить действие «в мир». Остальные виды сюда не попадают.
pub(crate) fn run<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    // Подробность прошлого действия к этому не относится.
    drop(ex.take_detail());
    match &req.kind {
        ActionKind::WebTab {
            op: WebTabOp::OpenIn { site, private },
        } => in_window(ex, req, (site.as_str(), *private)),
        ActionKind::OpenSite { .. }
        | ActionKind::WebSearch { .. }
        | ActionKind::OpenResult { .. }
        | ActionKind::ReadPage
        | ActionKind::WebBack
        | ActionKind::WebScroll { .. }
        | ActionKind::UseBrowser { .. }
        | ActionKind::WebTab { .. }
        | ActionKind::FindOnPage { .. }
        | ActionKind::ClickText { .. } => web(ex, req, cancel),
        ActionKind::WebApp { op } => match &**op {
            // Своей страницы для этого не нужно: форма открыта у хозяина.
            WebAppOp::Attach { file, place } => ex.logged(req, || {
                crate::screen::page::attach(ex, file.as_str(), place.as_str(), cancel)
            }),
            _ => web(ex, req, cancel),
        },
        ActionKind::FindFile { .. }
        | ActionKind::OpenFile { .. }
        | ActionKind::CopyFile { .. }
        | ActionKind::MoveFile { .. }
        | ActionKind::RenameFile { .. }
        | ActionKind::DeleteFile { .. }
        | ActionKind::RunFile { .. }
        | ActionKind::RestoreFile { .. }
        | ActionKind::CreateFolder { .. }
        | ActionKind::SortFiles { .. }
        | ActionKind::EachFile { .. }
        | ActionKind::AskFolder { .. }
        | ActionKind::WriteFile { .. }
        | ActionKind::Pdf { .. } => files(ex, req, cancel),
        ActionKind::FindPackage { .. }
        | ActionKind::InstallPackage { .. }
        | ActionKind::FindInstalled { .. }
        | ActionKind::RemovePackage { .. } => crate::packages::run(ex, req, cancel),
        ActionKind::Remember { .. } | ActionKind::Recall { .. } | ActionKind::Forget { .. } => {
            memory(ex, req)
        }
        ActionKind::Timers {
            op: TimersOp::Watch(op),
        } => stopwatch(ex, *op),
        ActionKind::Remind { .. }
        | ActionKind::RemindAt { .. }
        | ActionKind::Timer { .. }
        | ActionKind::Wait { .. }
        | ActionKind::Timers { .. } => tasks(ex, req),
        ActionKind::Draw {
            app,
            by_hand,
            topic,
        } => draw(ex, req, (app.as_ref(), *by_hand), topic.as_str(), cancel),
        // Окна, руки и настройки исполняет `Executor::execute` сам.
        _ => ActionOutcome::Unknown,
    }
}

/// Правка оборвалась, а вернуть уже есть что.
const HALF_DRAWN: &str = "оборвалось посередине, часть правок уже могла лечь: сперва посмотрите, что \
                          стало, и не повторяйте всё заново, вернуть можно «верни как было»";

/// Просили сохранить открытое, а рисовать нечего: мозгу об этом говорит строка дел.
pub const SAVES_NOTHING: &str = "это просьба сохранить, а не нарисовать";

/// Документ просят сделать по файлу, которого мозг макета не видит: числа в нём были бы из головы.
/// Мозгу об этом говорит строка дел, хозяину этого слышать незачем.
pub const NO_SOURCE: &str = "для этого нужен текст, которого мне не показали";

/// Тема рисунка это просьба сохранить («сохрани документ в папку Настолки»): вышла бы картинка с
/// этими словами. Открытое в Word, Excel и `PowerPoint` сохраняет их мозг, туда такое и идёт.
fn only_saves(topic: &str) -> bool {
    let first = topic.split_whitespace().next().unwrap_or_default();
    let first = first.to_lowercase();
    first.starts_with("сохран") || first == "save"
}

/// Рисование: долгое, потому слово хозяина «стоп» (отмена хода) и его рука на мыши прерывают.
fn draw<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    (app, by_hand): (Option<&alfred_domain::AppId>, bool),
    topic: &str,
    cancel: &CancelToken,
) -> ActionOutcome {
    let Some(d) = ex.draw.as_deref() else {
        return missing("руки рисования");
    };
    let task = match ex.draw_task(app, topic) {
        Ok(task) => task,
        Err(why) => return failed(why),
    };
    let (app, topic) = (task.app.as_ref(), &*task.topic);
    if only_saves(topic) && !app.is_some_and(|app| d.edits(app)) {
        return failed(HandsError::Refused(SAVES_NOTHING));
    }
    let source = match ex.paper_for_draw(topic, task.his.is_some()) {
        // Файл из его слов так и не нашли: пусть мозг поищет, а не мозг макета сочинит.
        Ok(source) if source.is_empty() && task.his.is_some() && crate::names_file(topic) => {
            return failed(HandsError::Failed(NO_SOURCE));
        }
        Ok(source) => source,
        Err(why) => return failed(why),
    };
    ex.logged(req, || {
        d.deed_files(&ex.files_opened());
        d.source(alfred_web::ForeignText::new(source));
        if let Some(new) = task.his {
            d.as_said(new);
        }
        let drawn = d.draw(app, by_hand, topic, &|| cancel.is_cancelled());
        // И после сбоя или «стоп»: часть правок уже могла лечь.
        let undo = d.take_undo();
        let touched = undo.is_some();
        if let Some(undo) = undo {
            ex.undo.push(UndoEntry::File(undo));
        }
        match drawn {
            Ok(Drew::Stopped) => ActionOutcome::Cancelled {
                before_start: false,
                observed: None,
            },
            // Ответ о документе уже и есть его содержимое.
            Ok(told @ Drew::Told { .. }) => {
                ex.put_detail(Detail::Drawn(told));
                reported("draw")
            }
            Ok(done) => {
                ex.drawn();
                ex.put_detail(Detail::Drawn(match d.take_reread() {
                    Some(now) => Drew::Reread(Some(Box::new(done)), now),
                    None => done,
                }));
                reported("draw")
            }
            Err(e) => {
                if let Some(now) = d.take_reread() {
                    ex.put_detail(Detail::Drawn(Drew::Reread(None, now)));
                }
                // На простое «не вышло» мозг повторил бы всё, и лёгшее задвоилось бы.
                failed(match e {
                    HandsError::Refused(_) => e,
                    _ if touched => HandsError::Failed(HALF_DRAWN),
                    _ => e,
                })
            }
        }
    })
}

/// Текст страницы из вкладки Альфреда, чтобы прочесть его вслух. Голос делает облако, поэтому банк,
/// переписка и вход туда не уходят. Адрес сверяется и после чтения: вкладка могла уйти дальше.
fn read_open_page(w: &dyn WebHands) -> Result<ForeignText, HandsError> {
    let allowed = |at: &PageAt| {
        if at.login || private_site(&at.url, &at.title) || private_path(&at.url) {
            Err(HandsError::Refused(PRIVATE_PAGE))
        } else {
            Ok(())
        }
    };
    allowed(&w.page_at()?)?;
    let text = w.read_page(READ_CHARS)?;
    allowed(&w.page_at()?)?;
    Ok(text)
}

/// Прочитать страницу: вслух изложение, мозгу текст до предела ответа.
fn read_aloud<D, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    w: &dyn WebHands,
) -> ActionOutcome {
    match read_open_page(w) {
        Ok(page) => match summary(&page) {
            Some(s) => {
                // Обрывок без слов звучит как вся страница.
                let whole = s.expose().len() >= page.expose().trim().len();
                let told = if whole {
                    s
                } else {
                    ForeignText::new(format!("{} {ONLY_START}", s.expose()))
                };
                ex.put_detail(Detail::Page(told.with_full(within(page.expose().trim()))));
                done("web", Proof::PageReached)
            }
            None => ActionOutcome::Failed(FailReason::NotFound),
        },
        Err(e) => failed(e),
    }
}

/// Пустая вкладка в браузере хозяина.
pub(crate) fn shown_blank(web: &dyn WebHands) -> ActionOutcome {
    web.show_blank()
        .map_or_else(failed, |()| done("web", Proof::Dispatched))
}

/// Сайт в новом окне браузера хозяина.
fn in_window<D, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    (site, private): (&str, bool),
) -> ActionOutcome {
    let Some(w) = ex.web.as_deref() else {
        return missing("руки в Chrome");
    };
    ex.logged(req, || {
        w.show_window(site, private)
            .map_or_else(failed, |()| done("web", Proof::Dispatched))
    })
}

fn web<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    cancel: &CancelToken,
) -> ActionOutcome {
    let Some(w) = ex.web.as_deref() else {
        return missing("руки в Chrome");
    };
    ex.logged(req, || match &req.kind {
        ActionKind::OpenSite { site } => {
            crate::video::expect(ex, site.as_str());
            Executor::<D, C, L>::opened(w.show(site.as_str()))
        }
        ActionKind::WebSearch { engine, query } => {
            crate::found::search(ex, w, (*engine, query.as_str()), cancel)
        }
        ActionKind::OpenResult { pick } => crate::found::open(ex, w, pick),
        ActionKind::ReadPage => read_aloud(ex, w),
        ActionKind::WebBack => w.back().map_or_else(failed, |()| {
            stand(ex, req, w);
            done("web", Proof::PageReached)
        }),
        ActionKind::WebScroll { dir } => match w.scroll(*dir) {
            Ok(true) => done("web", Proof::PageReached),
            // Страница уже у края: «пролистал» было бы неправдой, но и сбоя нет.
            Ok(false) => already("web", Proof::PageReached),
            Err(e) => failed(e),
        },
        ActionKind::ClickText { text } => {
            let pressed = stand_after(ex, req, w, || {
                w.click_text(text.as_str(), req.kind.reversibility())
            });
            if matches!(
                pressed,
                Err(HandsError::Ambiguous(_) | HandsError::NotFound)
            ) {
                choices(ex, w, text.as_str());
            }
            pressed.map_or_else(failed, |()| done("web", Proof::Invoked))
        }
        ActionKind::UseBrowser { browser } => w
            .use_browser(*browser)
            .map_or_else(failed, |()| done("web", Proof::Invoked)),
        ActionKind::WebTab { op } => w.tab(op).map_or_else(failed, |()| {
            stand(ex, req, w);
            done("web", Proof::PageReached)
        }),
        ActionKind::FindOnPage { text } => {
            w.find_on_page(text.as_str()).map_or_else(failed, |places| {
                ex.put_detail(Detail::Places(places));
                done("web", Proof::PageReached)
            })
        }
        ActionKind::WebApp { op } => {
            if matches!(
                **op,
                WebAppOp::Learn { .. } | WebAppOp::Table(_) | WebAppOp::Form { .. }
            ) {
                // Страница названа: она бывает только у изученного сайта. Таблица и форма без имени это
                // то, на что хозяин смотрит, и рабочий сайт за неё не сойдёт.
                let named = matches!(&**op, WebAppOp::Form { page, .. } if !page.as_str().trim().is_empty());
                if let Err(e) = crate::found::work_there(ex, w, !named) {
                    return failed(e);
                }
            }
            let said = match &**op {
                WebAppOp::Walk(step) => {
                    return w.walk(step).map_or_else(failed, |()| {
                        stand(ex, req, w);
                        done("web", Proof::PageReached)
                    });
                }
                WebAppOp::Learn { practice } => w.app_learn(*practice, &|| cancel.is_cancelled()),
                WebAppOp::Lookup(q) => {
                    let cancelled = || cancel.is_cancelled();
                    if let Some(fact) = w.fact(q.as_str(), &cancelled) {
                        ex.put_detail(Detail::Fact(Box::new(fact)));
                        return done("web", Proof::ValueRead);
                    }
                    w.answer(q.as_str(), &cancelled)
                }
                WebAppOp::Table(t) => w.app_table(t),
                WebAppOp::Attach { .. } => return ActionOutcome::Unknown,
                WebAppOp::Form { page, fields, save } => {
                    let pairs: Vec<(&str, &str)> = fields
                        .iter()
                        .map(|(l, v)| (l.as_str(), v.as_str()))
                        .collect();
                    w.app_form(page.as_str(), &pairs, *save, &|| cancel.is_cancelled())
                        .inspect_err(|e| fields_there(ex, req, w, e))
                }
            };
            match said {
                Ok(text) => {
                    ex.put_detail(Detail::Page(text));
                    done("web", Proof::ValueRead)
                }
                Err(_) if cancel.is_cancelled() => ActionOutcome::Cancelled {
                    before_start: false,
                    observed: None,
                },
                Err(e) => failed(e),
            }
        }
        _ => ActionOutcome::Unknown,
    })
}

fn memory<D, C: Clock, L: IntentLog>(ex: &Executor<D, C, L>, req: &ActionRequest) -> ActionOutcome {
    let Some(m) = ex.memory.as_deref() else {
        return missing("память");
    };
    ex.logged(req, || match &req.kind {
        ActionKind::Remember { text } => match m.remember(text.as_str()) {
            Ok(s) => {
                ex.put_detail(Detail::Stored(s));
                if s == Stored::Already {
                    already("memory", Proof::Reported)
                } else {
                    reported("memory")
                }
            }
            Err(e) => failed(e),
        },
        ActionKind::Recall { query } => match m.recall(query.as_str()) {
            Ok(facts) if facts.is_empty() => {
                if let Some(files) = ex.files.as_deref() {
                    ex.name_near(files, req);
                }
                ActionOutcome::Failed(FailReason::NotFound)
            }
            Ok(facts) => {
                ex.put_detail(Detail::Recalled(facts));
                reported("memory")
            }
            Err(e) => failed(e),
        },
        ActionKind::Forget { query } => {
            let mine = match forget_mine(ex, query.as_str()) {
                Ok(count) => count,
                Err(e) => return failed(e),
            };
            match m.forget(query.as_str()) {
                Ok(gone) => {
                    ex.put_detail(Detail::Forgot(gone));
                    if gone.count + mine == 0 {
                        ActionOutcome::Failed(FailReason::NotFound)
                    } else {
                        reported("memory")
                    }
                }
                Err(e) => failed(e),
            }
        }
        _ => ActionOutcome::Unknown,
    })
}

/// «Забудь мой адрес» стирает и вписанное в «Мои данные»: где что лежит, хозяин помнить не обязан.
/// Сколько данных стёрто.
fn forget_mine<D, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    query: &str,
) -> Result<usize, HandsError> {
    let Some(pocket) = ex.pocket.as_ref() else {
        return Ok(0);
    };
    let mut pocket = pocket
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut count = 0;
    for part in alfred_pocket::Part::named_in(query) {
        if pocket.known().any(|known| known == part) || pocket.unread().contains(&part) {
            let gone = pocket.forget(part);
            gone.map_err(|_| HandsError::Failed("ваши данные остались в хранилище Windows"))?;
            count += 1;
            if let Some(windows) = &ex.own_windows {
                windows.forgot(part);
            }
        }
    }
    Ok(count)
}

/// Секундомер у Альфреда свой: службы дел для него не нужно.
fn stopwatch<D, C: Clock, L: IntentLog>(ex: &Executor<D, C, L>, op: WatchOp) -> ActionOutcome {
    let now = ex.clock.now();
    let shown = ex
        .watch
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .turn(op, now);
    ex.put_detail(Detail::Watch(shown));
    reported("tasks")
}

fn tasks<D, C: Clock, L: IntentLog>(ex: &Executor<D, C, L>, req: &ActionRequest) -> ActionOutcome {
    let Some(t) = ex.tasks.as_deref() else {
        return missing("дела");
    };
    ex.logged(req, || match &req.kind {
        ActionKind::Remind { after_secs, text } => t
            .remind(*after_secs, text.as_str())
            .map_or_else(failed, |p| ex.planned(p)),
        ActionKind::RemindAt {
            minute,
            either_half,
            day,
            text,
        } => match t.remind_at(*minute, *either_half, *day, text.as_str()) {
            Ok((at, planned)) => {
                ex.put_detail(Detail::Reminded(at));
                ex.planned(planned)
            }
            Err(e) => failed(e),
        },
        ActionKind::Timer { secs } => t.timer(*secs).map_or_else(failed, |p| ex.planned(p)),
        ActionKind::Wait { op } => match &**op {
            WaitOp::Start(plan) => match t.wait(plan) {
                Ok((note, planned)) => {
                    if let Some(n) = note {
                        ex.put_detail(Detail::Waiting(WaitReport::Noted(n)));
                    }
                    ex.planned(planned)
                }
                Err(e) => failed(e),
            },
            look @ (WaitOp::List | WaitOp::Agenda) => {
                let planned = matches!(look, WaitOp::Agenda);
                let titles = if planned { t.agenda() } else { t.waits() };
                match titles {
                    Ok(titles) => {
                        let rows = t.wait_rows(planned);
                        let listed = WaitReport::Listed {
                            titles,
                            rows,
                            planned,
                        };
                        ex.put_detail(Detail::Waiting(listed));
                        reported("tasks")
                    }
                    Err(e) => failed(e),
                }
            }
            WaitOp::Cancel(
                pick @ (WaitPick::Reminder(about) | WaitPick::Planned { about, .. }),
            ) => {
                let off = if let WaitPick::Planned { all, .. } = pick {
                    t.cancel_planned(about.as_str(), *all)
                } else {
                    t.cancel_reminder(about.as_str())
                };
                if let (Ok(ReminderOff::Gone(name)), Some(undo)) = (&off, t.take_undo()) {
                    let name = match pick {
                        WaitPick::Planned { .. } => name.clone(),
                        _ => format!("напоминание {name}").into(),
                    };
                    ex.undo.push(UndoEntry::Reminder(name, undo));
                }
                match off {
                    Ok(off) => {
                        let outcome = match &off {
                            ReminderOff::Gone(_) => reported("tasks"),
                            ReminderOff::Which(all) => ActionOutcome::Ambiguous {
                                candidates: all.len(),
                            },
                            ReminderOff::Absent(_) => ActionOutcome::Failed(FailReason::NotFound),
                        };
                        ex.put_detail(Detail::Waiting(WaitReport::Reminder(off)));
                        outcome
                    }
                    Err(e) => failed(e),
                }
            }
            WaitOp::Cancel(pick) => match t.cancel_waits(pick) {
                Ok(titles) => {
                    ex.put_detail(Detail::Waiting(WaitReport::Titles(titles)));
                    reported("tasks")
                }
                Err(e) => failed(e),
            },
        },
        ActionKind::Timers { op } => {
            let told = t.timers(*op);
            if let Some(undo) = t.take_undo() {
                ex.undo.push(UndoEntry::File(undo));
            }
            match told {
                Ok(r) => {
                    ex.put_detail(Detail::Timers(r));
                    reported("tasks")
                }
                Err(e) => failed(e),
            }
        }
        _ => ActionOutcome::Unknown,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_cuts_at_a_sentence() {
        let first = "Первое предложение о том, как устроена эта страница и зачем она нужна людям.";
        let text = format!(
            "{first} {}",
            "Дальше идёт длинный текст без конца. ".repeat(40)
        );
        let s = summary(&ForeignText::new(text)).map(|s| s.expose().to_owned());
        let s = s.unwrap_or_default();
        assert!(s.chars().count() <= SUMMARY_CHARS, "{}", s.chars().count());
        assert!(s.ends_with('.'), "{s}");
        assert!(s.starts_with(first));
    }

    #[test]
    fn summary_of_short_and_empty_pages() {
        assert_eq!(
            summary(&ForeignText::new("  Коротко.  ")).map(|s| s.expose().to_owned()),
            Some("Коротко.".to_owned())
        );
        assert!(summary(&ForeignText::new("   ")).is_none());
    }

    #[test]
    fn summary_without_punctuation_cuts_at_a_word() {
        let text = "слово ".repeat(200);
        let s =
            summary(&ForeignText::new(text)).map_or_else(String::new, |s| s.expose().to_owned());
        assert!(s.chars().count() <= SUMMARY_CHARS);
        assert!(s.ends_with("слово"), "{s}");
    }
}
