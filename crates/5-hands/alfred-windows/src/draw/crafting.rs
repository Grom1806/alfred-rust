//! Рисунок объектами в настоящем окне: свой лист, запись об инструментах, отметки в паспорте.

use std::path::Path;
use std::time::{Duration, Instant};

use alfred_app_maps::MapStore;
use alfred_desktop::{Desktop as _, UiHands as _, UiQuery, UiRole, normalize};
use alfred_domain::WindowRef;
use alfred_draw::canvas::Bitmap;
use alfred_draw::craft::{Effect, Lesson};
use alfred_draw::{
    Assignment, Dabs, DrawError, DrawIo as _, Outcome, Picture, Screen as _, Stop, Toolbox,
    craft_in, window_is_app,
};

use super::{CraftOrder, DrawFail, launch_new, save_sheet};
use crate::WindowsDesktop;

/// Листов на один урок, не больше: каждый вредный инструмент стоит одного листа. Без опытов лист
/// один.
const SHEETS: usize = 4;

/// Как программы называют «закрыть без сохранения».
const DISCARD: &[&str] = &[
    "не сохранять",
    "don't save",
    "don’t save",
    "nicht speichern",
];
/// Сколько ждём, пока программа откроет наш лист.
const SHEET_WAIT: Duration = Duration::from_secs(6);
/// Сколько ждём закрытия или вопроса о сохранении.
const CLOSE_WAIT: Duration = Duration::from_millis(1200);

pub(super) fn craft(
    desktop: &WindowsDesktop,
    order: &CraftOrder<'_>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Outcome, DrawFail> {
    let (program, maps) = (order.program, order.maps);
    let colors = order.picture.map_or_else(Vec::new, Picture::colors);
    let dabs = Dabs::of(&colors, alfred_draw::craft::objects::SHEET_PX).ok_or(DrawFail::NoPaint)?;
    let look = |sheet: &Bitmap, round: usize| order.review?(&photo(sheet)?, round);
    for left in (0..SHEETS).rev() {
        let sheet = save_sheet(order.sheets, &dabs).ok_or(DrawFail::NoPaint)?;
        let behind = desktop.foreground().ok().flatten();
        // Мышь следит за хозяином только с готового окна, а тронуть лист он мог и раньше.
        let hand = desktop.owner_hand().unwrap_or_default();
        let window = launch_new(program, Some(&sheet), cancelled).ok_or(DrawFail::NoPaint)?;
        eprintln!("своё окно: pid {} ручка {}", window.pid, window.handle);
        // Окно могло открыться не на нашем листе, а на прошлом документе хозяина.
        if !shows(window, &sheet, cancelled) || (order.aside && !desktop.move_aside(window)) {
            return Err(DrawFail::NoPaint);
        }
        // Пока окно открывалось, вперёд вышло что-то третье: фокус у него не забираем.
        let front = desktop.foreground().ok().flatten();
        if front.is_some_and(|w| w.pid != window.pid && Some(w) != behind) {
            return Err(DrawFail::Draw(DrawError::Stopped(Stop::Focus)));
        }
        let version = crate::sys::exe_version_hint(window.pid).unwrap_or_default();
        let mut known =
            Toolbox::load(maps, program, &version).unwrap_or_else(|| Toolbox::new(&version));
        let learning = !order.learn.is_zero();
        if learning && left + 1 == SHEETS {
            known.doubt();
        }
        let task = Assignment {
            picture: order.picture,
            dabs: dabs.clone(),
            learn: order.learn,
            allowed: &alfred_app_maps::harmless,
            review: order.review.is_some().then_some(&look),
            show: order.show,
            trace: Some(|line| eprintln!("рисование: {line}")),
        };
        let mut mouse = crate::sys::draw_io::Mouse::new(window, cancelled);
        let early = desktop
            .owner_hand()
            .is_some_and(|now| now.clicks != hand.clicks || now.typed_since(hand));
        let done = craft_in(desktop, &mut mouse, window, &task, &mut known, cancelled);
        if let Err(DrawError::Stopped(stop)) = &done {
            eprintln!("рисование: остановка {stop:?}, {}", mouse.why());
        }
        // Прежняя мышь помнит ввод хозяина, новая его уже не увидит.
        let mut back = match mouse.interrupted() {
            _ if cancelled() => Some(Stop::Cancelled),
            Some(Stop::Focus) if mouse.foreground().is_some_and(|w| w.pid == window.pid) => None,
            other => other,
        };
        if learning {
            // Узнанное сохраняется и после остановки: второй раз опыты не нужны.
            if let Err(e) = known.save(maps, program) {
                eprintln!("рисование: запись об инструментах не легла на диск: {e}");
            }
            mark_passport(maps, program, &known);
        }
        let broke = matches!(&done, Ok(out) if out.lesson.as_ref().is_some_and(Lesson::broke));
        // Лист без рисунка хозяину не нужен. Вмешался он сам или на листе уже есть часть рисунка:
        // окно остаётся ему.
        let useless = back.is_none()
            && !early
            && match &done {
                Ok(out) => out.done.is_none(),
                Err(e) => !matches!(e, DrawError::Stopped(_) | DrawError::Half(_)),
            };
        // Мышь та же, что рисовала: она помнит, какой ввод был нашим.
        let mut came = || matches!(mouse.interrupted(), Some(Stop::Owner)) || crate::owner_came();
        if useless && let Err(why) = close_sheet(desktop, window, &sheet, &mut came) {
            eprintln!("рисование: свой лист не закрылся: {why}");
        }
        if came() {
            back = Some(Stop::Owner);
        }
        let out = done.map_err(DrawFail::Draw)?;
        if let Some(stop) = back.filter(|_| broke) {
            return Err(DrawFail::Draw(DrawError::Stopped(stop)));
        }
        if left == 0 || !broke {
            return Ok(out);
        }
    }
    Err(DrawFail::NoPaint)
}

