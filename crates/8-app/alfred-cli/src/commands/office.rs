//! Родной Office: задание от мозга и `alfred --office-test`.
//!
//! Ни тема, ни содержимое документов в журнал не пишутся.

use std::process::ExitCode;

#[cfg(windows)]
use alfred_office::App;
#[cfg(windows)]
use alfred_office::Options;

#[cfg(all(windows, feature = "brain"))]
use crate::commands::ahead::Seen;

fn print(text: &str) {
    let _ = crate::setup::out::print_line(text);
}

/// Файл открыло это же дело: пока его окна нет, мозгу показали бы другой лист, а правка легла бы в
/// новую пустую книгу.
#[cfg(all(windows, feature = "brain"))]
fn shown(
    app: App,
    topic: &str,
    file: Option<alfred_office::ThisFile>,
    cancel: &dyn Fn() -> bool,
) -> Result<(), alfred_exec::HandsError> {
    let Some(file) = file.filter(|_| !alfred_office::wants_new(topic)) else {
        return Ok(());
    };
    if alfred_windows::office_shows(app, file, cancel) {
        return Ok(());
    }
    let why = alfred_office::NOT_THAT_FILE.to_owned();
    Err(alfred_exec::HandsError::Failed(why_not(&[(0, why)])))
}

/// Просьба мозгу, проверка (один повтор) и построение в программе. `Ok(None)` — до документа
/// добраться не вышло, можно идти обычным путём.
#[cfg(all(windows, feature = "brain"))]
pub(crate) fn design(
    app: App,
    topic: &str,
    (window, file): (Option<u64>, Option<alfred_office::ThisFile>),
    his: Option<bool>,
    cancel: &dyn Fn() -> bool,
) -> Result<Option<alfred_exec::Drew>, alfred_exec::HandsError> {
    use alfred_exec::HandsError;

    shown(app, topic, file, cancel)?;
    let new = his == Some(true);
    // Обычная просьба из словаря строится без мозга и всегда в открытом документе.
    if !new
        && let Some(spec) = alfred_office::quick(app, topic)
        && !alfred_office::speaks_of_saving(topic)
    {
        let options = Options {
            in_place: true,
            change_owner: true,
            reread: true,
            file,
            ..Options::default()
        };
        crate::commands::office_seen::begin(app, None);
        return match build(app, spec, options, cancel)? {
            Some(done) => Ok(Some(done)),
            None => Err(HandsError::Failed("программа не даёт управлять объектами")),
        };
    }
    // «Удали последний слайд»: номера по открытой презентации, сверять с просьбой нечего.
    if !new
        && let Some(deed) = alfred_office::slides_asked(app, topic)
        && let Some(map) = open_map(app)
        && let Some(spec) = deed.spec(&map.text)
        // Пока читалась карта, хозяин мог уйти в другое окно: тогда решает мозг.
        && window.is_some()
        && window == crate::commands::draw::front_now()
    {
        let options = Options {
            deck: Some(map.pin),
            may_delete: alfred_office::wants_delete(topic),
            file,
            ..Options::default()
        };
        return build(app, spec, options, cancel).map(|done| done.map(|d| honest(app, d)));
    }
    let system = alfred_plan::office_system(app.title());
    let source = crate::commands::draw::take_source();
    // Мозг макета, начавший вместе с первым, исполняет полные слова хозяина.
    let early = take_early(app, (topic, his), &source, window, cancel);
    if cancel() {
        return Ok(Some(alfred_exec::Drew::Stopped));
    }
    let new = new || matches!(&early, Some((_, Seen::Nothing, _)));
    let (phrase, mut sheet, mut deck, ahead) = match early {
        Some((phrase, Seen::Sheet(text, place), reply)) => {
            (Some(phrase), Some((text, place)), None, Some(reply))
        }
        Some((phrase, Seen::Deck(map), reply)) => (Some(phrase), None, Some(map), Some(reply)),
        Some((phrase, Seen::Nothing, reply)) => (Some(phrase), None, None, Some(reply)),
        None => (None, None, None, None),
    };
    let by_phrase = his.is_some() || phrase.is_some();
    let topic = phrase.as_deref().unwrap_or(topic);
    let mut options = Options {
        new_document: new || alfred_office::wants_new(topic),
        change_owner: alfred_office::wants_change(topic),
        // Удалять хозяйское можно только по его прямым словам.
        may_delete: alfred_office::wants_delete(topic),
        reread: true,
        file,
        ..Options::default()
    };
    // Открытую презентацию и документ мозг видит картой и может править готовое.
    if !options.new_document && deck.is_none() {
        deck = open_map(app);
    }
    let before = deck;
    // Открытый лист тоже, а не угадывает его.
    if app == App::Excel && !options.new_document && sheet.is_none() {
        let look = || alfred_windows::excel_map(crate::commands::draw::free_cloud(), false);
        let mut seen = look();
        // Хозяин ничем его не держит: Excel ещё загружается или считает, это скоро пройдёт.
        let until = std::time::Instant::now() + std::time::Duration::from_secs(8);
        while seen == Err(Some(alfred_office::Hold::Other))
            && !cancel()
            && std::time::Instant::now() < until
        {
            seen = look();
        }
        sheet = match seen {
            Ok(map) => Some(map),
            // Без листа мозг писал бы вслепую, а записать всё равно некуда.
            Err(Some(hold)) => return Err(HandsError::Failed(hold.said())),
            Err(None) => None,
        };
    }
    // Что бы хозяин ни открыл, пока мозг пишет, правки идут туда, откуда карта.
    options.deck = before.as_ref().map(|map| map.pin);
    // Презентации ещё нет: программа поднимается, пока мозг пишет первый слайд.
    if app == App::PowerPoint && before.is_none() {
        alfred_windows::office_warm(app);
    }
    let map = before.as_ref().map(|map| map.text.as_str());
    crate::commands::office_seen::begin(app, map.or(sheet.as_ref().map(|s| s.0.as_str())));
    let place = sheet.as_ref().and_then(|s| s.1);
    // Первая строка `draw` этого хода уже сохранила: второй раз не нужно.
    let saved = ahead.is_none()
        && crate::commands::ahead::covered(app, window)
            .is_some_and(|c| alfred_office::save_request(&c.reply).is_some());
    let done = stream_design(
        app,
        topic,
        (&system, &source),
        (map, sheet),
        (ahead, by_phrase, window),
        options,
        cancel,
    )?;
    Ok(done.map(|done| save_after(app, (topic, saved), place, done, cancel)))
}

