//! Кисть программы по измерению. Что значит число на ползунке толщины, заранее неизвестно:
//! у одной программы значение 5 даёт 6 пикселей, у другой 12. Поэтому ставим значение, ставим
//! точку, мерим её по пикселям холста и стираем отменой. Так выходит таблица «значение — ширина
//! мазка» и граница, до которой кисть квадратна. Живопись считается уже по измеренным кистям.

use crate::plan::ScreenPt;
use crate::run::{DrawIo, Stop};
use crate::scene::Rgb;

/// Предел значения ползунка при поиске.
const MAX_VALUE: i32 = 400;
/// Проб на одну нужную ширину.
const MAX_PROBES: usize = 6;
/// Шире этого точка не измеряется: чаще всего это ошибка, а не кисть.
const MAX_DOT: i32 = 250;
/// До какой ширины смотрим форму: больше пикселей читать долго.
const SHAPE_MAX: i32 = 24;
/// Доля закрашенного в рамке точки, с которой кисть считается квадратной.
const SQUARE_FILL: f32 = 0.97;
/// Как далеко от курсора ищем след точки, пикселей.
const SEED_RADIUS: i32 = 6;
/// Пауза после точки и после отмены, мс: программа дорисовывает.
const SETTLE_MS: u64 = 80;

/// Измеренная точка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dot {
    /// Ширина в пикселях.
    pub width: u8,
    /// Квадратная ли (только у тонких, у широких не смотрим).
    pub square: bool,
}

/// Измеренные кисти программы.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Brushes {
    /// Ширина мазка в пикселях и значение ползунка, от широкой к тонкой, без повторов.
    pub sizes: Vec<(u8, i32)>,
    /// Не шире этого мазок квадратный.
    pub square_max: u8,
}

impl Brushes {
    /// Ширины, которые кисть умеет.
    #[must_use]
    pub fn widths(&self) -> Vec<u8> {
        self.sizes.iter().map(|s| s.0).collect()
    }

    /// Значение ползунка для ширины.
    #[must_use]
    pub fn value_of(&self, px: u8) -> Option<i32> {
        self.sizes.iter().find(|s| s.0 == px).map(|s| s.1)
    }
}

/// Подобрать значение, при котором `measure` даст ширину `want`, и вернуть лучшее найденное:
/// ширину и значение. Шаг берётся по наклону между двумя последними пробами (секущие), первая
/// догадка «значение на единицу меньше ширины». `measure` вернул `None` — поиск прекращён.
pub fn search(want: u8, measure: &mut dyn FnMut(i32) -> Option<u8>) -> Option<(u8, i32)> {
    let target = i32::from(want);
    let mut best: Option<(u8, i32)> = None;
    let mut tried: Vec<(i32, i32)> = Vec::new();
    let mut v = (target - 1).clamp(0, MAX_VALUE);
    for _ in 0..MAX_PROBES {
        let d = i32::from(measure(v)?);
        tried.push((v, d));
        if best.is_none_or(|(b, _)| (d - target).abs() < (i32::from(b) - target).abs()) {
            best = Some((u8::try_from(d).unwrap_or(u8::MAX), v));
        }
        if d == target {
            break;
        }
        // Наклон «ширина на единицу значения» по двум последним пробам.
        let slope = match tried.as_slice() {
            [.., (v0, d0), (v1, d1)] if v1 != v0 && (d1 - d0) * (v1 - v0) > 0 => {
                f64::from(d1 - d0) / f64::from(v1 - v0)
            }
            _ => 1.0,
        };
        let step = (f64::from(target - d) / slope).round() as i32;
        let next = (v + if step == 0 {
            (target - d).signum()
        } else {
            step
        })
        .clamp(0, MAX_VALUE);
        if tried.iter().any(|t| t.0 == next) {
            break;
        }
        v = next;
    }
    best
}

/// Не белый ли пиксель.
fn is_ink(c: Option<Rgb>) -> bool {
    c.is_some_and(|c| c.0 < 250 || c.1 < 250 || c.2 < 250)
}

/// Протяжённость закрашенного от точки `at` вдоль оси, пикселей, самой точки включая.
fn run_len(io: &mut dyn DrawIo, at: ScreenPt, dx: i32, dy: i32) -> i32 {
    let mut n = 0;
    while n <= MAX_DOT && is_ink(io.pixel(at.x + dx * n, at.y + dy * n)) {
        n += 1;
    }
    n
}