/// Снимок листа картинкой JPEG в памяти.
fn photo(sheet: &Bitmap) -> Option<Vec<u8>> {
    let bgr: Vec<u8> = sheet.px.iter().flat_map(|c| [c.2, c.1, c.0]).collect();
    crate::sys::capture::jpeg(&bgr, sheet.w, sheet.h)
}

/// Стоит ли в заголовке окна имя нашего листа.
fn titled(window: WindowRef, sheet: &Path) -> bool {
    sheet
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|stem| crate::sys::window_title(window.handle).contains(stem))
}

/// Дождаться нашего листа в окне.
fn shows(window: WindowRef, sheet: &Path, cancelled: &dyn Fn() -> bool) -> bool {
    let until = Instant::now() + SHEET_WAIT;
    while Instant::now() < until && !cancelled() {
        if titled(window, sheet) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// Закрыть свой лист и убрать его файл. «Не сохранять» нажимается, только если вопрос появился
/// после просьбы закрыться, а в окне наш файл.
fn close_sheet(
    desktop: &WindowsDesktop,
    window: WindowRef,
    sheet: &Path,
    came: &mut dyn FnMut() -> bool,
) -> Result<(), &'static str> {
    const OWNER: &str = "вмешался хозяин или в окне уже не наш лист";
    let discard = |w: WindowRef| {
        let mut found: Vec<_> = DISCARD
            .iter()
            .flat_map(|word| {
                desktop
                    .find(w, &UiQuery::new(word, Some(UiRole::Button)))
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|e| normalize(&e.name) == *word)
            })
            .collect();
        (found.len() == 1).then(|| found.remove(0))
    };
    // Поверх листа бывает и плавающая панель взятого инструмента. Вопрос узнаётся по своей кнопке, и
    // только у этого листа: в том же процессе может спрашивать и рисунок хозяина.
    let asking = || -> Vec<_> {
        let over = crate::sys::windows_over(window.handle);
        let asks = over.into_iter().filter_map(|w| Some((w, discard(w)?)));
        asks.collect()
    };
    if came() || !titled(window, sheet) {
        return Err(OWNER);
    }
    if discard(window).is_some() || !asking().is_empty() {
        return Err("вопрос открыт ещё до закрытия");
    }
    if desktop.close(window).is_err() {
        return Err("окно не приняло просьбу закрыться");
    }
    std::thread::sleep(CLOSE_WAIT);
    if desktop.observe(window).is_ok() {
        // Вопрос бывает и отдельным окном, и поверх листа в самом окне.
        let mut apart = asking();
        let (asks, button) = match apart.len() {
            0 => discard(window)
                .map(|button| (window, button))
                .ok_or("кнопка «не сохранять» не найдена")?,
            1 => apart.remove(0),
            _ => return Err("открыто несколько вопросов"),
        };
        if came() || !titled(window, sheet) {
            return Err(OWNER);
        }
        if desktop.invoke(asks, &button, CLOSE_WAIT).is_err() {
            return Err("кнопка «не сохранять» не нажалась");
        }
        std::thread::sleep(CLOSE_WAIT);
    }
    if desktop.observe(window).is_ok() {
        return Err("окно осталось после ответа");
    }
    // Файл создан нами в `save_sheet`, и рисунка в нём нет.
    let _ = std::fs::remove_file(sheet);
    Ok(())
}

/// Отметить в паспорте программы инструменты, проверенные делом.
fn mark_passport(maps: &Path, program: &str, known: &Toolbox) {
    let store = MapStore::new(maps);
    let ours = |id: &alfred_domain::AppId| window_is_app(id.as_str(), program, "");
    let Some(app) = store.apps().into_iter().find(ours) else {
        return;
    };
    let Some(mut passport) = store.passport(&app) else {
        return;
    };
    let useful = |e: Effect| !matches!(e, Effect::Other | Effect::Nothing | Effect::Harmful);
    let mut marked = false;
    for tool in known.tools.iter().filter(|t| useful(t.effect)) {
        let paths: Vec<Box<str>> = passport
            .abilities
            .iter()
            .filter(|a| a.path.rsplit(" > ").next() == Some(&*tool.name))
            .map(|a| a.path.clone())
            .collect();
        for path in paths {
            marked |= passport.mark_done(&path);
        }
    }
    if marked {
        let _ = store.save_passport(&app, &mut passport);
    }
}