/// Правка кончилась: сохранить файл, если просили и его. Недоделанное не сохраняется.
#[cfg(all(windows, feature = "brain"))]
fn save_after(
    app: App,
    (topic, saved): (&str, bool),
    place: Option<u64>,
    done: alfred_exec::Drew,
    cancel: &dyn Fn() -> bool,
) -> alfred_exec::Drew {
    use crate::commands::{ahead, office_save, office_seen};
    use alfred_exec::{Drew, SavedAs};
    use alfred_office::{SaveAs, Source};

    let ask = office_seen::take_save();
    if ask.is_none() && alfred_office::wants_save(topic) {
        return save_itself(app, done, cancel);
    }
    if matches!(done, Drew::Stopped | Drew::Told { .. })
        || (ask.is_none()
            && (saved || !(alfred_office::wants_pdf(topic) || alfred_office::wants_copy(topic))))
    {
        return done;
    }
    let (whole, beside) = (
        done.whole(),
        ask.as_ref()
            .and_then(|ask| office_save::pdf_beside(ask, topic)),
    );
    let save = |ask: Option<alfred_office::SaveRequest>, done: Drew| {
        let pdf = ask.as_ref().map_or_else(
            || alfred_office::wants_pdf(topic),
            |ask| ask.kind == SaveAs::Pdf,
        );
        let what = if pdf { "PDF" } else { "копия" };
        let file = match ask {
            None => Err(office_save::FORGOTTEN),
            Some(_) if !whole => Err(office_save::NOT_WHOLE),
            // Правка уже стоит, и «стоп» касается только файла.
            Some(_) if cancel() => Err("вы остановили"),
            Some(ask) => save_file(app, ask, Source::Edited(place)),
        };
        let file = match file {
            Ok((name, said, numbered)) => {
                office_seen::file(format!("{what}: файл «{name}» сохранён {said}"));
                Ok(office_save::placed(&said, numbered).into())
            }
            Err(why) => {
                ahead::not_saved();
                office_seen::file(format!("{what}: файл НЕ сохранён, {why}"));
                Err(why.into())
            }
        };
        Drew::Saved {
            rest: Box::new(done),
            what: if pdf { SavedAs::Pdf } else { SavedAs::Copy },
            file,
        }
    };
    let done = save(ask, done);
    match beside {
        Some(pdf) => save(Some(pdf), done),
        None => done,
    }
}

/// «…и сохрани»: сам документ под его же именем.
#[cfg(all(windows, feature = "brain"))]
fn save_itself(app: App, done: alfred_exec::Drew, cancel: &dyn Fn() -> bool) -> alfred_exec::Drew {
    use crate::commands::{ahead, office_save, office_seen};
    use alfred_exec::Drew;

    if matches!(done, Drew::Stopped | Drew::Told { .. }) {
        return done;
    }
    let file = if !done.whole() {
        Err(office_save::NOT_WHOLE)
    } else if cancel() {
        Err("вы остановили")
    } else {
        alfred_windows::office_save_itself(app)
    };
    match file {
        Ok(()) => office_seen::file("файл сохранён под своим именем".to_owned()),
        Err(why) => {
            ahead::not_saved();
            office_seen::file(format!("файл НЕ сохранён: {why}"));
        }
    }
    Drew::Saved {
        rest: Box::new(done),
        what: alfred_exec::SavedAs::Itself,
        file: file.map(|()| "".into()).map_err(Into::into),
    }
}

/// Имя нового файла, куда он лёг и пришлось ли добавить к имени цифру.
#[cfg(all(windows, feature = "brain"))]
fn save_file(
    app: App,
    ask: alfred_office::SaveRequest,
    source: alfred_office::Source,
) -> Result<(String, String, bool), &'static str> {
    let known = |place: alfred_files::KnownFolder| place.resolve();
    let (folder, said) = crate::commands::office_save::folder(ask.folder.as_deref(), &known)?;
    let file = alfred_windows::office_save(app, ask, folder, source)?;
    Ok((file.name, said.into_owned(), file.numbered))
}

/// Сохранить открытый документ под именем, которое уже назвал мозг: макет для этого не нужен.
#[cfg(all(windows, feature = "brain"))]
pub(crate) fn save_open(
    app: App,
    name: &str,
    folder: &str,
) -> Result<alfred_exec::FileDone, alfred_exec::HandsError> {
    use alfred_office::{SaveAs, Source};

    let ask = crate::commands::office_save::asked(name, folder);
    // PDF у Excel снимается с листа, который впереди сейчас.
    let sheet = (app == App::Excel && ask.kind == SaveAs::Pdf).then(|| {
        alfred_windows::excel_map(crate::commands::draw::free_cloud(), false)
            .ok()?
            .1
    });
    let (name, said, numbered) = save_file(app, ask, Source::Shown(sheet.flatten()))
        .map_err(alfred_exec::HandsError::Failed)?;
    let said = crate::commands::office_save::placed(&said, numbered);
    Ok(alfred_exec::FileDone {
        name: format!("{name} {said}").into(),
        undo: None,
        inside: None,
    })
}

/// Карта открытой презентации или документа Word; у листа Excel своя.
#[cfg(all(windows, feature = "brain"))]
fn open_map(app: App) -> Option<alfred_office::DeckMap> {
    match app {
        App::PowerPoint => alfred_windows::office_deck_map(false),
        App::Word => alfred_windows::office_document_map(),
        App::Excel => None,
    }
}

/// Начать думать над словами хозяина, пока первый мозг решает, о чём они: просьба, прочитанные файлы
/// и карта открытого документа уходят мозгу макета сейчас. Без уверенности (`Perhaps`) карта сперва
/// сверяется с просьбой здесь: нет в таблице названного, и она никуда не уходит. Зовётся так только
/// для Excel. `past` — прошлое дело в этом окне. Исполнится это только в [`design`].
#[cfg(all(windows, feature = "brain"))]
pub(crate) fn think(
    begun: alfred_office::Begun,
    of: alfred_exec::DraftOf,
    (window, past): (Option<u64>, Option<String>),
) {
    use crate::commands::ahead::{Ahead, Early, put};
    use crate::commands::named::names_part;
    use alfred_exec::DraftOf;

    let (show, seen) = std::sync::mpsc::channel();
    let app = begun.app;
    let (words, source) = (begun.phrase.clone(), begun.source.clone());
    let today = crate::commands::ahead::today();
    let mut user = match of {
        DraftOf::New => alfred_plan::office_fresh_user(&words, app.title(), &today),
        DraftOf::Open | DraftOf::Perhaps => {
            alfred_plan::office_early_user(&words, app.title(), &today, past.as_deref())
        }
    };
    let reply = Ahead::start(move |stop, give| {
        let started = std::time::Instant::now();
        let map = if of == DraftOf::New {
            Seen::Nothing
        } else if app == App::Excel {
            let (text, place) =
                alfred_windows::excel_map(crate::commands::draw::free_cloud(), false).ok()?;
            if of == DraftOf::Perhaps && !names_part(&words, &text) {
                return None;
            }
            user.push('\n');
            user.push_str(&text);
            Seen::Sheet(text, place)
        } else {
            let map = open_map(app)?;
            user.push_str(&alfred_plan::open_context(app.title(), &map.text));
            Seen::Deck(map)
        };
        user.push_str(&source);
        let mapped = started.elapsed().as_millis();
        show.send(map).ok()?;
        if stop() {
            return None;
        }
        let mut first = None;
        let system = alfred_plan::office_system(app.title());
        let reply = crate::commands::draw::ask_brain_stream(&system, &user, stop, &mut |chunk| {
            first.get_or_insert_with(|| started.elapsed().as_millis());
            give(chunk);
        });
        if let (Some(first), false) = (first, stop()) {
            let all = started.elapsed().as_millis();
            eprintln!("(макет наперёд: карта {mapped} мс, первый токен {first} мс, весь {all} мс)");
        }
        reply
    });
    if let Some(reply) = reply {
        put(Early {
            begun,
            window,
            seen,
            reply,
        });
    }
}