/// Ближайший к `at` закрашенный пиксель в пределах [`SEED_RADIUS`].
fn find_ink(io: &mut dyn DrawIo, at: ScreenPt) -> Option<ScreenPt> {
    if is_ink(io.pixel(at.x, at.y)) {
        return Some(at);
    }
    let mut best: Option<(i32, ScreenPt)> = None;
    for dy in -SEED_RADIUS..=SEED_RADIUS {
        for dx in -SEED_RADIUS..=SEED_RADIUS {
            let p = ScreenPt {
                x: at.x + dx,
                y: at.y + dy,
            };
            let d2 = dx * dx + dy * dy;
            if best.is_none_or(|(b, _)| d2 < b) && is_ink(io.pixel(p.x, p.y)) {
                best = Some((d2, p));
            }
        }
    }
    best.map(|b| b.1)
}

/// Центр следа, найденного в `seed`: по вертикали и горизонтали берётся середина протяжённости,
/// затем протяжённости читаются через центр. Возвращает влево, вправо, вверх, вниз (самого
/// центра включая) и центр.
fn centre_of(io: &mut dyn DrawIo, seed: ScreenPt) -> (i32, i32, i32, i32, ScreenPt) {
    let mut c = seed;
    for _ in 0..2 {
        let (u, d) = (run_len(io, c, 0, -1), run_len(io, c, 0, 1));
        c.y += (d - u) / 2;
        let (l, r) = (run_len(io, c, -1, 0), run_len(io, c, 1, 0));
        c.x += (r - l) / 2;
    }
    let (l, r) = (run_len(io, c, -1, 0), run_len(io, c, 1, 0));
    let (u, d) = (run_len(io, c, 0, -1), run_len(io, c, 0, 1));
    (l, r, u, d, c)
}

/// Поставить точку в `at` и измерить по пикселям. Холст здесь должен быть чистым белым.
/// Стирать точку должен вызывающий.
///
/// # Errors
/// [`Stop`]: хозяин вмешался, отмена или система не приняла ввод; `Stop::Tool` — точку не видно.
pub fn measure_dot(
    io: &mut dyn DrawIo,
    at: ScreenPt,
    cancelled: &dyn Fn() -> bool,
) -> Result<Dot, Stop> {
    if cancelled() {
        return Err(Stop::Cancelled);
    }
    if let Some(stop) = io.interrupted() {
        return Err(stop);
    }
    if !io.press(at) {
        return Err(io.interrupted().unwrap_or(Stop::Io));
    }
    io.pause_ms(30);
    io.release();
    io.pause_ms(SETTLE_MS);
    // Точка легла не обязательно под самым курсором: у кисти бывает смещение. Ищем след рядом,
    // а центр берём по протяжённости самого следа.
    let Some(seed) = find_ink(io, at) else {
        return Err(Stop::Tool);
    };
    let (l, r, u, d, centre) = centre_of(io, seed);
    // Точка бесконечна: измерить нельзя.
    if l + r - 1 > MAX_DOT || u + d - 1 > MAX_DOT {
        return Err(Stop::Tool);
    }
    let width = l + r - 1;
    let mut square = false;
    if width <= SHAPE_MAX {
        let (x0, y0) = (centre.x - (l - 1), centre.y - (u - 1));
        let (w, h) = (width, u + d - 1);
        let mut ink = 0;
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                ink += i32::from(is_ink(io.pixel(x, y)));
            }
        }
        square = ink as f32 >= SQUARE_FILL * (w * h) as f32;
    }
    Ok(Dot {
        width: u8::try_from(width).map_err(|_| Stop::Tool)?,
        square,
    })
}

