//! Исполнение плана мазков через мышь. Мышь знает только [`DrawIo`], кисть и цвет — [`Tools`]:
//! настоящие реализации живут в Windows, а проверка безопасности (границы холста, остановка
//! при вмешательстве хозяина) здесь и идёт на подделках.

use crate::pace::Pace;
use crate::paint::Screen;
use crate::plan::{CanvasRect, Plan, ScreenPt};
use crate::scene::Rgb;

/// Сколько точек уходит в систему одним вызовом: Paint видит промежуточные движения,
/// а проверка вмешательства идёт на каждой порции.
pub const CHUNK: usize = 10;
/// Каждый какой мазок проверяется по пикселю: конец мазка уже на холсте.
const CHECK_EVERY: usize = 8;

/// Столько проверок подряд без нужного цвета: выбран не тот цвет или инструмент, дальше была бы
/// порча листа.
const MAX_UNSEEN: usize = 4;

/// Почему рисование остановлено.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// Хозяин тронул мышь или клавиатуру.
    Owner,
    /// Окно потеряло передний план.
    Focus,
    /// Отмена хода.
    Cancelled,
    /// Система не приняла ввод.
    Io,
    /// Программа не успевает: окно не отвечает дольше срока.
    Hung,
    /// Не удалось выбрать толщину или цвет: рисовать текущей кистью нельзя.
    Tool,
}

/// Мышь и проверки вокруг неё. Пиксели экрана ([`Screen`]) нужны кисти: цвет и толщину
/// проверяют по холсту.
pub trait DrawIo: Screen {
    /// Подвести курсор к точке и зажать левую кнопку.
    fn press(&mut self, p: ScreenPt) -> bool;
    /// Провести зажатую кнопку по точкам.
    fn drag(&mut self, pts: &[ScreenPt]) -> bool;
    /// Отпустить левую кнопку (безопасно, даже если она не зажата).
    fn release(&mut self);
    /// Не вмешался ли хозяин и на месте ли окно. `Some` — остановиться.
    fn interrupted(&mut self) -> Option<Stop>;
    /// Короткая пауза.
    fn pause_ms(&mut self, ms: u64);
    /// Ответ окна на пустое сообщение, мс. `None` — окно не отвечает (зависло). По умолчанию
    /// проверять нечем.
    fn responsive(&mut self) -> Option<u64> {
        Some(0)
    }
    /// Мазок закончен: `done` из `total`. Для снимков по ходу работы, по умолчанию ничего.
    fn stroke_done(&mut self, canvas: CanvasRect, done: usize, total: usize) {
        let _ = (canvas, done, total);
    }
}

/// Кисть и цвет программы. Окно видно через `io`: выбранное проверяется по пикселям.
pub trait Tools {
    /// Выбрать этот цвет, а если нельзя, ближайший. Возвращает тот, что стал текущим: по нему
    /// проверяются мазки. `None` — не вышло: рисовать нельзя.
    fn color(&mut self, c: Rgb, io: &mut dyn DrawIo) -> Option<Rgb>;
    /// Выбрать толщину в пикселях мазка. `false` — не вышло: рисовать нельзя.
    fn size(&mut self, px: u8, io: &mut dyn DrawIo) -> bool;
}

/// Итог рисования.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drawn {
    /// Сколько мазков проведено.
    pub strokes: usize,
    /// Сколько раз менялся цвет.
    pub color_changes: usize,
    /// Самый долгий ответ окна за работу, мс.
    pub worst_response_ms: u64,
    /// Сколько точек пути отправлено мышью.
    pub points: usize,
    /// Сколько мазков проверено по конечному пикселю.
    pub checked: usize,
    /// Из проверенных: конец мазка виден на холсте нужным цветом.
    pub proven: usize,
}

/// Отпускает кнопку при любом выходе, в том числе при панике.
struct Release<'a>(&'a mut dyn DrawIo);

impl Drop for Release<'_> {
    fn drop(&mut self) {
        self.0.release();
    }
}

/// Видно ли конец мазка на холсте.
pub(crate) enum Visible {
    /// Пиксель нужного цвета.
    Proven,
    /// Пиксель экрана не прочитать: проверять нечем.
    Unreadable,
    /// За 200 мс нужный цвет не появился.
    No,
}

/// Подождать до 200 мс, пока на конце мазка появится его цвет.
pub(crate) fn end_visible(io: &mut dyn DrawIo, end: ScreenPt, color: Rgb) -> Visible {
    for _ in 0..10 {
        match io.pixel(end.x, end.y) {
            None => return Visible::Unreadable,
            Some(c) if c == color => return Visible::Proven,
            Some(_) => io.pause_ms(20),
        }
    }
    Visible::No
}

/// Дождаться очнувшегося окна, пока кнопка уже отпущена.
pub(crate) fn woke_up(io: &mut dyn DrawIo) -> bool {
    let mut waited = 0;
    while io.responsive().is_none() {
        if waited >= crate::pace::HUNG_WAIT_MS {
            return false;
        }
        io.pause_ms(100);
        waited += 100;
    }
    true
}