/// Начатое в [`think`], если первый мозг сказал то же, прочитано с тех пор ничего не было и мозг
/// макета взялся: слова хозяина, что было видно, и ответ. Назвал первый мозг место или данные,
/// которых в словах хозяина нет, и ответ сперва дочитывается: про то же ли он.
#[cfg(all(windows, feature = "brain"))]
fn take_early(
    app: App,
    (topic, his): (&str, Option<bool>),
    source: &str,
    window: Option<u64>,
    cancel: &dyn Fn() -> bool,
) -> Option<(String, Seen, crate::commands::ahead::Ahead)> {
    let (mut early, added) = crate::commands::ahead::take(app, (topic, his), source, window)?;
    // Своими словами первый мозг мог сказать об открытом. Таблица и так идёт в новую книгу.
    if early.begun.new
        && his.is_none()
        && app != App::Excel
        && !alfred_office::wants_new(topic)
        && open_map(app).is_some()
    {
        eprintln!("(макет наперёд не пригодился: в программе открыт другой документ)");
        return None;
    }
    if !early.reply.took_it(cancel) {
        eprintln!("(макет наперёд не пригодился: мозг макета не взялся)");
        return None;
    }
    // Карта отдана раньше первого куска ответа.
    let seen = early.seen.try_recv().ok()?;
    let same = |reply: &str| added.is_in(reply, seen.text());
    if !added.is_empty() && !early.reply.whole(cancel).is_some_and(same) {
        eprintln!("(макет наперёд не пригодился: первый мозг назвал другое место)");
        return None;
    }
    Some((early.begun.phrase, seen, early.reply))
}

/// Есть ли что доделывать после прошлой таблицы.
#[cfg(all(windows, feature = "brain"))]
pub(crate) fn has_unfinished() -> bool {
    alfred_office::has_left() || alfred_office::has_unfinished()
}

#[cfg(all(windows, feature = "brain"))]
pub(crate) fn forget_unfinished() {
    alfred_office::forget_unfinished();
    alfred_office::forget_left();
}

#[cfg(all(not(windows), feature = "brain"))]
#[allow(dead_code)]
pub(crate) fn has_unfinished() -> bool {
    false
}

/// «Доделай»: невыполненные операции и заново исправленные неверные идут в ту же таблицу, если
/// её с тех пор не меняли.
#[cfg(all(windows, feature = "brain"))]
pub(crate) fn resume(
    cancel: &dyn Fn() -> bool,
) -> Result<alfred_exec::Drew, alfred_exec::HandsError> {
    use alfred_exec::{Drew, HandsError};
    use alfred_windows::{OfficeFail, OfficeJob};

    const CUT: &str = "остальное мозг тогда не прислал, повторите просьбу";
    let saved = alfred_office::take_unfinished();
    let left = alfred_office::take_left();
    // Оборванный ответ продолжается с места обрыва, поэтому сначала считается недоделанным.
    let mut cut = saved.as_ref().is_some_and(|u| u.cut);
    let kept = saved.clone();
    let again = saved.filter(|u| !u.rejected.is_empty() || (u.cut && !u.reply.is_empty()));
    if left.is_empty() && again.is_none() {
        return Err(HandsError::Refused(CUT));
    }
    let app = App::Excel;
    crate::commands::office_seen::begin(app, None);
    let options = Options {
        resume: true,
        ..Options::default()
    };
    let job = OfficeJob::start(app, options)
        .map_err(|_| HandsError::Failed("программа не даёт управлять объектами"))?;
    job.push(left);
    let mut unfixed = 0;
    let mut nothing = false;
    if let Some(u) = again {
        let system = alfred_plan::office_system(app.title());
        let user = if u.cut {
            rest_user(&u.topic, &u.reply, &u.rejected)
        } else {
            fix_user(&u.topic, &u.reply, "ops", &u.rejected)
        };
        let mut stream = alfred_office::Stream::new(app);
        let mut got = 0;
        let reply = crate::commands::draw::ask_brain_stream(&system, &user, cancel, &mut |chunk| {
            if let Ok(ops) = stream.push(chunk) {
                got += ops.len();
                job.push(ops);
            }
        });
        if cancel() {
            drop(job);
            return Ok(Drew::Stopped);
        }
        let wrong = stream.rejected().len();
        nothing = u.cut && reply.is_some() && stream.says_nothing();
        let whole = match stream.finish() {
            Ok(rest) if reply.is_some() => {
                got += rest.len();
                job.push(rest);
                true
            }
            _ => false,
        };
        if u.cut {
            cut = !whole && !nothing;
            unfixed = wrong;
        } else {
            unfixed = u.rejected.len().saturating_sub(got);
        }
    }
    let result = job.finish(cancel);
    crate::commands::office_seen::note(&result);
    match result {
        Ok(report) if report.stopped => Ok(Drew::Stopped),
        Ok(report) if report.unclear && report.done == 0 => Err(HandsError::Unclear),
        Ok(report) if (report.busy.is_some() || report.unclear) && torn(&report).is_some() => {
            Ok(Drew::Short {
                place: app.title().into(),
                missing: torn(&report).unwrap_or_default().into(),
            })
        }
        Ok(report) if report.done > 0 && cut => Ok(Drew::Short {
            place: app.title().into(),
            missing: "остальное мозг не прислал, повторите просьбу".into(),
        }),
        Ok(report) if report.done > 0 => Ok(Drew::Made {
            place: app.title().into(),
            failed: report.failed.len() + unfixed,
        }),
        // Оборвался самый конец ответа: всё нужное уже стоит.
        Ok(report) if nothing && report.failed.is_empty() => Ok(Drew::Made {
            place: app.title().into(),
            failed: 0,
        }),
        Ok(report) => Err(HandsError::Failed(
            report
                .busy
                .map_or("доделать не получилось", alfred_office::Hold::said),
        )),
        // Ничего не тронуто: «доделай» сработает, когда хозяин закончит.
        Err(OfficeFail::NotStarted(alfred_office::ComError::Busy(hold))) => {
            if let Some(kept) = kept {
                alfred_office::keep_unfinished(None, kept);
            }
            Err(HandsError::Failed(hold.said()))
        }
        Err(OfficeFail::Hung) => Err(HandsError::Failed("программа перестала отвечать")),
        Err(OfficeFail::Unavailable | OfficeFail::NotStarted(_)) => Err(HandsError::Refused(
            "доделать нечего: этой таблицы нет среди открытых или её меняли",
        )),
    }
}

#[cfg(all(not(windows), feature = "brain"))]
#[allow(dead_code)]
pub(crate) fn resume(
    _cancel: &dyn Fn() -> bool,
) -> Result<alfred_exec::Drew, alfred_exec::HandsError> {
    Err(alfred_exec::HandsError::Failed("только на Windows"))
}

#[cfg(all(not(windows), feature = "brain"))]
#[allow(dead_code)]
pub(crate) fn forget_unfinished() {}

/// Сколько раз просить ответ целиком, пока ничего не выполнено.
#[cfg(all(windows, feature = "brain"))]
const ASKS: usize = 2;

