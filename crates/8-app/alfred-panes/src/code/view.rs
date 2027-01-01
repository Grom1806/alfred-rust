//! Вид окна с кодом: вопрос, код из точек, кнопка и ожидание, где каждая точка это секунда.
//!
//! Код собирается из знака окна, под рукой расступается, а после нажатия утекает влево, на страницу.

use std::f32::consts::PI;

use super::{Code, LEAVE, Row};
use crate::kit::{Id, Ink, Rect, Side, Style, Touch, Ui, ease, grains, mix, rest, smooth};

/// Ширина окна.
pub(super) const WIDE: f32 = 400.0;

const PAD: f32 = 24.0;
/// Где под строкой названия стоит вопрос.
const ASK: f32 = 50.0;
/// Где начинаются коды.
const TOP: f32 = 86.0;
/// Один код: крупно, под ним отправитель и кнопка во всю ширину.
const ONE: f32 = 142.0;
/// Строка, когда кодов несколько.
const ROW: f32 = 76.0;
const GAP: f32 = 4.0;
/// Ожидание под кодами.
const WAIT: f32 = 58.0;

/// Сколько собирается код.
const ARRIVE: f32 = 0.9;

/// Высота окна для стольких кодов.
pub(super) fn high(rows: usize) -> f32 {
    TOP + WAIT
        + match rows {
            0 | 1 => ONE,
            many => many as f32 * (ROW + GAP),
        }
}

/// Конверт из точек с живой печатью.
pub(super) fn sign(ui: &mut Ui<'_>, [x, y]: [f32; 2]) {
    const MAP: [&[u8; 9]; 7] = [
        b"#########",
        b"##.....##",
        b"#.#...#.#",
        b"#..#.#..#",
        b"#...o...#",
        b"#.......#",
        b"#########",
    ];
    const STEP: f32 = 2.7;
    let (ink, live) = (ui.look.ink, ui.look.live);
    for (row, line) in MAP.iter().enumerate() {
        for (col, what) in line.iter().enumerate() {
            let at = [x + (col as f32 - 4.0) * STEP, y + (row as f32 - 3.0) * STEP];
            match what {
                b'#' => ui.dot(at, 1.1, ink),
                b'o' => ui.dot(at, 2.3, live),
                _ => {}
            }
        }
    }
}

/// Где код в своей жизни.
#[derive(Clone, Copy)]
struct Life {
    /// Сколько секунд назад начал собираться.
    age: f32,
    /// Насколько ушёл: 0 стоит, 1 его нет.
    gone: f32,
    /// Уходит на страницу, а не просто гаснет.
    put: bool,
}

/// «github.com» это место на сайте, «Steam» программа.
fn question(place: &str, many: bool) -> String {
    let what = if many {
        "Какой код вставить"
    } else {
        "Вставить"
    };
    match place {
        "" if many => format!("{what}?"),
        "" => "Вставить код?".to_owned(),
        site if site.contains('.') => format!("{what} на {site}?"),
        app => format!("{what} в {app}?"),
    }
}

/// Кто прислал и когда. Точнее минуты не нужно: рядом уже идёт один счёт секунд.
fn sender(row: &Row) -> String {
    let ago = match row.ago {
        None => return row.from.clone(),
        Some(ago) if ago < 25.0 => "только что".to_owned(),
        Some(ago) if ago < 60.0 => "меньше минуты назад".to_owned(),
        Some(ago) => format!("{} мин назад", (ago / 60.0).round()),
    };
    if row.from.is_empty() {
        ago
    } else {
        format!("{}, {ago}", row.from)
    }
}

