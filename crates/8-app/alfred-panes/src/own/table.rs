//! Таблица без сетки: строки держатся на воздухе, столбцы сортируются нажатием на имя.

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::loose::{number, secs};
use super::piece::{Desk, Piece, id};
use crate::deed::{Deed, Did};
use crate::kit::{Rect, Side, Style, Ui};

const HEAD: f32 = 38.0;
const ROW: f32 = 40.0;
/// Воздух между столбцами.
const GAP: f32 = 22.0;
/// Столбец уже этого не бывает.
const LEAST: f32 = 40.0;
/// Столько строк ещё плавно меняются местами; дальше они просто встают куда надо.
const GLIDE: usize = 60;
const CELL: Style = Style::new(15.5);
const NAME: Style = Style::new(14.0);

/// Таблица.
pub(super) struct Table {
    n: usize,
    head: Vec<String>,
    rows: Vec<Vec<String>>,
    /// В каких столбцах одни числа: они стоят по правому краю.
    numbers: Vec<bool>,
    /// Строки в том порядке, в каком их показывают.
    order: Vec<usize>,
    /// По какому столбцу и от большего ли к меньшему.
    by: Option<(usize, bool)>,
    /// Ширина столбцов по их словам и размер букв, при котором она посчитана.
    natural: Vec<f32>,
    scale: f32,
}

/// Что помнится о таблице.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    by: String,
    down: bool,
}

/// Число или время в клетке, если в ней не слова с числом посередине.
fn value(cell: &str) -> Option<f64> {
    let cell = cell.trim().trim_start_matches('+');
    let first = cell.chars().next()?;
    let is_number = first.is_ascii_digit() || matches!(first, '-' | '−');
    let read = if cell.contains(':') { secs } else { number };
    is_number.then(|| read(&Value::from(cell))).flatten()
}

impl Table {
    pub(super) fn new(n: usize, head: Vec<String>, rows: Vec<Vec<String>>) -> Self {
        let is_number = |column: usize| {
            let cells = || rows.iter().filter_map(|row| row.get(column));
            let full = || cells().filter(|cell| !cell.is_empty());
            full().next().is_some() && full().all(|cell| value(cell).is_some())
        };
        Self {
            n,
            numbers: (0..head.len()).map(is_number).collect(),
            order: (0..rows.len()).collect(),
            head,
            rows,
            by: None,
            natural: Vec::new(),
            scale: 0.0,
        }
    }

    /// Встать по порядку этого столбца. Одинаковые остаются как были, пустые всегда внизу.
    fn sort(&mut self) {
        let rows = &self.rows;
        self.order = (0..rows.len()).collect();
        let Some((column, down)) = self.by else {
            return;
        };
        let is_number = self.numbers.get(column).copied().unwrap_or(false);
        let cell = |row: usize| rows.get(row).and_then(|row| row.get(column));
        let cell = |row: usize| cell(row).map_or("", String::as_str);
        self.order.sort_by(|a, b| {
            let (a, b) = (cell(*a), cell(*b));
            let empty = a.is_empty().cmp(&b.is_empty());
            let by = if is_number {
                let (a, b) = (value(a), value(b));
                a.partial_cmp(&b).unwrap_or(Ordering::Equal)
            } else {
                a.to_lowercase().cmp(&b.to_lowercase())
            };
            empty.then(if down { by.reverse() } else { by })
        });
    }

    /// Следующее нажатие на тот же столбец: наоборот, потом как было.
    fn flip(&mut self, column: usize) {
        // Числа чаще смотрят с самого большого, слова с начала алфавита.
        let first = self.numbers.get(column).copied().unwrap_or(false);
        self.by = match self.by {
            Some((at, down)) if at == column && down == first => Some((column, !first)),
            Some((at, _)) if at == column => None,
            _ => Some((column, first)),
        };
        self.sort();
    }

