//! `alfred --see ПРОГРАММА`: что Альфред видит на холсте открытой программы. Только смотрит:
//! окно не выводится вперёд, ничего не нажимается, кадр не хранится и никуда не уходит.

use std::process::ExitCode;
use std::time::Instant;

use alfred_desktop::{Desktop, UiHands, UiQuery};
use alfred_domain::AppId;
use alfred_exec::{controls, objects, see, written};
use alfred_sight::{describe, look_at};

/// Знаков в описании: для глаз человека можно больше, чем мозгу.
const CHARS: usize = 4000;

pub(crate) fn run(app: &str) -> ExitCode {
    let (text, code) = match report(app) {
        Ok(text) => (text, ExitCode::SUCCESS),
        Err(why) => (format!("see {app}: {why}"), ExitCode::FAILURE),
    };
    let _ = crate::setup::out::print_line(&text);
    code
}

fn report(app: &str) -> Result<String, &'static str> {
    let id = AppId::new(app).ok_or("имя программы: строчные латинские буквы, цифры, -")?;
    if !alfred_app_maps::may_capture(id.as_str()) {
        return Err("в этой программе личные данные: не смотрю");
    }
    let desktop = crate::setup::apps::draw_desktop();
    let window = *desktop
        .find_app(&id)
        .ok()
        .as_deref()
        .and_then(<[_]>::first)
        .ok_or("окно не найдено: откройте программу")?;
    let began = Instant::now();
    let elements = desktop
        .find(window, &UiQuery::new("", None))
        .map_err(|_| "карта кнопок не читается")?;
    let controls = controls(&elements);
    let mapped = began.elapsed().as_millis();
    let began = Instant::now();
    let (frame, area) = see(&desktop, window, &controls)
        .ok_or("холст не виден: окно свёрнуто, защищено или листа нет")?;
    let taken = began.elapsed().as_millis();
    let began = Instant::now();
    let canvas = look_at(&frame, area).ok_or("на холсте ничего не разобрать")?;
    let seen = began.elapsed().as_millis();
    let began = Instant::now();
    let mut labels = objects(&desktop, window);
    let named = began.elapsed().as_millis();
    let from_app = labels.len();
    let began = Instant::now();
    labels.extend(written(&desktop, &frame, area));
    let read = began.elapsed().as_millis();
    let s = &canvas.sheet;
    Ok(format!(
        "кнопок и полей {} за {mapped} мс; снимок {taken} мс, разбор {seen} мс: лист {}×{} в точке {},{}, фигур {}; имён от программы {from_app} за {named} мс; строк текста {} за {read} мс\n{}",
        controls.len(),
        s.right - s.left,
        s.bottom - s.top,
        s.left,
        s.top,
        canvas.items.len(),
        labels.len() - from_app,
        describe(&canvas, &labels, CHARS)
    ))
}