impl Code {
    /// Нарисовать окно. Отвечает номером строки, которую нажали.
    pub(super) fn show(&self, ui: &mut Ui<'_>, body: Rect) -> Option<usize> {
        let now = ui.now();
        let moves = ui.may_move();
        let age = (now - self.since.unwrap_or(now)) as f32;
        let age = if moves { age } else { f32::MAX };
        let gone = |n: usize| {
            let (_, at) = self.put?;
            let k = ((now - at) / LEAVE) as f32;
            Some(if moves || n != self.put?.0 { k } else { 0.0 })
        };
        if age < ARRIVE + 0.2 || self.put.is_some() {
            ui.stay_awake();
        }
        let many = self.card.rows.len() > 1;
        let style = Style::new(17.0).strong();
        let at = Rect::new(PAD, ASK, body.w - PAD * 2.0, 24.0);
        ui.words(&question(&self.card.place, many), style, at, ui.look.ink);
        let mut pressed = None;
        for (n, row) in self.card.rows.iter().enumerate() {
            let life = Life {
                age: age - n as f32 * 0.12,
                gone: gone(n).unwrap_or(0.0),
                put: self.put.is_some_and(|(at, _)| at == n),
            };
            let clicked = if many {
                let y = TOP - 6.0 + n as f32 * (ROW + GAP);
                line(
                    ui,
                    Id("code", n),
                    Rect::new(12.0, y, body.w - 24.0, ROW),
                    row,
                    life,
                )
            } else {
                let place = Rect::new(PAD, TOP, body.w - PAD * 2.0, ONE);
                alone(ui, Id("code", n), place, row, life)
            };
            if clicked {
                pressed = Some(n);
            }
        }
        let below = Rect::new(PAD, body.bottom() - WAIT + 14.0, body.w - PAD * 2.0, 40.0);
        self.wait(ui, below, many);
        pressed.filter(|_| self.put.is_none())
    }

    /// Ожидание ответа: точка это секунда или её часть, живая точка идёт по ним.
    fn wait(&self, ui: &mut Ui<'_>, place: Rect, many: bool) {
        const HOP: f64 = 0.24;
        // Меньше точек уже не строка, и короткое ожидание делит секунду на части.
        const LEAST: f64 = 24.0;
        let whole = f64::from(self.card.left).max(1.0);
        let left = self.left(ui.now());
        let count = whole.ceil().clamp(LEAST, 60.0);
        let beat = whole / count;
        let passed = (whole - left) / beat;
        let hop = if ui.may_move() {
            f64::from(smooth(((passed.fract() * beat) / HOP) as f32))
        } else {
            1.0
        };
        // Первая секунда только началась: точка стоит на месте, а не прыгает.
        let at = if passed < 1.0 {
            0.0
        } else {
            passed.floor() - 1.0 + hop
        };
        if self.put.is_none() {
            let rest = (1.0 - passed.fract()) * beat;
            if hop < 1.0 && passed >= 1.0 {
                ui.stay_awake();
            } else {
                ui.wake_in(rest);
            }
        }
        let step = place.w / count as f32;
        let x = |n: f32| place.x + (n + 0.5) * step;
        let (ink, pale, live) = (ui.look.soft, ui.look.line, ui.look.live);
        let front = at as f32;
        for n in 0..count as usize {
            let along = n as f32;
            let near = (-(along - front).powi(2) / 5.0).exp();
            if along < front {
                ui.dot([x(along), place.y], 1.1 + near * 0.5, pale);
            } else {
                ui.dot([x(along), place.y], 1.35 + near * 0.9, ink);
            }
        }
        ui.dot([x(front), place.y], 3.6, live);
        let quiet = ui.look.soft.mix(ui.look.ink, 0.25);
        let style = Style::new(13.5);
        let words = Rect::new(place.x, place.y + 10.0, place.w, 20.0);
        let secs = left.ceil();
        ui.words(&format!("Жду ответа ещё {secs} с"), style, words, quiet);
        let voice = if many {
            "можно сказать, от кого"
        } else {
            "можно сказать «да»"
        };
        ui.words(voice, style.side(Side::Right), words, quiet);
    }
}

