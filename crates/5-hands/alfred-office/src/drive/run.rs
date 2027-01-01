//! Выполнение задания: открыть документ и пройти операции по порядку.

use super::{
    Document, Obj, Options, Report, Res, Session, deck_map, deck_undo, excel, excel_backup,
    powerpoint, said,
    this_file::{NOT_THAT_FILE, ThisFile, is_it},
    word, word_map, word_undo,
};
use crate::com::{Com, ComError, Val};
use crate::ops::{App, Op, Spec};
use crate::patient::Patience;

/// Присоединиться к открытой программе или запустить её. `None`: правка нужна в файле, который дело
/// только что открыло, а у программы не открыто ничего. Взять активный документ или новый.
fn open<C: Com>(
    s: &Session<'_, C>,
    app: App,
    new_document: bool,
    file: Option<ThisFile>,
) -> Res<Option<Document<Obj<C>>>> {
    let in_file = file.is_some() && !new_document;
    let (application, started) = match s.com.attach(app.prog_id()) {
        Ok(a) => (a, false),
        // Занятая уже запущена: второй экземпляр ни к чему.
        Err(e @ (ComError::NotInstalled | ComError::Busy(_))) => return Err(e),
        Err(_) if in_file => return Ok(None),
        Err(_) => (s.com.create(app.prog_id())?, true),
    };
    let (collection, active) = app.documents();
    let documents = s.obj(&application, collection, &[])?;
    if in_file && s.number(&documents, "Count")? < 1.0 {
        return Ok(None);
    }
    // Окно показываем всегда: хозяин должен видеть работу. msoTrue = -1.
    let visible = if app == App::PowerPoint {
        Val::Int(-1)
    } else {
        Val::Bool(true)
    };
    s.put(&application, "Visible", visible)?;
    if app == App::Excel {
        // Запущенный нами Excel остаётся у хозяина после нашего ухода.
        let _ = s.put(&application, "UserControl", Val::Bool(true));
    }
    // Только что запущенную пустую программу убираем сразу, не дожидаясь документа. `PowerPoint`
    // один на всех: «запуск» может вернуть открытый хозяином, поэтому смотрим на документы.
    if started && s.number(&documents, "Count")? < 1.0 {
        let window = match app {
            App::Word => s
                .obj(&application, "ActiveWindow", &[])
                .and_then(|w| s.number(&w, "Hwnd")),
            App::PowerPoint | App::Excel => s.number(&application, "Hwnd"),
        };
        aside(s, app, &window, None);
    }
    let current = if new_document || s.number(&documents, "Count")? < 1.0 {
        None
    } else {
        match s.obj(&application, active, &[]) {
            Ok(document) => Some(document),
            // Документ есть, просто не отвечает: новый вместо него не заводится.
            Err(e @ ComError::Busy(_)) => return Err(e),
            Err(_) => None,
        }
    };
    let created = current.is_none();
    let document = match current {
        Some(d) => d,
        None => s.obj(&documents, "Add", &[])?,
    };
    // Окна хозяина не двигаем: переносим только окно нашего нового документа.
    if created {
        let window = s
            .item(&document, "Windows", 1)
            .and_then(|w| s.number(&w, "Hwnd"));
        aside(s, app, &window, Some(&document));
    }
    Ok(Some(Document {
        app: application,
        document,
        created,
    }))
}

/// Запустить `PowerPoint` заранее, пока мозг пишет: холодный запуск не должен задерживать первый
/// слайд. Уже открытую программу не трогает, презентацию не создаёт.
pub fn warm<C: Com>(com: &C, app: App) {
    let s = Session { com };
    if app != App::PowerPoint
        || matches!(
            com.attach(app.prog_id()),
            Ok(_) | Err(ComError::NotInstalled | ComError::Busy(_))
        )
    {
        return;
    }
    let Ok(application) = com.create(app.prog_id()) else {
        return;
    };
    // Невидимый `PowerPoint` закрылся бы, как только мы его отпустим. msoTrue = -1.
    // «Запуск» может вернуть открытый хозяином: его окно не двигаем.
    let empty = s.put(&application, "Visible", Val::Int(-1)).is_ok()
        && s.obj(&application, "Presentations", &[])
            .and_then(|decks| s.number(&decks, "Count"))
            .is_ok_and(|n| n < 1.0);
    if empty {
        aside(&s, app, &s.number(&application, "Hwnd"), None);
    }
}