/// Почему не выбралась кисть: вмешался хозяин, ушло окно или отказал сам инструмент.
pub(crate) fn why_failed(io: &mut dyn DrawIo) -> Stop {
    io.interrupted().unwrap_or(Stop::Tool)
}

/// Провести мазки. Каждая точка перед отправкой прижимается к холсту. Вмешательство хозяина,
/// уход окна с переднего плана или отмена прекращают рисование сразу: кнопка отпускается.
///
/// # Errors
/// [`Stop`] — причина остановки.
pub fn run(
    plan: &Plan,
    rect: CanvasRect,
    io: &mut dyn DrawIo,
    tools: &mut dyn Tools,
    cancelled: &dyn Fn() -> bool,
) -> Result<Drawn, Stop> {
    let total = plan.strokes.iter().filter(|s| !s.pts.is_empty()).count();
    let mut pace = Pace::default();
    let mut done = 0;
    let mut changes = 0;
    let mut points = 0_usize;
    let (mut checked, mut proven) = (0_usize, 0_usize);
    let mut unseen = 0;
    // Какой цвет просили и какой стал текущим.
    let mut color: Option<(Rgb, Rgb)> = None;
    let mut size: Option<u8> = None;
    for stroke in &plan.strokes {
        if stroke.pts.is_empty() {
            continue;
        }
        if cancelled() {
            return Err(Stop::Cancelled);
        }
        if let Some(stop) = io.interrupted() {
            return Err(stop);
        }
        // Смена кисти идёт через интерфейс программы, а не через холст. Не вышло — рисовать
        // нельзя: мазок текущей кистью испортил бы рисунок.
        if size != Some(stroke.size) {
            if !tools.size(stroke.size, io) {
                return Err(why_failed(io));
            }
            size = Some(stroke.size);
        }
        let real = match color {
            Some((asked, real)) if asked == stroke.color => real,
            _ => {
                let real = tools
                    .color(stroke.color, io)
                    .ok_or_else(|| why_failed(io))?;
                color = Some((stroke.color, real));
                changes += 1;
                real
            }
        };
        // Выбор кисти занял время: хозяин мог вмешаться, перед нажатием проверяем ещё раз.
        if cancelled() {
            return Err(Stop::Cancelled);
        }
        if let Some(stop) = io.interrupted() {
            return Err(stop);
        }
        let pts: Vec<ScreenPt> = stroke.pts.iter().map(|p| rect.clamp(*p)).collect();
        points += pts.len();
        let guard = Release(&mut *io);
        if !guard.0.press(pts[0]) {
            return Err(guard.0.interrupted().unwrap_or(Stop::Io));
        }
        for chunk in pts[1..].chunks(CHUNK) {
            if !guard.0.drag(chunk) {
                return Err(guard.0.interrupted().unwrap_or(Stop::Io));
            }
            guard.0.pause_ms(pace.pause);
            // Окно отвечает медленно — темп падает; не отвечает — кнопка отпускается и ждём.
            if let Some(ms) = guard.0.responsive() {
                pace.answered(ms);
            } else {
                guard.0.release();
                pace.slower();
                if !woke_up(guard.0) {
                    return Err(Stop::Hung);
                }
                break;
            }
            if let Some(stop) = guard.0.interrupted() {
                return Err(stop);
            }
            if cancelled() {
                return Err(Stop::Cancelled);
            }
        }
        drop(guard);
        done += 1;
        // Раз в несколько мазков: конец мазка уже виден на холсте? Окно может ответить раньше,
        // чем разберёт очередь мыши.
        if done % CHECK_EVERY == 0 {
            checked += 1;
            match end_visible(io, pts[pts.len() - 1], real) {
                Visible::Proven => {
                    proven += 1;
                    unseen = 0;
                }
                Visible::Unreadable => {}
                Visible::No => {
                    pace.slower();
                    unseen += 1;
                    if unseen >= MAX_UNSEEN {
                        return Err(Stop::Tool);
                    }
                }
            }
        }
        io.stroke_done(rect, done, total);
    }
    Ok(Drawn {
        strokes: done,
        color_changes: changes,
        worst_response_ms: pace.worst,
        points,
        checked,
        proven,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::Stroke;

    #[derive(Default)]
    struct FakeIo {
        seen: Vec<ScreenPt>,
        down: bool,
        releases: usize,
        chunks: usize,
        stop_after_chunks: Option<usize>,
        /// Цвет всех пикселей холста; `None` — не прочитать.
        shows: Option<Rgb>,
    }

    impl Screen for FakeIo {
        fn pixel(&mut self, _: i32, _: i32) -> Option<Rgb> {
            self.shows
        }
        fn window_rect(&mut self, _: alfred_domain::WindowRef) -> Option<CanvasRect> {
            None
        }
        fn foreground(&mut self) -> Option<alfred_domain::WindowRef> {
            None
        }
    }

    impl DrawIo for FakeIo {
        fn press(&mut self, p: ScreenPt) -> bool {
            self.down = true;
            self.seen.push(p);
            true
        }
        fn drag(&mut self, pts: &[ScreenPt]) -> bool {
            self.chunks += 1;
            self.seen.extend_from_slice(pts);
            true
        }
        fn release(&mut self) {
            self.down = false;
            self.releases += 1;
        }
        fn interrupted(&mut self) -> Option<Stop> {
            self.stop_after_chunks
                .filter(|n| self.chunks >= *n)
                .map(|_| Stop::Owner)
        }
        fn pause_ms(&mut self, _: u64) {}
    }

    struct NoTools;
    impl Tools for NoTools {
        fn color(&mut self, c: Rgb, _: &mut dyn DrawIo) -> Option<Rgb> {
            Some(c)
        }
        fn size(&mut self, _: u8, _: &mut dyn DrawIo) -> bool {
            true
        }
    }

    /// Своего цвета нет, программа рисует ближайшим из палитры.
    struct Nearest(Rgb);
    impl Tools for Nearest {
        fn color(&mut self, _: Rgb, _: &mut dyn DrawIo) -> Option<Rgb> {
            Some(self.0)
        }
        fn size(&mut self, _: u8, _: &mut dyn DrawIo) -> bool {
            true
        }
    }

    #[test]
    fn strokes_are_checked_by_the_color_the_program_really_took() {
        let near = Rgb(0, 0, 200);
        let stroke = Stroke {
            pts: vec![ScreenPt { x: 150, y: 150 }],
            color: Rgb(10, 20, 190),
            size: 2,
        };
        let plan = Plan {
            strokes: vec![stroke; CHECK_EVERY * (MAX_UNSEEN + 1)],
        };
        let mut io = FakeIo {
            shows: Some(near),
            ..FakeIo::default()
        };
        let drawn = run(&plan, RECT, &mut io, &mut Nearest(near), &|| false);
        assert!(drawn.is_ok_and(|d| d.proven == MAX_UNSEEN + 1));
    }

    /// Программа не приняла толщину или цвет.
    struct Refusing {
        size: bool,
        color: bool,
    }
    impl Tools for Refusing {
        fn color(&mut self, c: Rgb, _: &mut dyn DrawIo) -> Option<Rgb> {
            self.color.then_some(c)
        }
        fn size(&mut self, _: u8, _: &mut dyn DrawIo) -> bool {
            self.size
        }
    }

    const RECT: CanvasRect = CanvasRect {
        left: 100,
        top: 100,
        right: 300,
        bottom: 260,
    };

    fn plan(pts: Vec<ScreenPt>) -> Plan {
        Plan {
            strokes: vec![Stroke {
                pts,
                color: Rgb(1, 2, 3),
                size: 3,
            }],
        }
    }

    #[test]
    fn every_sent_point_is_inside_the_canvas() {
        let wild = vec![
            ScreenPt { x: -5000, y: -5000 },
            ScreenPt { x: 50, y: 150 },
            ScreenPt { x: 9000, y: 9000 },
            ScreenPt { x: 150, y: 120 },
        ];
        let mut io = FakeIo::default();
        let r = run(&plan(wild), RECT, &mut io, &mut NoTools, &|| false);
        assert_eq!(
            r,
            Ok(Drawn {
                strokes: 1,
                color_changes: 1,
                worst_response_ms: 0,
                points: 4,
                checked: 0,
                proven: 0
            })
        );
        assert!(io.seen.iter().all(|p| RECT.contains(*p)), "{:?}", io.seen);
        assert!(!io.down);
    }

    #[test]
    fn owner_input_stops_at_once_and_releases_the_button() {
        let pts: Vec<ScreenPt> = (0..200)
            .map(|i| ScreenPt {
                x: 110 + i % 150,
                y: 120,
            })
            .collect();
        let mut io = FakeIo {
            stop_after_chunks: Some(2),
            ..FakeIo::default()
        };
        let r = run(&plan(pts), RECT, &mut io, &mut NoTools, &|| false);
        assert_eq!(r, Err(Stop::Owner));
        assert!(io.chunks <= 3, "{}", io.chunks);
        assert!(!io.down);
        assert!(io.releases >= 1);
    }

    #[test]
    fn cancel_stops_before_the_first_stroke() {
        let mut io = FakeIo::default();
        let r = run(
            &plan(vec![ScreenPt { x: 150, y: 150 }; 3]),
            RECT,
            &mut io,
            &mut NoTools,
            &|| true,
        );
        assert_eq!(r, Err(Stop::Cancelled));
        assert_eq!(io.seen.len(), 0);
    }

    #[test]
    fn refused_size_or_color_stops_before_any_stroke() {
        for (size, color) in [(false, true), (true, false)] {
            let mut io = FakeIo::default();
            let mut tools = Refusing { size, color };
            let pts = vec![ScreenPt { x: 150, y: 150 }; 3];
            let r = run(&plan(pts), RECT, &mut io, &mut tools, &|| false);
            assert_eq!(r, Err(Stop::Tool));
            assert_eq!(io.seen.len(), 0);
        }
    }
}