/// Измерить кисти под нужные ширины. `set` ставит значение ползунка, `erase` стирает последний
/// мазок (отменой).
///
/// # Errors
/// [`Stop`]: вмешательство или отмена; `Stop::Tool`, если значение, точка или стирание не вышли.
pub fn calibrate(
    io: &mut dyn DrawIo,
    at: ScreenPt,
    wants: &[u8],
    set: &mut dyn FnMut(i32) -> bool,
    erase: &mut dyn FnMut(&mut dyn DrawIo) -> bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<Brushes, Stop> {
    gauge(wants, &mut |v| {
        if !set(v) {
            return Err(Stop::Tool);
        }
        let dot = measure_dot(io, at, cancelled)?;
        if !erase(io) {
            return Err(Stop::Tool);
        }
        io.pause_ms(SETTLE_MS);
        Ok(dot)
    })
}

/// То же, когда точку при значении ползунка ставит, мерит и стирает сам `probe`.
///
/// # Errors
/// [`Stop`] от `probe`.
pub fn gauge(
    wants: &[u8],
    probe: &mut dyn FnMut(i32) -> Result<Dot, Stop>,
) -> Result<Brushes, Stop> {
    let mut stopped = None;
    let mut sizes: Vec<(u8, i32)> = Vec::new();
    let mut square_max = 0;
    let mut thin_round = u8::MAX;
    for &want in wants {
        let mut seen: Vec<Dot> = Vec::new();
        let found = search(want, &mut |v| match probe(v) {
            Ok(dot) => {
                seen.push(dot);
                Some(dot.width)
            }
            Err(stop) => {
                stopped = Some(stop);
                None
            }
        });
        let Some((width, value)) = found else {
            return Err(stopped.unwrap_or(Stop::Tool));
        };
        for dot in &seen {
            if dot.square {
                square_max = square_max.max(dot.width);
            } else if dot.width <= SHAPE_MAX as u8 {
                thin_round = thin_round.min(dot.width);
            }
        }
        if !sizes.iter().any(|s| s.0 == width) {
            sizes.push((width, value));
        }
    }
    sizes.sort_by_key(|s| std::cmp::Reverse(s.0));
    // Квадрат считается до первой круглой тонкой кисти: выше неё круглые.
    let square_max = if thin_round == u8::MAX {
        square_max
    } else {
        square_max.min(thin_round.saturating_sub(1))
    };
    Ok(Brushes { sizes, square_max })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Как у Paint: до 24 пикселей ширина на единицу больше значения, дальше шаг по 2.
    fn paint_like(v: i32) -> u8 {
        u8::try_from(if v <= 23 { v + 1 } else { 2 * v - 22 }).unwrap_or(u8::MAX)
    }

    #[test]
    fn search_finds_widths_on_a_bent_scale_in_few_probes() {
        for want in [2u8, 4, 8, 18, 40] {
            let mut probes = 0;
            let found = search(want, &mut |v| {
                probes += 1;
                Some(paint_like(v))
            });
            assert_eq!(found.map(|f| f.0), Some(want), "ширина {want}");
            assert!(probes <= 4, "{want}: проб {probes}");
        }
    }

    #[test]
    fn search_gives_the_closest_when_the_exact_width_does_not_exist() {
        // Шаг по 2: нечётной ширины 41 нет.
        let found = search(41, &mut |v| Some(paint_like(v)));
        let width = found.map(|f| f.0);
        assert!(width == Some(40) || width == Some(42), "{width:?}");
    }

    /// Холст с одним квадратным следом, лёгшим со смещением от места нажатия.
    struct Offset {
        /// Смещение следа от точки нажатия и его ширина.
        shift: (i32, i32),
        width: i32,
        at: Option<ScreenPt>,
    }

    impl crate::paint::Screen for Offset {
        fn pixel(&mut self, x: i32, y: i32) -> Option<Rgb> {
            let hit = self.at.is_some_and(|a| {
                let (x0, y0) = (a.x + self.shift.0, a.y + self.shift.1);
                (x0..x0 + self.width).contains(&x) && (y0..y0 + self.width).contains(&y)
            });
            Some(if hit {
                Rgb(0, 0, 0)
            } else {
                Rgb(255, 255, 255)
            })
        }
        fn window_rect(&mut self, _: alfred_domain::WindowRef) -> Option<crate::plan::CanvasRect> {
            None
        }
        fn foreground(&mut self) -> Option<alfred_domain::WindowRef> {
            None
        }
    }

    impl DrawIo for Offset {
        fn press(&mut self, p: ScreenPt) -> bool {
            self.at = Some(p);
            true
        }
        fn drag(&mut self, _: &[ScreenPt]) -> bool {
            true
        }
        fn release(&mut self) {}
        fn interrupted(&mut self) -> Option<Stop> {
            None
        }
        fn pause_ms(&mut self, _: u64) {}
    }

    #[test]
    fn a_dot_that_lands_beside_the_cursor_is_still_measured() {
        // Замер Paint: двухпиксельная точка легла левее и выше места нажатия, под курсором пусто.
        for (width, shift) in [(2, (-3, -2)), (2, (-1, -1)), (4, (-3, 0)), (18, (-10, -9))] {
            let mut io = Offset {
                shift,
                width,
                at: None,
            };
            let at = ScreenPt { x: 500, y: 400 };
            let dot = measure_dot(&mut io, at, &|| false);
            assert_eq!(dot.map(|d| i32::from(d.width)), Ok(width), "{shift:?}");
        }
    }

    #[test]
    fn no_ink_near_the_cursor_means_no_tool() {
        let mut io = Offset {
            shift: (40, 40),
            width: 4,
            at: None,
        };
        let at = ScreenPt { x: 500, y: 400 };
        assert_eq!(measure_dot(&mut io, at, &|| false), Err(Stop::Tool));
    }
}