/// Дело потоком: каждая дописанная и проверенная операция уходит в программу сразу, пока мозг
/// пишет остальное, и таблица строится на глазах. После первой неверной операции остальные
/// ждут: мозг исправляет только неверные по номерам, и всё идёт дальше в прежнем порядке.
/// Оборванное дело убирается одним «верни как было» (бросок `job`).
#[cfg(all(windows, feature = "brain"))]
#[allow(clippy::too_many_lines)]
fn stream_design(
    app: App,
    topic: &str,
    (system, source): (&str, &str),
    (deck, sheet): (Option<&str>, Option<(String, Option<u64>)>),
    (mut ahead, by_phrase, window): (Option<crate::commands::ahead::Ahead>, bool, Option<u64>),
    options: Options,
    cancel: &dyn Fn() -> bool,
) -> Result<Option<alfred_exec::Drew>, alfred_exec::HandsError> {
    use crate::commands::excel_memory;
    use crate::commands::excel_memory::After;
    use alfred_exec::{Drew, HandsError};
    use alfred_office::{Op, Unfinished, ending};
    use alfred_windows::{OfficeFail, OfficeJob};

    let begun = std::time::Instant::now();
    // Первая строка `draw` этого хода уже исполнила полные слова хозяина: вторая доделывает.
    let covered = ahead
        .is_none()
        .then(|| crate::commands::ahead::covered(app, window))
        .flatten();
    let (part, his_words) = if by_phrase {
        let today = crate::commands::ahead::today();
        (
            alfred_plan::OFFICE_ONLY_PART,
            alfred_plan::office_his_words(&today),
        )
    } else {
        ("", String::new())
    };
    let new = options.new_document;
    // Несколько выученных дел одной просьбой: по частям, без мозга.
    if app == App::Excel
        && covered.is_none()
        && !options.new_document
        && source.is_empty()
        && let Some(map) = sheet.as_ref()
        && excel_memory::recall(topic, &map.0).is_none()
        && let Some(done) = crate::commands::office_parts::run(topic, map, &options, cancel)
    {
        return done;
    }
    let mut job: Option<OfficeJob> = None;
    let mut options = Some(Options {
        place: sheet.as_ref().and_then(|map| map.1),
        ..options
    });
    let mut started_fail: Option<OfficeFail> = None;
    let open = |job: &mut Option<OfficeJob>,
                options: &mut Option<Options>,
                fail: &mut Option<OfficeFail>| {
        if job.is_none() && fail.is_none() {
            match OfficeJob::start(app, options.take().unwrap_or_default()) {
                Ok(j) => *job = Some(j),
                Err(e) => *fail = Some(e),
            }
        }
    };
    forget_unfinished();
    // «Доделай» есть только для таблиц и только для таблицы этого дела.
    let before = alfred_office::table_id();
    let keep = |reply: String, rejected: Vec<(usize, String)>, cut: bool| {
        let topic = topic.to_owned();
        app == App::Excel
            && alfred_office::keep_unfinished(
                before,
                Unfinished {
                    topic,
                    reply,
                    rejected,
                    cut,
                },
            )
    };
    // Чего не хватает: запоминается, когда дело кончится и у таблицы появится копия.
    let mut lacking: Option<(String, Vec<(usize, String)>)> = None;
    let mut why: Option<String> = None;
    let mut pending: Option<Box<ending::Pending>> = None;
    let mut cut = false;
    let mut last_reply = String::new();
    let mut asks = 0;
    // Выученный приём: операции для этого листа без мозга; `true` — вышел уже на двух таблицах.
    let learned = sheet
        .as_ref()
        .filter(|_| app == App::Excel && covered.is_none() && source.is_empty())
        .and_then(|map| excel_memory::recall(topic, &map.0));
    let known = learned.as_ref().map(|found| found.1);
    let mut recalled = learned.map(|found| found.0);
    if recalled.is_some() {
        // Начатое наперёд не нужно: брошенный ответ останавливает мозг.
        drop(ahead.take());
    }
    while asks < ASKS {
        let mut user = alfred_plan::office_user(topic, why.as_deref());
        user.push_str(&his_words);
        if let Some(map) = deck {
            user.push_str(&alfred_plan::open_context(app.title(), map));
        }
        if let Some(sheet) = &sheet {
            user.push('\n');
            user.push_str(&sheet.0);
        }
        user.push_str(source);
        if let Some(done) = &covered {
            user.push_str(&alfred_plan::office_covered(&done.phrase, &done.reply));
        }
        let mut stream = alfred_office::Stream::new(app);
        let (mut broken, mut live, mut held): (bool, Vec<Op>, Vec<Op>) =
            (false, Vec::new(), Vec::new());
        let mut written = String::new();
        let mut on_chunk = |chunk: &str| {
            written.push_str(chunk);
            if broken {
                return;
            }
            let Ok(ops) = stream.push(chunk) else {
                broken = true;
                return;
            };
            // Доделка уже исполненного не повторяет то, что удвоилось бы (цены ещё на 5 %).
            let ops = match &covered {
                Some(done) => alfred_office::mend(ops, &done.reply),
                None => ops,
            };
            if ops.is_empty() {
                return;
            }
            if !stream.rejected().is_empty() || !held.is_empty() {
                held.extend(ops);
                return;
            }
            open(&mut job, &mut options, &mut started_fail);
            if let Some(j) = job.as_ref() {
                live.extend_from_slice(&ops);
                j.push(ops);
            }
        };
        let early = ahead.take();
        let was_early = early.is_some();
        let reply = match (recalled.take(), early) {
            (Some(ops), _) => {
                on_chunk(&ops);
                Some(ops)
            }
            (None, Some(early)) => early.follow(cancel, &mut on_chunk),
            (None, None) => {
                crate::commands::draw::ask_brain_stream(system, &user, cancel, &mut on_chunk)
            }
        };
        if cancel() {
            if let Some(job) = job {
                put_off(job, held);
                keep(written, stream.rejected().to_vec(), true);
            }
            return Ok(Some(Drew::Stopped));
        }
        if started_fail.is_some() {
            break;
        }
        // Начатый наперёд ответ оборвался, ничего не сделав: обычная просьба ещё не звучала.
        if was_early && reply.is_none() && job.is_none() {
            continue;
        }
        asks += 1;
        let save = reply.as_deref().and_then(alfred_office::save_request);
        if covered.is_some()
            && save.is_none()
            && job.is_none()
            && reply.is_some()
            && stream.says_nothing()
        {
            return Ok(Some(Drew::Made {
                place: app.title().into(),
                failed: 0,
            }));
        }
        if reply.is_none() && job.is_none() {
            return Err(HandsError::Failed("мозг не дал макет"));
        }
        last_reply = reply.clone().unwrap_or_default();
        if app == App::Excel
            && job.is_some()
            && let Some(map) = sheet.as_ref()
        {
            excel_memory::doing(topic, &map.0, &last_reply);
        }
        // «Сохрани как PDF»: новый файл рядом, документ не меняется.
        if job.is_none()
            && stream.rejected().is_empty()
            && let Some(ask) = save
        {
            if asks < ASKS && covered.is_none() && alfred_intent::parts(topic) > 1 {
                why = Some(alfred_plan::OFFICE_SAVE_ALONE.to_owned());
                continue;
            }
            let place = sheet.as_ref().and_then(|map| map.1);
            return save_alone(app, (ask, topic), place, &last_reply).map(Some);
        }
        // Вопрос, а не правка: в документе ничего не тронуто.
        if job.is_none()
            && stream.rejected().is_empty()
            && let Some(text) = alfred_office::answer_text(&last_reply)
        {
            // Частей в просьбе несколько, а пришёл один ответ: правка могла потеряться.
            if asks < ASKS && covered.is_none() && alfred_intent::parts(topic) > 1 {
                why = Some(alfred_plan::OFFICE_ANSWER_ALONE.to_owned());
                continue;
            }
            let said = if app == App::Excel {
                match alfred_windows::excel_answer(sheet.as_ref().and_then(|map| map.1), &text) {
                    Err(Some(busy)) => return Err(HandsError::Failed(busy.said())),
                    said => said.ok(),
                }
            } else {
                alfred_office::plain_answer(&text)
            };
            return said.map_or(
                Err(HandsError::Failed("ответ по документу не посчитался")),
                |t| {
                    Ok(Some(Drew::Told {
                        text: alfred_web::ForeignText::new(t),
                        own: app == App::Excel,
                    }))
                },
            );
        }
        if job.is_none() && last_reply.contains("\"cannot\"") && last_reply.contains("\"source\"") {
            return Err(HandsError::Failed(alfred_exec::NO_SOURCE));
        }
        if job.is_none() && last_reply.contains("\"cannot\"") {
            return Err(HandsError::Refused(cannot(app, &last_reply, deck)));
        }
        let rejected = stream.rejected().to_vec();
        match ending::end(stream, reply, &live, held) {
            ending::End::Whole(rest) => {
                if !rest.is_empty() {
                    open(&mut job, &mut options, &mut started_fail);
                    if let Some(j) = job.as_ref() {
                        j.push(rest);
                    }
                }
                break;
            }
            ending::End::Fix(p) => {
                pending = Some(p);
                break;
            }
            ending::End::Again(e) => why = Some(e),
            // Что-то уже выполняется: заново целиком не просить, довести то, что есть.
            ending::End::Cut(held) => {
                if let Some(j) = job.as_ref() {
                    j.push(held);
                }
                lacking = Some((written, rejected));
                cut = true;
                break;
            }
        }
    }
    if let Some(e) = started_fail {
        return match e {
            OfficeFail::Hung => Err(HandsError::Failed("программа перестала отвечать")),
            OfficeFail::NotStarted(why) => Err(not_started(&why)),
            OfficeFail::Unavailable => Ok(None),
        };
    }
    // Учимся только на деле по полным словам хозяина, вышедшем с первого ответа.
    // Правка и вопрос в одной просьбе: ответ прозвучит, когда правка выйдет. Он верен для этого листа
    // и этого дня, поэтому приёмом такое дело не становится.
    let answer = alfred_office::answer_text(&last_reply);
    let save = alfred_office::save_request(&last_reply);
    // Сверка судит только документ: файл сохраняется после неё. Числа она сверяет с прочитанным.
    let part = if save.is_some() {
        alfred_plan::OFFICE_ONLY_PART
    } else {
        part
    };
    let part = &*format!("{part}{source}");
    let learnable = by_phrase
        && asks == 1
        && !cut
        && pending.is_none()
        && covered.is_none()
        && answer.is_none()
        && save.is_none()
        // Взятое из файла верно для этого файла и в приёмы не ложится.
        && source.is_empty();
    let after = if known.is_some() {
        After::Replayed
    } else {
        After::Fresh
    };
    let note = |clean: bool, reply: &str| {
        let Some(map) = sheet.as_ref() else { return };
        match (&after, clean) {
            (After::Replayed, false) => excel_memory::failed(topic, &map.0),
            (After::Replayed, true) => excel_memory::learn(topic, &map.0, reply, &after),
            (_, true) if learnable => excel_memory::learn(topic, &map.0, reply, &after),
            _ => {}
        }
    };
    // Неверные операции: мозг даёт только исправленные, затем хвост идёт по порядку.
    let mut unfixed = 0;
    if let Some(p) = pending {
        let kind = if p.by_slides { "slides" } else { "ops" };
        let mut user = fix_user(topic, &p.reply, kind, &p.rejected);
        user.push_str(source);
        if let Some(map) = deck {
            user.push_str(&alfred_plan::open_context(app.title(), map));
        }
        let mut stream = p.fixes;
        let mut fixed: Vec<Op> = Vec::new();
        let reply = crate::commands::draw::ask_brain_stream(system, &user, cancel, &mut |chunk| {
            if let Ok(ops) = stream.push(chunk) {
                fixed.extend(ops);
            }
        });
        if cancel() {
            if let Some(job) = job {
                put_off(job, p.held.concat());
                keep(p.reply, p.rejected, false);
            }
            return Ok(Some(Drew::Stopped));
        }
        let wrong_at: Vec<usize> = stream.rejected().iter().map(|r| r.0).collect();
        // Вместо слайдов пришли операции или наоборот: места таким исправлениям нет.
        let same_kind = stream.by_slides() == p.by_slides;
        if reply.is_some()
            && let Ok(rest) = stream.finish()
        {
            fixed.extend(rest);
        }
        let slots = if same_kind {
            ending::slots(ending::units(fixed, p.by_slides), &wrong_at)
        } else {
            Vec::new()
        };
        // Что мозг не исправил: негодное в его ответе и то, до чего он не дошёл.
        let still = ending::still_wrong(&p.rejected, &slots);
        unfixed = still.len();
        let rest = ending::merged_tail(p.live, p.held, &p.rejected, slots).concat();
        if !still.is_empty() {
            lacking = Some((p.reply, still));
        }
        if !rest.is_empty() {
            open(&mut job, &mut options, &mut started_fail);
            if let Some(j) = job.as_ref() {
                j.push(rest);
            }
        }
        if let Some(OfficeFail::NotStarted(why)) = &started_fail {
            return Err(not_started(why));
        }
        if started_fail.is_some() {
            return Ok(None);
        }
    }
    let Some(job) = job else {
        return Err(HandsError::Failed("макет не прошёл проверку"));
    };
    if let Some(text) = answer {
        let place = sheet.as_ref().and_then(|map| map.1);
        crate::commands::office_seen::answer(text, place);
    }
    if let Some(save) = save {
        crate::commands::office_seen::save(save);
    }
    let result = job.finish(cancel);
    let can_resume = lacking.is_some_and(|(reply, rejected)| keep(reply, rejected, cut));
    // Список на месте, не вышел только его счёт: так и сказать, а не «элемент не вышел».
    let numbering = unfixed == 0
        && matches!(&result, Ok(r) if matches!(&r.failed[..], [(_, why)] if why == alfred_office::NUMBERING));
    let interrupted = matches!(&result, Ok(r) if r.busy.is_some() || r.unclear);
    let done = report(app, result, unfixed)?;
    // Прерванное занятым Excel о самом приёме ничего не говорит.
    if app == App::Excel
        && !interrupted
        && !matches!(done, Some(Drew::Made { failed: 0, .. }))
        && !cancel()
    {
        note(false, &last_reply);
    }
    if by_phrase && !cut && (interrupted || matches!(done, Some(Drew::Made { .. }))) {
        let window = if new {
            crate::commands::draw::front_now()
        } else {
            window
        };
        crate::commands::ahead::cover(crate::commands::ahead::Covered {
            app,
            window,
            phrase: topic.to_owned(),
            reply: last_reply.clone(),
        });
    }
    if cut && let Some(Drew::Made { place, .. }) = &done {
        // У Word обещания «верни как было» в ответе нет.
        if app == App::Word {
            return Err(HandsError::Failed(CUT_OFF));
        }
        // Сверять нечего: часть работы мозг не прислал.
        let place = place.clone();
        let missing = if can_resume {
            "ответ мозга оборвался, скажите «доделай», и я допишу"
        } else {
            CUT_OFF
        }
        .into();
        return Ok(Some(honest(app, Drew::Short { place, missing })));
    }
    if numbering && let Some(Drew::Made { place, .. }) = &done {
        return Ok(Some(Drew::Short {
            place: place.clone(),
            missing: alfred_office::NUMBERING.into(),
        }));
    }
    // Презентацию мозг сам сверяет «было — стало» и доделывает до слова «сделал».
    if app == App::PowerPoint
        && let Some(Drew::Made { place, failed }) = &done
        && !cancel()
    {
        use crate::commands::office_deck::{Settled, settle};
        let deed = begun.elapsed();
        return Ok(Some(match settle((topic, part), deck, deed, cancel) {
            Settled::Stopped => Drew::Stopped,
            Settled::Done => honest(
                app,
                Drew::Made {
                    place: place.clone(),
                    failed: *failed,
                },
            ),
            Settled::Left(why) => honest(
                app,
                Drew::Short {
                    place: place.clone(),
                    missing: why.into(),
                },
            ),
        }));
    }
    // Дело на листе хозяина мозг сверяет с просьбой по карте: «сделал» только после «ok».
    if app == App::Excel
        && let Some(Drew::Made { place, failed }) = &done
        && !cancel()
        && let Some(before) = &sheet
        && crate::commands::office_check::needs_check(&last_reply)
        && (*failed > 0 || !alfred_office::proven_column(topic, &before.0, &last_reply))
    {
        use crate::commands::office_check::{Verdict, check_owner};
        let (place, mut failed) = (place.clone(), *failed);
        let so_far = (failed, begun.elapsed());
        let missing = match check_owner((topic, part), &before.0, &last_reply, so_far, cancel) {
            Verdict::Stopped => return Ok(Some(Drew::Stopped)),
            Verdict::Ok(mended) => {
                note(!mended && failed == 0, &last_reply);
                if mended {
                    failed = 0;
                }
                return Ok(Some(honest(app, Drew::Made { place, failed })));
            }
            Verdict::Unsure => {
                note(false, &last_reply);
                "не уверен, что вышло всё, как просили: посмотрите таблицу"
            }
            Verdict::NotChecked => "проверить, что вышло, не удалось",
        };
        let missing = missing.into();
        return Ok(Some(honest(app, Drew::Short { place, missing })));
    }
    // Таблица сверяется с просьбой раньше слова «сделал».
    if app == App::Excel
        && let Some(Drew::Made { place, failed }) = &done
        && !cancel()
    {
        let found = match alfred_windows::review_office(topic) {
            None => Some("проверить, что вышло, не удалось".to_owned()),
            Some(gaps) if gaps.is_empty() => None,
            Some(gaps) => {
                let Some(left) = fix_gaps(topic, &last_reply, gaps, cancel) else {
                    return Ok(Some(Drew::Stopped));
                };
                (!left.is_empty()).then(|| format!("проверка нашла: {}", left.join(", ")))
            }
        };
        if *failed == 0 {
            match &found {
                // Сортировку, отбор и оформление выше никто с просьбой не сверял: до
                // запоминания это делает отдельный мозг. Освоенный приём уже сверен дважды.
                None if known != Some(true)
                    && sheet.as_ref().is_some_and(|map| {
                        !alfred_office::proven_column(topic, &map.0, &last_reply)
                    }) =>
                {
                    if let Some(map) = sheet.as_ref()
                        && (known.is_some() || learnable)
                    {
                        excel_memory::check_later(topic, &map.0, &last_reply, after.clone());
                    }
                }
                None => note(true, &last_reply),
                // «Проверить не удалось» ничего о приёме не говорит.
                Some(why) if why.starts_with("проверка нашла") => {
                    note(false, &last_reply);
                }
                Some(_) => {}
            }
        }
        if let Some(mut missing) = found {
            if *failed > 0 {
                use std::fmt::Write as _;
                let _ = write!(missing, ", и ещё не вышло операций: {failed}");
            }
            return Ok(Some(honest(
                app,
                Drew::Short {
                    place: place.clone(),
                    missing: missing.into(),
                },
            )));
        }
    }
    Ok(done.map(|d| honest(app, d)))
}