/// `PowerPoint` на некоторых машинах отдаёт пустой `Hwnd` при видимом окне: тогда окно ищется
/// по классу рамки и имени презентации.
fn aside<C: Com>(s: &Session<'_, C>, app: App, window: &Res<f64>, document: Option<&Obj<C>>) {
    #[allow(clippy::cast_possible_truncation)]
    match window {
        Ok(window) if *window != 0.0 => s.com.aside(*window as i32),
        _ if app == App::PowerPoint => {
            let name = document.map(|d| s.text(d, "Name"));
            // Без имени нового документа не угадываем: окна хозяина не двигаем.
            if let Some(Err(_)) = name {
                return;
            }
            let name = name.and_then(Result::ok).unwrap_or_default();
            s.com.aside_titled("PPTFrameClass", &name);
        }
        _ => {}
    }
}

/// Выполнить проверенное задание. Ошибка — только если до документа не добрались; дальше каждая
/// неудачная операция записывается в отчёт.
pub fn run_job<C: Com>(
    com: &C,
    app: App,
    spec: &Spec,
    options: Options,
    cancelled: &dyn Fn() -> bool,
    progress: &dyn Fn(),
) -> Result<Report, ComError> {
    let mut ops = spec.ops.iter().cloned();
    run_stream(com, app, &mut || ops.next(), options, cancelled, progress)
}

/// То же, но операции приходят по одной, пока мозг пишет: `next` ждёт следующую, `None` —
/// больше не будет. Каждая уже проверена ([`crate::ops::Stream`]). Пустое задание ничего не
/// открывает.
pub fn run_stream<C: Com>(
    com: &C,
    app: App,
    next: &mut dyn FnMut() -> Option<Op>,
    options: Options,
    cancelled: &dyn Fn() -> bool,
    progress: &dyn Fn(),
) -> Result<Report, ComError> {
    let s = Session { com };
    // Что за задание, видно по первой операции кроме подгонки ширины.
    let mut first = Vec::new();
    while let Some(op) = next() {
        let decides = !matches!(op, Op::Autofit { .. });
        first.push(op);
        if decides {
            break;
        }
    }
    // «Стоп» раньше программы: не открывать её. Дописывание запоминает всё снова.
    if cancelled() {
        if options.resume && app == App::Excel {
            while let Some(op) = next() {
                first.push(op);
            }
            excel_backup::keep_left(first);
        }
        return Ok(Report {
            stopped: true,
            ..Report::default()
        });
    }
    if first.is_empty() {
        return Ok(Report::default());
    }
    let (doc, resumed) = if options.resume && app == App::Excel {
        let target = match excel_backup::target(&s) {
            Ok(target) => target,
            Err(e) => {
                let Some(hold) = com.patience().and_then(Patience::hold) else {
                    return Err(e);
                };
                // Ничего не тронуто: недоделанное ждёт следующего «доделай».
                while let Some(op) = next() {
                    first.push(op);
                }
                excel_backup::keep_left(first);
                return Err(ComError::Busy(hold));
            }
        };
        let doc = Document {
            app: target.app.clone(),
            document: target.book.clone(),
            created: false,
        };
        (doc, Some(target))
    } else if let Some(pin) = options.deck.filter(|_| app != App::Excel) {
        // Хозяин мог перейти в другую презентацию или документ: берётся то, что было в карте.
        let application = s.com.attach(app.prog_id())?;
        let (found, gone) = if app == App::Word {
            let found = word_map::pinned(pin)
                .and_then(|pin| word_map::open_named(&s, &application, &pin.name));
            (found, "того документа уже нет")
        } else {
            let found = deck_map::pinned(pin)
                .and_then(|pin| deck_map::open_named(&s, &application, &pin.name));
            (found, "той презентации уже нет")
        };
        let Some(document) = found else {
            return Ok(refused(gone));
        };
        let doc = Document {
            app: application,
            document,
            created: false,
        };
        (doc, None)
    } else {
        // Новая таблица идёт в новую книгу: в книге хозяина меняется только то, что он просил.
        let new_document =
            options.new_document || (app == App::Excel && !first.iter().any(Op::on_owner_table));
        // Первая неудача бывает мимолётной: программа только что закрыла прошлое дело. Занятую
        // уже ждали внутри вызова, а неустановленная не появится.
        let doc = match open(&s, app, new_document, options.file) {
            Err(ComError::Failed(_)) if !cancelled() => open(&s, app, new_document, options.file)?,
            done => done?,
        };
        let Some(doc) = doc else {
            return Ok(refused(NOT_THAT_FILE));
        };
        (doc, None)
    };
    let strange = |file| !is_it(&s, &doc.document, file);
    if resumed.is_none() && !doc.created && options.file.is_some_and(strange) {
        return Ok(refused(NOT_THAT_FILE));
    }
    crate::pdf::worked_on(app, s.text(&doc.document, "FullName").ok());
    // Документ до дела: по нему видно, что «верни как было» вернуло именно его.
    let before = (app == App::Word && !doc.created)
        .then(|| word_undo::before(&s, &doc.document))
        .flatten();
    // Запись отмены открыта раньше первой правки и закрывается на любом выходе.
    let undo = begin_undo(&s, app, &doc);
    let done = perform(
        &s,
        app,
        &doc,
        resumed.as_ref(),
        first,
        next,
        options,
        cancelled,
        progress,
    );
    if let Some(record) = &undo {
        let _ = s.call(record, "EndCustomRecord", &[]);
        // Правка могла лечь наполовину: вернуть надо и её.
        word_undo::keep(&s, &doc.document, before);
    }
    let (mut report, total) = done?;
    if options.reread && app == App::Word && !report.stopped {
        report.now = word_map::reread(&s, &doc.document);
    }
    if options.discard
        && doc.created
        && let Err(e) = s.discard(app, &doc.document)
    {
        report.failed.push((total, e.to_string()));
    }
    Ok(report)
}

