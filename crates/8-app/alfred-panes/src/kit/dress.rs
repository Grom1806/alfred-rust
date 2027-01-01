//! Карточка «Вид»: хозяин меняет окно руками и сразу видит, каким оно стало.
//!
//! То же самое Альфред делает по словам, и пишется это в одну и ту же запись [`Look`]. Здесь то, что
//! есть у любого окна: форма точек, цвет листа, размеры, «Как было». Своё окно добавляет само.

use super::{Id, Ink, Rect, SliderAsk, Style, Ui};
use crate::look::{Look, Shape, Tone};

/// Ширина карточки.
const WIDE: f32 = 332.0;
/// Высота одного ряда.
pub(crate) const ROW: f32 = 42.0;

/// Листы поля цвета сверху вниз: какой лист, насколько он светлый и сочный.
const SHEETS: [(Tone, f32, f32); 9] = [
    (Tone::Light, 0.985, 1.0),
    (Tone::Light, 0.955, 2.3),
    (Tone::Color, 0.88, 1.0),
    (Tone::Color, 0.77, 1.0),
    (Tone::Color, 0.64, 1.0),
    (Tone::Color, 0.50, 1.0),
    (Tone::Color, 0.38, 0.95),
    (Tone::Dark, 0.27, 1.3),
    (Tone::Dark, 0.18, 1.1),
];
/// Столько оттенков в ряду; первый столбец без цвета.
const HUES: usize = 17;

const SHAPES: [(Shape, &str); 3] = [
    (Shape::Round, "Круглые"),
    (Shape::Square, "Квадратные"),
    (Shape::Diamond, "Ромбы"),
];

/// Размер, который меняют ползунком: название, самый маленький, самый большой и нынешний. Обычный
/// у всех единица.
pub(crate) type Size<'a> = (&'a str, f32, f32, Option<f32>);

/// Чем кончили с карточкой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// «Как было».
    Reset,
    /// «Готово».
    Done,
}

/// Лист, который получится, если нажать эту точку поля.
fn sheet(row: usize, column: usize) -> Look {
    let (tone, light, rich) = SHEETS.get(row).copied().unwrap_or(SHEETS[0]);
    let gray = column == 0;
    let hue = 8.0 + column.saturating_sub(1) as f32 / (HUES - 2) as f32 * 340.0;
    Look {
        hue: Some(if gray { 165.0 } else { hue }),
        rich: Some(if gray { 0.0 } else { rich }),
        tone: Some(tone),
        light: Some(light),
        ..Look::default()
    }
}

/// Карточка «Вид».
#[derive(Debug, Default)]
pub(crate) struct Dress {
    open: bool,
    /// Краски поля цвета; считаются один раз, когда карточку открыли впервые.
    field: Vec<Ink>,
}

impl Dress {
    pub(crate) fn flip(&mut self) {
        self.open = !self.open;
        if self.field.is_empty() {
            self.field = (0..SHEETS.len() * HUES)
                .map(|n| sheet(n / HUES, n % HUES).palette().paper)
                .collect();
        }
    }