/// Один код: крупно, а нажимать можно и сам код, и кнопку.
fn alone(ui: &mut Ui<'_>, id: Id, place: Rect, row: &Row, life: Life) -> bool {
    const SIZE: f32 = 58.0;
    let touch = ui.button(id, place);
    let (at, high) = ([place.x - 3.0, place.y], SIZE);
    let wide = code(ui, at, (SIZE, place.w), row, life, touch);
    let from = Rect::new(place.x, place.y + high + 3.0, place.w, 20.0);
    ui.words(
        &sender(row),
        Style::new(14.5),
        from,
        ui.look.soft.mix(ui.look.ink, 0.25),
    );
    let place = Rect::new(place.x, place.bottom() - 48.0, place.w, 46.0);
    debug_assert!(wide <= place.w + 8.0);
    let push = Id("push", id.1);
    if life.put {
        // После нажатия точки кнопки бегут к странице, и рука им уже не мешает.
        let front = mix(place.right(), place.x - 40.0, life.gone * 1.4);
        let still = Touch { warm: 0.0, ..touch };
        ui.grainy(push, place, "Вставляю", still, |[x, _]| {
            (-((x - front) / 26.0).powi(2)).exp()
        });
    } else {
        ui.grainy(push, place, "Вставить", touch, |_| 0.0);
    }
    touch.clicked
}

/// Строка, когда кодов несколько: вся она кнопка, и ни одна заранее не выбрана.
fn line(ui: &mut Ui<'_>, id: Id, place: Rect, row: &Row, life: Life) -> bool {
    const SIZE: f32 = 33.0;
    const BUTTON: f32 = 104.0;
    let touch = ui.button(id, place);
    let warm = if life.put { 1.0 } else { touch.warm };
    ui.fill(place, 14.0, ui.look.mint.faded(warm));
    let room = place.w - BUTTON - 34.0;
    code(
        ui,
        [place.x + 10.0, place.y + 9.0],
        (SIZE, room),
        row,
        life,
        touch,
    );
    let from = Rect::new(place.x + 12.0, place.y + 46.0, room, 20.0);
    ui.words(
        &sender(row),
        Style::new(14.0),
        from,
        ui.look.soft.mix(ui.look.ink, 0.25),
    );
    let side = Rect::new(place.right() - BUTTON - 10.0, place.y + 19.0, BUTTON, 38.0);
    let side = side.shrink(f32::from(touch.is_held()));
    ui.fill(side, 12.0, ui.look.ink.mix(ui.look.accent, 0.0).faded(warm));
    if warm < 1.0 {
        outline(ui, side, ui.look.rail.faded(1.0 - warm));
    }
    let style = Style::new(15.0).strong().side(Side::Middle);
    let name = if life.put {
        "Вставляю"
    } else {
        "Вставить"
    };
    ui.line_in(name, style, side, ui.look.ink.mix(ui.look.paper, warm));
    touch.clicked
}

/// Край кнопки из мелких точек.
fn outline(ui: &mut Ui<'_>, place: Rect, ink: Ink) {
    const STEP: f32 = 4.8;
    let round = 12.0;
    let (long, high) = (place.w - round * 2.0, place.h - round * 2.0);
    let arc = round * PI / 2.0;
    let whole = 2.0 * (long + high) + 4.0 * arc;
    let count = (whole / STEP).round();
    for n in 0..count as usize {
        let mut far = n as f32 / count * whole;
        // Обход по часовой стрелке от левого верхнего угла: сторона, угол, сторона.
        let sides = [
            (long, [place.x + round, place.y], [1.0, 0.0]),
            (high, [place.right(), place.y + round], [0.0, 1.0]),
            (long, [place.right() - round, place.bottom()], [-1.0, 0.0]),
            (high, [place.x, place.bottom() - round], [0.0, -1.0]),
        ];
        for (run, from, way) in sides {
            if far < run {
                ui.dot([from[0] + way[0] * far, from[1] + way[1] * far], 1.05, ink);
                break;
            }
            far -= run;
            if far < arc {
                let (sin, cos) = (far / round).sin_cos();
                let end = [from[0] + way[0] * run, from[1] + way[1] * run];
                let inward = [-way[1], way[0]];
                let at =
                    [0, 1].map(|i| end[i] + inward[i] * round * (1.0 - cos) + way[i] * round * sin);
                ui.dot(at, 1.05, ink);
                break;
            }
            far -= arc;
        }
    }
}