/// Чего хозяин не ждёт: копия не снялась («верни как было» не обещать), имя листа занято.
#[cfg(all(windows, feature = "brain"))]
fn honest(app: App, done: alfred_exec::Drew) -> alfred_exec::Drew {
    use alfred_exec::Drew;
    let worked = matches!(done, Drew::Made { .. } | Drew::Short { .. });
    let done = match done {
        // Сводка, диаграмма и новые листы не дописываются: «доделай» здесь ничего бы не нашло.
        Drew::Made { place, failed: 1.. } if app == App::Excel && !alfred_office::has_left() => {
            Drew::Short {
                place,
                missing: "часть не вышла".into(),
            }
        }
        done => done,
    };
    let done = if worked && app == App::Excel && alfred_office::other_name() {
        Drew::OtherName(Box::new(done))
    } else {
        done
    };
    let done = if worked && app == App::Excel && alfred_office::read_only() {
        Drew::ReadOnly(Box::new(done))
    } else {
        done
    };
    let done = if worked && app == App::Excel && alfred_office::width_only() {
        Drew::WidthOnly(Box::new(done))
    } else {
        done
    };
    if worked && app != App::Word && !alfred_office::has_fresh() {
        Drew::NoUndo(Box::new(done))
    } else {
        done
    }
}