    fn measure(&mut self, ui: &mut Ui<'_>) {
        if (self.scale - ui.look.text).abs() < 0.001 {
            return;
        }
        self.scale = ui.look.text;
        self.natural = self
            .head
            .iter()
            .enumerate()
            .map(|(column, name)| {
                let mut wide = ui.measure(name, NAME.strong(), 600.0)[0] + 12.0;
                for cell in self.rows.iter().take(80).filter_map(|row| row.get(column)) {
                    wide = wide.max(ui.measure(cell, CELL, 600.0)[0]);
                }
                wide.max(LEAST)
            })
            .collect();
    }

    /// Левый край и ширина каждого столбца. Лишнее место достаётся столбцам со словами, нехватку
    /// делят самые широкие.
    fn columns(&self, place: Rect) -> Vec<(f32, f32)> {
        let count = self.natural.len();
        let room = (place.w - GAP * count.saturating_sub(1) as f32).max(LEAST);
        let mut wide = self.natural.clone();
        let all: f32 = wide.iter().sum();
        if all > room {
            // Общий потолок, выше которого столбцы обрезаются: узкие он не трогает.
            let (mut low, mut high) = (0.0, room);
            for _ in 0..24 {
                let most = f32::midpoint(low, high);
                let sum: f32 = wide.iter().map(|w| w.min(most)).sum();
                if sum > room {
                    high = most;
                } else {
                    low = most;
                }
            }
            for w in &mut wide {
                *w = w.min(low);
            }
        } else {
            let words = self.numbers.iter().filter(|is| !**is).count();
            let share = (room - all) / if words == 0 { count } else { words } as f32;
            for (w, is_number) in wide.iter_mut().zip(&self.numbers) {
                if words == 0 || !is_number {
                    *w += share;
                }
            }
        }
        let mut x = place.x;
        let place = |w: f32| {
            let at = (x, w);
            x += w + GAP;
            at
        };
        wide.into_iter().map(place).collect()
    }

    fn side(&self, column: usize) -> Side {
        if self.numbers.get(column) == Some(&true) {
            Side::Right
        } else {
            Side::Left
        }
    }

    /// Имена столбцов. Отвечает тем, на который нажали.
    fn names(&self, ui: &mut Ui<'_>, top: Rect, columns: &[(f32, f32)]) -> Option<usize> {
        let (ink, soft, live) = (ui.look.ink, ui.look.soft, ui.look.live);
        let mut asked = None;
        for (i, (name, (x, wide))) in self.head.iter().zip(columns).enumerate() {
            let area = Rect::new(x - GAP / 2.0, top.y, wide + GAP, HEAD);
            let touch = ui.button(id("table by", self.n, i), area);
            if touch.clicked {
                asked = Some(i);
            }
            let by = self.by.filter(|(at, _)| *at == i);
            let on = ui.spring(id("table on", self.n, i), f32::from(by.is_some()), 14.0);
            let side = self.side(i);
            let style = NAME.side(side);
            let style = if by.is_some() { style.strong() } else { style };
            // Стрелка стоит с той стороны, где у слов пусто.
            let place = match side {
                Side::Right => Rect::new(*x, top.y, *wide, HEAD),
                _ => Rect::new(*x, top.y, wide - 12.0, HEAD),
            };
            let paint = soft.mix(ink, on.max(touch.warm));
            let [long, _] = ui.measure(name, style, place.w);
            ui.line_in(name, style, place, paint);
            let at = match side {
                Side::Right => place.right() - long - 10.0,
                _ => place.x + long + 9.0,
            };
            let down = by.is_some_and(|(_, down)| down);
            let turn = ui.spring(id("table turn", self.n, i), f32::from(down), 14.0) * 2.0 - 1.0;
            let y = top.y + HEAD / 2.0 + 0.5;
            // Уголок из трёх точек: остриём туда, где большее.
            for (dx, dy) in [(0.0, 2.4), (-3.4, -1.4), (3.4, -1.4)] {
                ui.dot([at + dx, y + dy * turn], 1.7 * on, live);
            }
        }
        asked
    }
}