/// Ничего не тронуто, и вот почему.
fn refused(why: &str) -> Report {
    Report {
        failed: vec![(0, why.to_owned())],
        ..Report::default()
    }
}

/// Сколько операций не вышло с запуска: по приросту задание из нескольких дел сверяет каждое.
static FAILED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// См. [`FAILED`].
#[must_use]
pub fn failed_ops() -> usize {
    FAILED.load(std::sync::atomic::Ordering::Acquire)
}

/// Операции задания по порядку в уже открытом документе; вторым числом — сколько их пришло.
#[allow(clippy::too_many_arguments)]
fn perform<C: Com>(
    s: &Session<'_, C>,
    app: App,
    doc: &Document<Obj<C>>,
    resumed: Option<&excel_backup::Target<Obj<C>>>,
    first: Vec<Op>,
    next: &mut dyn FnMut() -> Option<Op>,
    options: Options,
    cancelled: &dyn Fn() -> bool,
    progress: &dyn Fn(),
) -> Result<(Report, usize), ComError> {
    let in_place = options.in_place && !doc.created;
    let patience = s.com.patience();
    if let Some(patience) = patience {
        patience.step();
    }
    let mut report = Report::default();
    let mut hands = match app {
        App::PowerPoint => {
            let mut deck = powerpoint::Deck::new(s, doc, in_place)?;
            if let Some(pin) = options.deck.and_then(deck_map::pinned) {
                deck.originals = pin.slides;
            }
            Hands::PowerPoint(deck)
        }
        App::Word => {
            let pin = options.deck.and_then(word_map::pinned);
            // Курсор стоит в том документе, который впереди.
            let here = pin.as_ref().is_none_or(|pin| {
                s.obj(&doc.app, "ActiveDocument", &[])
                    .and_then(|front| s.text(&front, "FullName"))
                    .is_ok_and(|name| name == pin.name)
            });
            Hands::Word(word::Writer::new(
                s,
                doc,
                in_place && here,
                options.change_owner,
                pin.as_ref(),
            )?)
        }
        App::Excel => Hands::Excel(match &resumed {
            Some(t) => excel::Sheet::resume(s, t.app.clone(), t.sheet.clone(), t.owner),
            None => excel::Sheet::new(s, doc, &first, options.place)?,
        }),
    };
    // Лист не прочитан, потому что Excel занят, а не потому что таблицы нет.
    if let Hands::Excel(h) = &hands
        && (h.locked.is_some() || matches!(h.table, Some(Err(_))))
        && let Some(hold) = patience.and_then(Patience::hold)
    {
        return Err(ComError::Busy(hold));
    }
    // Доделка презентации: прошлый заход и его нетронутые слайды.
    let previous = (options.resume && app == App::PowerPoint)
        .then(excel_backup::deck)
        .flatten();
    let intact = previous
        .as_ref()
        .map_or_else(Vec::new, |built| deck_undo::intact(s, &doc.document, built));
    // Копия снята первым заходом: вторая сохранила бы уже правленое.
    if let Hands::PowerPoint(h) = &mut hands {
        h.copy = previous.as_ref().and_then(|built| built.copy.clone());
        h.may_delete = options.may_delete;
    }
    // Написанное на слайдах: с ним сверяют просьбу.
    let mut said = Vec::new();
    // Что осталось не выполненным: для «доделай».
    let mut left = Vec::new();
    let mut ops = Vec::new();
    let mut waiting = first.into_iter();
    // Excel занят или оборвал запись: остальное не пишется.
    let mut halted = false;
    while let Some(op) = waiting.next().or_else(&mut *next) {
        ops.push(op);
        let (i, op) = (ops.len() - 1, &ops[ops.len() - 1]);
        if halted && !cancelled() {
            FAILED.fetch_add(1, std::sync::atomic::Ordering::Release);
            progress();
        }
        if halted || cancelled() {
            // Остальное уже присланное не выполняется, но запоминается.
            report.stopped |= cancelled();
            // Остаток начатого нового листа без него самого лёг бы на лист хозяина.
            let lost = matches!(&hands, Hands::Excel(h) if h.onto.is_some())
                && op.fits_own_sheet()
                && !left.iter().any(|op| matches!(op, Op::NewSheet { .. }));
            if !lost {
                left.push(op.clone());
            }
            continue;
        }
        // Слайд дописан (или начинается следующий): проверить и только потом показать.
        if let Hands::PowerPoint(h) = &mut hands
            && matches!(
                op,
                Op::SlideDone {} | Op::AddSlide { .. } | Op::OnSlide { .. }
            )
        {
            h.finish_slide(s, &mut report, progress);
        }
        let forbidden = !options.may_delete
            && match op {
                Op::DeleteColumns { .. }
                | Op::DeleteRows { .. }
                | Op::DeleteParagraphs { .. }
                | Op::RemoveDuplicates { .. } => true,
                Op::ReplaceText { with, .. } => with.is_empty(),
                Op::EditParagraph(e) => e.text.as_ref().is_some_and(|t| t.trim().is_empty()),
                _ => false,
            };
        if let Some(patience) = patience {
            patience.step();
        }
        let done = match &mut hands {
            _ if forbidden => Err(ComError::Failed("удалять не просили".to_owned())),
            Hands::PowerPoint(h) => h.apply(s, op),
            Hands::Word(h) => h.apply(s, op),
            Hands::Excel(h) => h.apply(s, op),
        };
        if done.is_err() {
            FAILED.fetch_add(1, std::sync::atomic::Ordering::Release);
        }
        progress();
        match done {
            // Выбор листа — не работа: одна эта операция «готово» не значит.
            Ok(()) if matches!(op, Op::OnSheet {}) => {}
            Ok(()) => {
                report.done += 1;
                if app == App::PowerPoint {
                    said.extend(said::texts(op));
                }
            }
            Err(e) => {
                let hold = patience.and_then(Patience::hold);
                let unclear = patience.is_some_and(Patience::unclear);
                // По дороге причина могла стать обычным отказом.
                let why = hold.map_or(e, ComError::Busy);
                report.failed.push((i, why.to_string()));
                let half = unclear
                    || (app == App::Excel
                        && hold.is_some()
                        && patience.is_some_and(Patience::wrote));
                report.partial |= half;
                report.unclear |= unclear;
                if app == App::Excel && (hold.is_some() || unclear) {
                    report.busy = hold;
                    // Своя пустая книга уже открыта: с начала завелась бы вторая.
                    report.partial |= doc.created;
                    halted = true;
                }
                // Записанное наполовину повторяют, только если второй раз ляжет то же самое.
                let twice = half
                    && !matches!(
                        op,
                        Op::Range { .. } | Op::Fill { .. } | Op::CellStyle { .. }
                    );
                // Диаграмма, правило и новые листы могли лечь наполовину: повтор задвоил бы их.
                if !twice
                    && !matches!(
                        op,
                        Op::Chart(_)
                            | Op::Conditional { .. }
                            | Op::SplitSheets { .. }
                            | Op::Summary { .. }
                    )
                    && !matches!(&hands, Hands::Excel(h) if h.onto.is_some())
                {
                    left.push(op.clone());
                }
                // Без слайда следующие фигуры легли бы не туда.
                if matches!(op, Op::AddSlide { .. }) {
                    break;
                }
            }
        }
        if !options.pause.is_zero() {
            std::thread::sleep(options.pause);
        }
    }
    // Рука хозяина пока ждали следующую операцию.
    report.stopped |= cancelled();
    match &mut hands {
        Hands::Word(h) => {
            h.finish(s);
            if let Some(note) = h.note {
                report.failed.push((ops.len(), note.to_owned()));
            }
            // Одни пропуски делом не считаются; с картой мозг писал их по просьбе, и о
            // несделанном надо сказать.
            if h.skipped > 0 && (h.skipped == report.done || h.sees()) {
                report.done -= h.skipped;
                report
                    .failed
                    .push((0, "вид открытого документа менять не просили".to_owned()));
            }
        }
        Hands::PowerPoint(h) => {
            if !report.stopped {
                h.finish_slide(s, &mut report, progress);
            }
            // Пробный документ всё равно закроется: возвращать нечего.
            // Правка могла лечь наполовину: вернуть надо и её.
            if !options.discard && (report.done > 0 || !h.journal.is_empty()) {
                let journal = std::mem::take(&mut h.journal);
                let copy = h.copy.take();
                let built =
                    deck_undo::take(s, &doc.document, doc.created, &h.slides(), journal, copy)
                        .map(|built| built.with_texts(said));
                match (previous, built) {
                    (Some(first), then) => excel_backup::keep_deck(deck_undo::merge(
                        s,
                        &doc.document,
                        first,
                        then,
                        &intact,
                    )),
                    (None, Some(built)) => excel_backup::keep_deck(built),
                    // Прежнее дело не должно сойти за это.
                    (None, None) => excel_backup::forget(),
                }
            }
        }
        Hands::Excel(h) if !report.stopped && !halted && report.done > 0 => {
            // Узкий столбец прячет числа за решётками; лист наш, ширину подгоняем.
            let fitted = ops.iter().any(|o| matches!(o, Op::Autofit { .. }));
            if !fitted && excel::wrote_here(&ops) {
                let _ = h.apply_here(s, &Op::Autofit { range: None });
            }
            // Сверка по самой книге: то ли легло в ячейки.
            h.verify(s, &ops, &mut report);
            h.finish_own(s, &ops, &mut report);
            // Свой новый лист доводится кодом: мозгу это не поручается.
            h.polish(s, &ops);
        }
        Hands::Excel(_) => {}
    }
    if let Hands::Excel(h) = &mut hands {
        h.leave_own(s, report.stopped || halted);
        if let Some(t) = &resumed {
            let _ = excel_backup::update(s, &h.sheet, t.id, &h.added);
        } else {
            let before = excel_backup::current();
            h.keep_backup(s, doc);
            // Своей отмены нет (ничего не сделано): остаток не цеплять к прошлой таблице.
            if excel_backup::current() == before {
                left.clear();
            }
        }
        excel_backup::keep_left(left);
    }
    Ok((report, ops.len()))
}