/// Одна попытка исправить только найденное: мозг даёт недостающие значения, они дописываются в
/// ту же таблицу. Возвращает то, что осталось (не прочиталось снова — прежнее); `None` —
/// хозяин остановил.
#[cfg(all(windows, feature = "brain"))]
fn fix_gaps(
    topic: &str,
    previous: &str,
    gaps: Vec<String>,
    cancel: &dyn Fn() -> bool,
) -> Option<Vec<String>> {
    use alfred_office::Op;
    use alfred_windows::OfficeJob;

    let app = App::Excel;
    let system = alfred_plan::office_system(app.title());
    let user = format!(
        "Make: {topic}\nThe sheet was built from this JSON object:\n{previous}\nA check of the sheet \
against the request found (Russian): {}.\nReply with one JSON object of the same kind holding ONLY the \
few range, fill or cell_style ops that fix exactly these findings, writing over the right cells.",
        gaps.join("; ")
    );
    let options = Options {
        resume: true,
        ..Options::default()
    };
    let Ok(job) = OfficeJob::start(app, options) else {
        return Some(gaps);
    };
    // Только записи и оформление: диаграмма или таблица Excel задвоились бы.
    let mend = |ops: Vec<Op>| {
        ops.into_iter()
            .filter(|op| {
                matches!(
                    op,
                    Op::Range { .. } | Op::Fill { .. } | Op::CellStyle { .. }
                )
            })
            .collect::<Vec<_>>()
    };
    let mut stream = alfred_office::Stream::new(app);
    let reply = crate::commands::draw::ask_brain_stream(&system, &user, cancel, &mut |chunk| {
        if let Ok(ops) = stream.push(chunk) {
            job.push(mend(ops));
        }
    });
    if cancel() {
        drop(job);
        return None;
    }
    if reply.is_some()
        && let Ok(rest) = stream.finish()
    {
        job.push(mend(rest));
    }
    match job.finish(cancel) {
        Ok(report) if report.stopped => None,
        Ok(_) => Some(alfred_windows::review_office(topic).unwrap_or(gaps)),
        Err(_) => Some(gaps),
    }
}

