//! `alfred --read-canvas ПРОГРАММА`: надписи на холсте открытой программы и их места. Только
//! смотрит, как `--see`: кадр один на зрение и текст, никуда не уходит и не хранится.

use std::fmt::Write as _;
use std::process::ExitCode;
use std::time::Instant;

use alfred_desktop::{Desktop, UiHands, UiQuery, WindowEyes};
use alfred_domain::AppId;
use alfred_exec::controls;
use alfred_sight::{canvas_area, look_at};

pub(crate) fn run(app: &str) -> ExitCode {
    let (text, code) = match report(app) {
        Ok(text) => (text, ExitCode::SUCCESS),
        Err(why) => (format!("read-canvas {app}: {why}"), ExitCode::FAILURE),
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
    let elements = desktop
        .find(window, &UiQuery::new("", None))
        .map_err(|_| "карта кнопок не читается")?;
    let frame = desktop
        .frame(window)
        .ok_or("окно не снимается: свёрнуто или защищено")?;
    let area = canvas_area(frame.rect, &controls(&elements)).ok_or("листа нет")?;
    let objects = look_at(&frame, area).map_or(0, |c| c.items.len());
    let began = Instant::now();
    let lines = alfred_windows::read_frame_text(&frame, area)
        .ok_or("текст не прочитан: его нет или не установлен язык распознавания")?;
    let mut out = format!(
        "объектов {objects}, строк {} за {} мс",
        lines.len(),
        began.elapsed().as_millis()
    );
    for l in &lines {
        let r = l.rect;
        let _ = write!(
            out,
            "\n{},{} {}×{}: {}",
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            l.text
        );
    }
    Ok(out)
}