/// Свободен ли курсор для вставки: в Word не в таблице, не в колонтитуле и не на особом
/// выделении. Ничего не меняет и программу не запускает.
pub fn cursor_free<C: Com>(com: &C, app: App) -> bool {
    if app != App::Word {
        return true;
    }
    let s = Session { com };
    // Word не запущен или документов нет: вставка пойдёт в новый.
    let Ok(application) = com.attach(app.prog_id()) else {
        return true;
    };
    let empty = s
        .obj(&application, "Documents", &[])
        .and_then(|d| s.number(&d, "Count"))
        .is_ok_and(|n| n < 1.0);
    empty || word::cursor(&s, &application).is_ok()
}

/// Всё задание отменяется одним шагом, и прежние шаги хозяина с ним не склеиваются. Не
/// вышло — отмена остаётся по операциям. Возвращает запись Word, которую надо закрыть.
fn begin_undo<C: Com>(s: &Session<'_, C>, app: App, doc: &Document<Obj<C>>) -> Option<Obj<C>> {
    match app {
        App::Word => {
            let record = s.obj(&doc.app, "UndoRecord", &[]).ok()?;
            let name = Val::Str("Альфред".to_owned());
            s.call(&record, "StartCustomRecord", &[name]).ok()?;
            Some(record)
        }
        App::PowerPoint => {
            let _ = s.call(&doc.app, "StartNewUndoEntry", &[]);
            None
        }
        App::Excel => None,
    }
}

enum Hands<O> {
    PowerPoint(powerpoint::Deck<O>),
    Word(word::Writer<O>),
    Excel(excel::Sheet<O>),
}