    pub(crate) fn shut(&mut self) {
        self.open = false;
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    /// Лист карточки высотой `tall` поверх окна, `part` пишет на нём ряд за рядом. Место ряда он
    /// сдвигает сам.
    pub(crate) fn card(
        &self,
        ui: &mut Ui<'_>,
        body: Rect,
        tall: f32,
        part: impl FnOnce(&Self, &mut Ui<'_>, &mut Rect),
    ) {
        let wide = WIDE.min(body.w - 16.0);
        let high = tall.min(body.h - 8.0);
        let card = Rect::new(body.right() - wide - 8.0, body.y, wide, high);
        let area = Rect::new(card.x + 18.0, card.y + 12.0, card.w - 30.0, card.h - 24.0);
        let line = ui.look.line;
        // Кант, под которым ничего не просвечивает: точки окна лежат ниже карточки.
        ui.fill(card.shrink(-1.0), 15.0, line);
        ui.fill(card, 14.0, ui.look.paper);
        let gone = ui.scroll(Id("look card", 0), area, tall - 24.0);
        ui.within(area.inset(-8.0, 0.0), |ui| {
            let mut place = Rect::new(area.x, area.y - gone, area.w - 8.0, ROW);
            part(self, ui, &mut place);
        });
        // Рука, попавшая мимо кнопок карточки, не достаёт того, что под ней.
        ui.touch(Id("look card", 1), card);
    }

    /// Поле цвета: вбок оттенок, сверху вниз от светлого листа к тёмному.
    pub(crate) fn colors(&self, ui: &mut Ui<'_>, place: &mut Rect, look: &Look) -> Option<Look> {
        let step = place.w / HUES as f32;
        let area = Rect::new(place.x, place.y, place.w, step * SHEETS.len() as f32);
        place.y += area.h + 8.0;
        let touch = ui.button(Id("look color", 0), area);
        let cell = |at: [f32; 2]| {
            let column = ((at[0] - area.x) / step).clamp(0.0, HUES as f32 - 1.0);
            let row = ((at[1] - area.y) / step).clamp(0.0, SHEETS.len() as f32 - 1.0);
            (row as usize, column as usize)
        };
        let mut news = None;
        if touch.is_held() {
            let (row, column) = cell(touch.at);
            let asked = look.clone().with(&sheet(row, column));
            news = Some(asked).filter(|asked| asked != look);
        }
        let now = news.as_ref().unwrap_or(look);
        let chosen = |row: usize, column: usize| {
            let sheet = sheet(row, column);
            now.hue == sheet.hue && now.light == sheet.light && now.rich == sheet.rich
        };
        for (n, ink) in self.field.iter().enumerate() {
            let (row, column) = (n / HUES, n % HUES);
            let at = [
                area.x + (column as f32 + 0.5) * step,
                area.y + (row as f32 + 0.5) * step,
            ];
            let far = (at[0] - touch.at[0]).hypot(at[1] - touch.at[1]) / step;
            let near = if touch.hot || touch.is_led() {
                (-far * far / 2.4).exp()
            } else {
                0.0
            };
            // Почти белую точку на белом листе видно только по ободку.
            ui.dot(at, step * (0.41 + 0.1 * near), ui.look.line);
            ui.dot(at, step * (0.37 + 0.1 * near), *ink);
            if chosen(row, column) {
                ui.dot(at, step * 0.16, ui.look.live);
            }
        }
        news
    }

    /// Карточка окна, у которого нет ничего своего. Отвечает новым видом, если его сменили.
    pub(crate) fn plain(&mut self, ui: &mut Ui<'_>, body: Rect, look: &Look) -> Option<Look> {
        const TALL: f32 = 338.0;
        let mut news = None;
        let mut end = None;
        self.card(ui, body, TALL, |card, ui, place| {
            news = shape(ui, place, look);
            news = news.take().or(card.colors(ui, place, look));
            let rows = [
                ("Точки", 0.6, 1.3, look.grain),
                ("Буквы", 0.9, 1.2, look.text),
            ];
            if let Some((n, to)) = sizes(ui, place, &rows) {
                let mut asked = look.clone();
                *(if n == 0 {
                    &mut asked.grain
                } else {
                    &mut asked.text
                }) = Some(to);
                news = Some(asked);
            }
            end = ends(ui, *place);
        });
        match end {
            Some(End::Reset) => return Some(Look::default()),
            Some(End::Done) => self.shut(),
            None => {}
        }
        news
    }
}

/// Форма точек.
pub(crate) fn shape(ui: &mut Ui<'_>, place: &mut Rect, look: &Look) -> Option<Look> {
    let now = look.shape.unwrap_or_default();
    let shape = pick(ui, "look shape", *place, &SHAPES, now);
    place.y += ROW + 4.0;
    shape.map(|shape| Look {
        shape: Some(shape),
        ..look.clone()
    })
}

/// Размеры ползунками. Отвечает, какой по счёту и каким он стал.
pub(crate) fn sizes(ui: &mut Ui<'_>, place: &mut Rect, rows: &[Size<'_>]) -> Option<(usize, f32)> {
    let mut asked = None;
    for (n, (name, low, high, at)) in rows.iter().copied().enumerate() {
        let row = Rect { h: 36.0, ..*place };
        place.y += row.h;
        let soft = ui.look.soft;
        ui.line_in(name, Style::new(14.5), Rect { w: 70.0, ..row }, soft);
        let track = Rect::new(row.x + 70.0, row.y, row.w - 74.0, row.h);
        let ask = SliderAsk {
            name,
            low,
            high,
            at: at.unwrap_or(1.0),
            usual: Some(1.0),
        };
        if let Some(to) = ui.slider(Id("look size", n), track, &ask) {
            let near = (high - low) * 0.04;
            asked = Some((n, if (to - 1.0).abs() < near { 1.0 } else { to }));
        }
    }
    place.y += 6.0;
    asked
}

/// «Как было» и «Готово».
pub(crate) fn ends(ui: &mut Ui<'_>, place: Rect) -> Option<End> {
    let style = Style::new(15.0);
    let at = [place.x, place.y];
    let reset = ui.link(Id("look end", 0), at, "Как было", 15.0).0;
    let [wide, _] = ui.measure("Готово", style, 200.0);
    let at = [place.right() - wide - 2.0, place.y];
    let done = ui.link(Id("look end", 1), at, "Готово", 15.0).0;
    match (reset, done) {
        (true, _) => Some(End::Reset),
        (_, true) => Some(End::Done),
        _ => None,
    }
}

/// Одно из нескольких, словами в ряд.
pub(crate) fn pick<T: Copy + PartialEq, const N: usize>(
    ui: &mut Ui<'_>,
    id: &'static str,
    place: Rect,
    all: &[(T, &str); N],
    now: T,
) -> Option<T> {
    let names = all.map(|(_, name)| name);
    let open = all.iter().position(|(kind, _)| *kind == now).unwrap_or(0);
    let asked = ui.tabs(id, [place.x, place.y + 4.0], &names, open)?;
    all.get(asked).map(|(kind, _)| *kind)
}