/// Сам код. `(size, room)`: какой высоты хотим и сколько места по ширине; длинный станет мельче.
fn code(
    ui: &mut Ui<'_>,
    at: [f32; 2],
    (size, room): (f32, f32),
    row: &Row,
    life: Life,
    touch: Touch,
) -> f32 {
    let text = row.code.text();
    let ink = ui.look.ink;
    let Some((_, wide)) = grains(text, size) else {
        // Знака нет на решётке: лучше чёткие буквы, чем пропуск в коде.
        let style = Style::new(size * 0.6).strong();
        let place = Rect::new(at[0] + 3.0, at[1], room, size);
        let seen = if life.put { 1.0 - ease(life.gone) } else { 1.0 };
        return ui.line_in(text, style, place, ink.faded(seen));
    };
    let fit = (room / wide.max(1.0)).min(1.0);
    let Some((dots, wide)) = grains(text, size * fit) else {
        return 0.0;
    };
    let top = at[1] + size * (1.0 - fit) / 2.0;
    let from = crate::frame::SIGN;
    for (n, [x, y, r]) in dots.into_iter().enumerate() {
        let along = x / wide.max(1.0);
        let place = [at[0] + x, top + y];
        let (place, r) = arrive(from, place, r, n, life.age, along);
        let place = ui.parted(place, size * 0.55, touch);
        let (place, r) = leave(place, r, n, life, along);
        ui.dot(place, r, ink);
    }
    wide
}

/// Точка летит из знака окна на своё место, знак за знаком.
fn arrive(from: [f32; 2], to: [f32; 2], r: f32, n: usize, age: f32, along: f32) -> ([f32; 2], f32) {
    let lag = along * 0.34 + rest(n) * 0.14;
    let k = ease((age - lag) / 0.42);
    if k >= 1.0 {
        return (to, r);
    }
    let air = (k * PI).sin();
    let bend = (rest(n * 7 + 1) - 0.5) * 46.0 * air;
    let at = [
        mix(from[0], to[0], k) + bend * 0.4,
        mix(from[1], to[1], k) - bend,
    ];
    (at, if k > 0.0 { mix(0.9, r, k) } else { 0.0 })
}

/// Нажали: код утекает влево, первый знак впереди. Остальные строки просто гаснут.
fn leave(at: [f32; 2], r: f32, n: usize, life: Life, along: f32) -> ([f32; 2], f32) {
    if life.gone <= 0.0 {
        return (at, r);
    }
    if !life.put {
        return (at, r * (1.0 - ease(life.gone * 1.6)));
    }
    let lag = along * 0.42 + rest(n) * 0.16;
    let k = ((life.gone - lag) / 0.42).clamp(0.0, 1.0);
    let run = k * k;
    let away = (rest(n * 5 + 3) - 0.5) * 34.0 * run;
    let to = [at[0] - (at[0] + 30.0) * run, at[1] + away];
    (to, r * (1.0 - 0.45 * run))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hidden::Hidden;

    #[test]
    fn the_words_say_where_the_code_goes_and_who_sent_it() {
        assert_eq!(question("github.com", false), "Вставить на github.com?");
        assert_eq!(question("Steam", false), "Вставить в Steam?");
        assert_eq!(question("", true), "Какой код вставить?");
        let row = |ago| Row {
            from: "Steam".to_owned(),
            ago,
            ours: true,
            code: Hidden::new("R7K2M".to_owned()),
        };
        assert_eq!(sender(&row(Some(12.0))), "Steam, только что");
        assert_eq!(sender(&row(Some(130.0))), "Steam, 2 мин назад");
        assert_eq!(sender(&row(None)), "Steam");
    }

    #[test]
    fn every_sign_of_a_code_has_its_dots() {
        for code in ["482913", "R7K2M", "G-123456", "QWERTYUIOPASDFGHJKLZXCVBNM"] {
            assert!(grains(code, 58.0).is_some(), "{code}");
        }
        assert!(grains("Ж12", 58.0).is_none());
    }
}