impl Piece for Table {
    fn high(&mut self, _ui: &mut Ui<'_>, _wide: f32) -> f32 {
        HEAD + 6.0 + ROW * self.rows.len() as f32
    }

    fn least(&self) -> f32 {
        260.0
    }

    fn likes(&self) -> f32 {
        let natural: f32 = self.natural.iter().map(|wide| wide + GAP).sum();
        (natural + 30.0).clamp(380.0, 660.0)
    }

    fn draw(&mut self, ui: &mut Ui<'_>, place: Rect, desk: &mut Desk) {
        self.measure(ui);
        let columns = self.columns(place);
        let (line, below) = place.cut_top(HEAD);
        if let Some(column) = self.names(ui, line, &columns) {
            self.flip(column);
            desk.touched = true;
            ui.stay_awake();
        }
        let (ink, rail, mint) = (ui.look.ink, ui.look.rail, ui.look.mint);
        ui.dotted(place.x, place.right(), line.bottom(), rail);
        for (slot, row) in self.order.iter().enumerate() {
            let y = ROW * slot as f32;
            let y = if self.rows.len() <= GLIDE {
                ui.spring(id("table y", self.n, *row), y, 13.0)
            } else {
                y
            };
            let area = Rect::new(place.x - 10.0, below.y + 6.0 + y, place.w + 20.0, ROW);
            let Some(cells) = self.rows.get(*row).filter(|_| ui.sees(area)) else {
                continue;
            };
            let touch = ui.touch(id("table row", self.n, *row), area);
            ui.fill(area, 10.0, mint.faded(touch.warm * 0.8));
            for (i, (cell, (x, wide))) in cells.iter().zip(&columns).enumerate() {
                let place = Rect::new(*x, area.y, *wide, ROW);
                ui.line_in(cell, CELL.side(self.side(i)), place, ink);
            }
        }
    }

    fn names(&self, deed: &Deed) -> Vec<String> {
        if matches!(deed, Deed::Press(_)) {
            self.head.clone()
        } else {
            Vec::new()
        }
    }

    fn does(&mut self, deed: &Deed, _now: f64, desk: &mut Desk) -> Did {
        let Deed::Press(name) = deed else {
            return Did::No;
        };
        let Some(column) = self.head.iter().position(|head| head == name) else {
            return Did::No;
        };
        self.flip(column);
        desk.touched = true;
        Did::Done
    }

    fn kept(&self, _now: f64) -> Value {
        let Some((column, down)) = self.by else {
            return Value::Null;
        };
        let by = self.head.get(column).cloned().unwrap_or_default();
        serde_json::to_value(Kept { by, down }).unwrap_or_default()
    }

    fn recall(&mut self, kept: &Value, _now: Option<f64>) {
        let Ok(kept) = Kept::deserialize(kept) else {
            return;
        };
        let column = self.head.iter().position(|name| *name == kept.by);
        self.by = column.map(|column| (column, kept.down));
        self.sort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_goes_up_down_and_back() {
        let rows = [
            ["Анна", "9"],
            ["борис", ""],
            ["Вера", "1 200"],
            ["Глеб", "30"],
        ];
        let rows = rows.map(|row| row.map(String::from).to_vec()).to_vec();
        let mut table = Table::new(0, vec!["Имя".into(), "Шаги".into()], rows);
        assert_eq!(table.numbers, [false, true]);
        let mut after = |column| {
            table.flip(column);
            table.order.clone()
        };
        // Числа сначала от большего, пустое внизу в обе стороны.
        assert_eq!(after(1), [2, 3, 0, 1]);
        assert_eq!(after(1), [0, 3, 2, 1]);
        assert_eq!(after(1), [0, 1, 2, 3]);
        assert_eq!(after(0), [0, 1, 2, 3]);
        assert_eq!(after(0), [3, 2, 1, 0]);
        assert!(value("6:30") < value("6:40") && value("23:10") > value("6:40"));
        assert_eq!((value("дом 5"), value("−3°")), (None, Some(-3.0)));
    }
}
