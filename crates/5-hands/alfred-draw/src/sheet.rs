//! Поиск белого листа в окне программы по пикселям.

use crate::paint::Screen;
use crate::plan::CanvasRect;
use crate::scene::Rgb;

/// Белый ли пиксель холста.
fn is_white(c: Option<Rgb>) -> bool {
    c.is_some_and(|c| c.0 >= 253 && c.1 >= 253 && c.2 >= 253)
}

/// Найти белый холст внутри окна: сетка по нижней части окна даёт белое пятно, от него
/// холст растёт вверх, вниз, влево и вправо, пока пиксели белые. Рамка холста и серое поле
/// вокруг него не белые, поэтому рост останавливается ровно на краю.
pub fn find_canvas(screen: &mut dyn Screen, window: CanvasRect) -> Option<CanvasRect> {
    let (w, h) = (window.width(), window.height());
    if w < 300 || h < 300 {
        return None;
    }
    let mut seed = None;
    let mut y = window.top + h * 35 / 100;
    'scan: while y < window.bottom - h / 20 {
        let mut x = window.left + w / 20;
        while x < window.right - w / 20 {
            let around = [(0, 0), (8, 0), (-8, 0), (0, 8), (0, -8)];
            if around
                .iter()
                .all(|(dx, dy)| is_white(screen.pixel(x + dx, y + dy)))
            {
                seed = Some((x, y));
                break 'scan;
            }
            x += 24;
        }
        y += 24;
    }
    let (sx, sy) = seed?;
    // Рост по одной оси: шагом 4, затем по пикселю назад.
    let mut grow = |dx: i32, dy: i32, limit: i32, horizontal: bool| -> i32 {
        let pos = |t: i32| {
            if horizontal {
                (sx + dx * t, sy)
            } else {
                (sx, sy + dy * t)
            }
        };
        let mut t = 0;
        while t + 4 <= limit && is_white(screen.pixel(pos(t + 4).0, pos(t + 4).1)) {
            t += 4;
        }
        while t < limit && is_white(screen.pixel(pos(t + 1).0, pos(t + 1).1)) {
            t += 1;
        }
        t
    };
    let right = grow(1, 0, window.right - sx - 1, true);
    let left = grow(-1, 0, sx - window.left - 1, true);
    let down = grow(0, 1, window.bottom - sy - 1, false);
    let up = grow(0, -1, sy - window.top - 1, false);
    let rect = CanvasRect {
        left: sx - left + 2,
        top: sy - up + 2,
        right: sx + right - 1,
        bottom: sy + down - 1,
    };
    (rect.width() >= 200 && rect.height() >= 150).then_some(rect)
}