/// Ответ мозга оборвался на середине, годное из него сделано.
#[cfg(all(windows, feature = "brain"))]
const CUT_OFF: &str = "вышло не всё: ответ мозга оборвался, повторите просьбу";

/// «Стоп»: ждавшие операции не выполняются, но запоминаются для «доделай». Остановка раньше
/// отдачи, иначе первая из них успела бы выполниться.
#[cfg(all(windows, feature = "brain"))]
fn put_off(job: alfred_windows::OfficeJob, held: Vec<alfred_office::Op>) {
    job.stop();
    job.push(held);
    drop(job);
}

/// Просьба исправить только названные операции (`kind` = `ops`) или слайды (`slides`) прошлого
/// ответа.
#[cfg(all(windows, feature = "brain"))]
fn fix_user(topic: &str, previous: &str, kind: &str, rejected: &[(usize, String)]) -> String {
    use std::fmt::Write as _;
    let mut text = format!(
        "Make: {topic}\nYour previous JSON object:\n{previous}\nThese items of its {kind} array \
were rejected (numbers count from 0):"
    );
    for (n, reason) in rejected {
        let _ = write!(text, "\n- {kind}[{n}]: {reason}");
    }
    text.push_str(
        "\nReply with one JSON object of the same kind holding ONLY the corrected versions of \
those items, in their order. Do not repeat the items that were accepted.",
    );
    text
}

/// Просьба дописать оборванный ответ: только то, чего в нём ещё нет.
#[cfg(all(windows, feature = "brain"))]
fn rest_user(topic: &str, written: &str, rejected: &[(usize, String)]) -> String {
    use std::fmt::Write as _;
    let mut text = format!(
        "Make: {topic}\nYour previous JSON object was cut off here:\n{written}\nIts complete ops are \
already executed."
    );
    if !rejected.is_empty() {
        text.push_str(" Except these, which were rejected (numbers count from 0):");
        for (n, reason) in rejected {
            let _ = write!(text, "\n- ops[{n}]: {reason}");
        }
    }
    text.push_str(
        "\nReply with one JSON object of the same kind holding ONLY the corrected rejected ops and the \
ops that are still missing, starting with the one that was cut off. Do not repeat executed ops. If nothing is missing, \
reply with an empty ops array.",
    );
    text
}

/// Просили только сохранить (и, может быть, ответить на вопрос): документ не меняется.
#[cfg(all(windows, feature = "brain"))]
fn save_alone(
    app: App,
    (ask, topic): (alfred_office::SaveRequest, &str),
    place: Option<u64>,
    reply: &str,
) -> Result<alfred_exec::Drew, alfred_exec::HandsError> {
    use alfred_exec::{Drew, HandsError};

    let beside = crate::commands::office_save::pdf_beside(&ask, topic);
    let save = |ask| {
        let (name, to, numbered) =
            save_file(app, ask, alfred_office::Source::Shown(place)).map_err(HandsError::Failed)?;
        let to = crate::commands::office_save::placed(&to, numbered);
        Ok(format!("Сохранил {name} {to}"))
    };
    let mut said = save(ask)?;
    if let Some(pdf) = beside {
        said.push_str(". ");
        said.push_str(&save(pdf).unwrap_or_else(|_: HandsError| "А PDF не сохранился".to_owned()));
    }
    let asked = alfred_office::answer_text(reply);
    if let Some(question) = &asked {
        let answer = if app == App::Excel {
            alfred_windows::excel_answer(place, question).ok()
        } else {
            alfred_office::plain_answer(question)
        };
        said.push_str(". ");
        said.push_str(
            answer
                .as_deref()
                .unwrap_or("А ответ на вопрос не посчитался"),
        );
    }
    Ok(Drew::Told {
        text: alfred_web::ForeignText::new(said),
        own: asked.is_none() || app == App::Excel,
    })
}

/// Отказ мозга словами для хозяина: «Готово» на невыполненное не говорится. `map`: карта документа.
#[cfg(all(windows, feature = "brain"))]
fn cannot(app: App, reply: &str, map: Option<&str>) -> &'static str {
    if app == App::Word && reply.contains("\"see\"") {
        "не вижу открытого документа: откройте его и повторите"
    } else if app == App::Word
        && reply.contains("picture")
        && map.is_some_and(|map| map.contains(alfred_office::NO_PICTURES))
    {
        "картинок и фотографий в этом документе нет"
    } else if app == App::Word && reply.contains("picture") {
        "картинки в документе я пока не меняю"
    } else if reply.contains("slideshow") {
        "запустить показ слайдов я отсюда пока не умею"
    } else if reply.contains("picture") {
        "менять картинки на слайдах я пока не умею"
    } else {
        "такого с открытым документом я пока не умею"
    }
}

/// Программа есть, а дело не началось. Картинку вместо таблицы в документ не вставляем: просили
/// не её. В `why` только имя вызова и код.
#[cfg(all(windows, feature = "brain"))]
fn not_started(why: &alfred_office::ComError) -> alfred_exec::HandsError {
    eprintln!("(Office не начал: {why})");
    match why {
        alfred_office::ComError::Busy(hold) => alfred_exec::HandsError::Failed(hold.said()),
        alfred_office::ComError::Unclear(_) => alfred_exec::HandsError::Unclear,
        _ => alfred_exec::HandsError::Failed("программа не начала работу, попробуйте ещё раз"),
    }
}

/// Итог дела словами рук.
#[cfg(all(windows, feature = "brain"))]
pub(crate) fn report(
    app: App,
    result: Result<alfred_office::Report, alfred_windows::OfficeFail>,
    unfixed: usize,
) -> Result<Option<alfred_exec::Drew>, alfred_exec::HandsError> {
    use alfred_exec::{Drew, HandsError};
    use alfred_windows::OfficeFail;

    crate::commands::office_seen::note(&result);
    match result {
        Ok(report) if report.stopped => Ok(Some(Drew::Stopped)),
        // Не «не вышло»: по этому слову мозг сделал бы всё второй раз.
        Ok(report) if report.unclear && report.done == 0 => Err(HandsError::Unclear),
        Ok(report) if report.busy.is_some() || report.unclear || report.partial => {
            match torn(&report) {
                Some(missing) => Ok(Some(Drew::Short {
                    place: app.title().into(),
                    missing: missing.into(),
                })),
                None => Err(HandsError::Failed(why_not(&report.failed))),
            }
        }
        Ok(report) if report.done > 0 => Ok(Some(Drew::Made {
            place: app.title().into(),
            failed: report.failed.len() + unfixed,
        })),
        Ok(report) => Err(HandsError::Failed(why_not(&report.failed))),
        Err(OfficeFail::Hung) => Err(HandsError::Failed("программа перестала отвечать")),
        Err(OfficeFail::NotStarted(why)) => Err(not_started(&why)),
        Err(OfficeFail::Unavailable) => Ok(None),
    }
}

