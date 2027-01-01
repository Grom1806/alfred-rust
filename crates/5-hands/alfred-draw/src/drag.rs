//! Одно движение с нажатой кнопкой по листу любой программы: мазок или новая фигура.

use crate::pace::Pace;
use crate::plan::ScreenPt;
use crate::run::{CHUNK, DrawIo, Stop};

/// Шаг пути, пикселей: программа видит движение, а не скачок.
const STEP: i32 = 6;
/// Пауза после нажатия и перед отпусканием, мс: программа успевает понять начало и конец.
const HOLD_MS: u64 = 30;

/// Отпускает кнопку при любом выходе.
struct Release<'a>(&'a mut dyn DrawIo);

impl Drop for Release<'_> {
    fn drop(&mut self) {
        self.0.release();
    }
}

/// Точки пути через каждые [`STEP`] пикселей, вершины сохраняются.
fn dense(path: &[ScreenPt]) -> Vec<ScreenPt> {
    let mut out: Vec<ScreenPt> = path.first().copied().into_iter().collect();
    for pair in path.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        let steps = (dx.abs().max(dy.abs()) / STEP).max(1);
        out.extend((1..=steps).map(|i| ScreenPt {
            x: from.x + dx * i / steps,
            y: from.y + dy * i / steps,
        }));
    }
    out
}

/// Провести по пути. Хозяин, отмена, потеря окна или зависание отпускают кнопку сразу.
///
/// # Errors
/// [`Stop`] — причина остановки; часть пути могла остаться на листе.
pub fn drag(
    path: &[ScreenPt],
    io: &mut dyn DrawIo,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), Stop> {
    let pts = dense(path);
    let Some((start, rest)) = pts.split_first() else {
        return Ok(());
    };
    let halt = |io: &mut dyn DrawIo| {
        if cancelled() {
            Some(Stop::Cancelled)
        } else {
            io.interrupted()
        }
    };
    if let Some(stop) = halt(io) {
        return Err(stop);
    }
    if io.responsive().is_none() {
        return Err(Stop::Hung);
    }
    let mut pace = Pace::default();
    let guard = Release(io);
    if !guard.0.press(*start) {
        return Err(guard.0.interrupted().unwrap_or(Stop::Io));
    }
    guard.0.pause_ms(HOLD_MS);
    for chunk in rest.chunks(CHUNK) {
        if let Some(stop) = halt(guard.0) {
            return Err(stop);
        }
        if !guard.0.drag(chunk) {
            return Err(guard.0.interrupted().unwrap_or(Stop::Io));
        }
        guard.0.pause_ms(pace.pause);
        pace.answered(guard.0.responsive().ok_or(Stop::Hung)?);
    }
    guard.0.pause_ms(HOLD_MS);
    halt(guard.0).map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::Screen;
    use crate::plan::CanvasRect;
    use crate::scene::Rgb;

    #[derive(Default)]
    struct Io {
        seen: Vec<ScreenPt>,
        down: bool,
        owner_after: Option<usize>,
    }

    impl Screen for Io {
        fn pixel(&mut self, _: i32, _: i32) -> Option<Rgb> {
            None
        }
        fn window_rect(&mut self, _: alfred_domain::WindowRef) -> Option<CanvasRect> {
            None
        }
        fn foreground(&mut self) -> Option<alfred_domain::WindowRef> {
            None
        }
    }

    impl DrawIo for Io {
        fn press(&mut self, p: ScreenPt) -> bool {
            self.down = true;
            self.seen.push(p);
            true
        }
        fn drag(&mut self, pts: &[ScreenPt]) -> bool {
            self.seen.extend_from_slice(pts);
            true
        }
        fn release(&mut self) {
            self.down = false;
        }
        fn interrupted(&mut self) -> Option<Stop> {
            self.owner_after
                .filter(|n| self.seen.len() > *n)
                .map(|_| Stop::Owner)
        }
        fn pause_ms(&mut self, _: u64) {}
    }

    #[test]
    fn path_is_whole_and_the_owner_stops_it_at_once() {
        let at = |x, y| ScreenPt { x, y };
        let path = [at(100, 100), at(400, 160), at(400, 300)];
        let mut io = Io::default();
        assert_eq!(drag(&path, &mut io, &|| false), Ok(()));
        assert!(path.iter().all(|p| io.seen.contains(p)));
        assert_eq!(io.seen.last(), Some(&path[2]));
        assert!(!io.down);
        let whole = io.seen.len();
        let mut io = Io {
            owner_after: Some(5),
            ..Io::default()
        };
        assert_eq!(drag(&path, &mut io, &|| false), Err(Stop::Owner));
        assert!(io.seen.len() < whole && !io.down);
        let mut io = Io::default();
        assert_eq!(drag(&path, &mut io, &|| true), Err(Stop::Cancelled));
        assert!(io.seen.is_empty(), "отменено до нажатия");
    }
}