/// Дело прервано на полпути: что сказать. `None`: ничего ещё не записано.
#[cfg(all(windows, feature = "brain"))]
fn torn(report: &alfred_office::Report) -> Option<String> {
    if report.done == 0 && !report.partial {
        return None;
    }
    let why = match report.busy {
        Some(hold) if !report.unclear => hold.said(),
        _ => "легла ли последняя правка, неизвестно, проверьте её",
    };
    let then = if alfred_office::has_left() {
        " и скажите «доделай»"
    } else {
        ", потом попросите только недостающее"
    };
    Some(format!("записано частично: {why}{then}"))
}

/// Причина словами хозяину и в журнал: только постоянные фразы, без имён и значений.
#[cfg(all(windows, feature = "brain"))]
#[allow(clippy::too_many_lines)]
fn why_not(failed: &[(usize, String)]) -> &'static str {
    const KNOWN: [(&str, &str); 39] = [
        (
            alfred_office::NOT_THAT_FILE,
            "файл в программе не открылся, поэтому ничего не менял",
        ),
        (
            "разрезала бы",
            "название не поставил: новая строка разрезала бы соседнюю таблицу",
        ),
        (
            "не могу настроить печать",
            "не могу настроить печать: похоже, не установлен принтер",
        ),
        (
            "диаграмма осталась испорченной",
            "сводка готова на новом листе, а диаграмма рядом с ней неверная, удалите её",
        ),
        (
            "диаграмма не вышла",
            "сводка готова на новом листе, а диаграмма к ней не вышла",
        ),
        (
            "не понял условие",
            "не понял, какие строки удалить, ничего не трогал",
        ),
        ("по датам", "по датам пока не удаляю: назовите номера строк"),
        (
            "слишком разбросаны",
            "нужные строки слишком разбросаны: сначала отсортируйте таблицу",
        ),
        (
            "подходящих строк нет",
            "подходящих строк нет, ничего не удалял",
        ),
        (
            "этого я не умею",
            "этого в Excel я пока не умею, ничего не менял",
        ),
        (
            "удалять не просили",
            "удалять вы не просили, поэтому не удалял",
        ),
        (
            "не удаляю",
            "не удаляю: вернуть всё как было потом не вышло бы",
        ),
        (
            "ваш отбор",
            "на листе уже стоит ваш отбор, сначала снимите его",
        ),
        (
            "не посчиталась",
            "новые значения не посчитались, ваши не тронуты",
        ),
        ("нечего менять", "в этих ячейках нечего менять"),
        (
            "той презентации",
            "той презентации, о которой вы просили, уже нет среди открытых",
        ),
        (
            "документ изменился",
            "документ изменился, пока я работал, повторите просьбу",
        ),
        (
            "вышло не то",
            "в документе вышло не то, что вы просили: проверьте его или скажите «верни как было»",
        ),
        (
            "виден не целиком",
            "этот абзац слишком длинный, целиком я его не переписываю",
        ),
        (
            "картинка, ссылка",
            "в этом тексте картинка, ссылка или поле, поэтому его не трогал",
        ),
        (
            "внутри таблицы",
            "строки таблицы в документе я пока не добавляю, не убираю и не переношу",
        ),
        ("такого текста", "такого текста в документе нет"),
        ("такого абзаца", "такого абзаца в документе нет"),
        (
            "запись исправлений",
            "в документе включена запись исправлений: выключите её и повторите",
        ),
        (
            "того документа",
            "того документа, о котором вы просили, уже нет среди открытых",
        ),
        (
            "вид открытого",
            "вид всего документа вы менять не просили, поэтому не трогал",
        ),
        ("такого слайда", "такого слайда в презентации нет"),
        ("такой фигуры", "такой фигуры на слайде нет"),
        // Раньше «занята»: иначе причина назовётся ячейками.
        ("вы правите ячейку", alfred_office::Hold::Cell.said()),
        ("окно с вопросом", alfred_office::Hold::Dialog.said()),
        (
            "программа занята",
            "программа занята: закончите ввод или закройте в ней открытое окно",
        ),
        (
            "открыт другой лист",
            "вы перешли на другой лист, там ничего не менял; вернитесь и повторите",
        ),
        (
            "не вижу открытую",
            "не вижу открытую таблицу, откройте её и повторите",
        ),
        ("нет открытой таблицы", "нет открытой таблицы"),
        ("нет столбца", "в шапке таблицы нет названного столбца"),
        ("таблица слишком", "таблица слишком велика"),
        ("нет таблицы", "на листе нет таблицы с шапкой"),
        (
            "занята",
            "нужные ячейки заняты вашими данными, скажите, заменить ли их",
        ),
        (
            "не снял копию",
            "не снял копию для возврата, таблицу не трогал",
        ),
    ];
    let first = failed.first().map_or("", |f| f.1.as_str());
    KNOWN
        .iter()
        .find(|k| first.contains(k.0))
        .map_or("программа не приняла макет", |k| k.1)
}

/// Выполнить проверенное задание. `Ok(None)` — до документа добраться не вышло.
#[cfg(all(windows, feature = "brain"))]
fn build(
    app: App,
    spec: alfred_office::Spec,
    options: Options,
    cancel: &dyn Fn() -> bool,
) -> Result<Option<alfred_exec::Drew>, alfred_exec::HandsError> {
    report(
        app,
        alfred_windows::run_office(app, spec, options, cancel),
        0,
    )
}

/// Пробный документ всегда новый; хозяйские не трогаются.
#[cfg(windows)]
fn test(kind: &str, close: bool) -> Result<String, String> {
    let app = App::from_extension(kind).ok_or("укажите pptx, docx или xlsx")?;
    let spec = alfred_office::sample(app).map_err(|e| e.to_string())?;
    let total = spec.ops.len();
    let options = Options {
        new_document: true,
        discard: close,
        ..Options::default()
    };
    let report =
        alfred_windows::run_office(app, spec, options, &|| false).map_err(|e| e.to_string())?;
    for (i, why) in &report.failed {
        print(&format!("office-test: операция {i}: {why}"));
    }
    let summary = format!("{}: выполнено {} из {total}", app.title(), report.done);
    if report.failed.is_empty() && report.done == total {
        Ok(summary)
    } else {
        Err(summary)
    }
}

#[cfg(not(windows))]
fn test(_kind: &str, _close: bool) -> Result<String, String> {
    Err("этот режим только на Windows".to_owned())
}

/// `alfred --office-test pptx|docx|xlsx [--close]`.
pub(crate) fn run_test(kind: &str, close: bool) -> ExitCode {
    match test(kind, close) {
        Ok(text) => {
            print(&format!("office-test: {text}"));
            ExitCode::SUCCESS
        }
        Err(why) => {
            print(&format!("office-test: не вышло: {why}"));
            ExitCode::FAILURE
        }
    }
}
