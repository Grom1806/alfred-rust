//! Как части стоят в окне: сверху вниз, несколько в ряд, с воздухом между ними.

mod hand;

use serde_json::Value;

use super::bars::Bars;
use super::clock::Clock;
use super::count::Count;
use super::knobs::{Buttons, Choice, Slider};
use super::list::List;
use super::number::Number;
use super::picture::Picture;
use super::piece::{Desk, Piece, Spare, Tie};
use super::plan::Block;
use super::table::Table;
use super::time::Timer;
use super::watch::Watch;
use super::words::{Head, Note, Text};
use crate::deed::Way;
use crate::frame::HEAD;
use crate::kit::{Hands, Id, Letters, Rect, Scene, Style, Ui};
use crate::look::Palette;

/// Уже этого окно ставит части ближе к краю.
const NARROW: f32 = 400.0;
/// Шире этого части не растягиваются: длинную строку трудно читать.
const MOST: f32 = 720.0;
/// Воздух между частями одного ряда.
const BESIDE: f32 = 32.0;
/// Цифры главного прибора окна и тех, что стоят ниже него.
const MAIN: f32 = 132.0;
const REST: f32 = 76.0;
const TOP: f32 = 14.0;
const BOTTOM: f32 = 26.0;

/// Роды частей. Номер части складывается из рода и места среди таких же: он не съезжает, когда
/// выше неё появилась другая.
const KINDS: [&str; 15] = [
    "head", "text", "note", "list", "timer", "watch", "clock", "count", "number", "bars", "table",
    "buttons", "slider", "choice", "picture",
];

/// Приборы с большими цифрами: главный из них в окне один, и стоит он первым.
const BIG: [&str; 5] = ["timer", "watch", "clock", "count", "number"];

/// Столько номеров у частей одного рода.
const SAME: usize = 1_000;

/// Часть на своём месте.
pub(super) struct Unit {
    kind: &'static str,
    /// Её имя, а без имени заголовок над ней: по нему она узнаёт себя после обновления.
    name: String,
    n: usize,
    block: Block,
    piece: Box<dyn Piece>,
    /// Уже вспомнила своё.
    known: bool,
}

/// Что помнится об одной части.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Part {
    kind: String,
    name: String,
    has: Value,
}

/// Содержимое окна.
#[derive(Default)]
pub(super) struct Flow {
    lines: Vec<Vec<Unit>>,
    /// Насколько всё сдвинуто вверх.
    gone: f32,
    /// Насколько его можно сдвинуть и сколько видно сразу.
    far: f32,
    page: f32,
    /// Куда просили прокрутить.
    roll: Option<Way>,
}

/// Одна полоса окна: ряд или то, что от него уместилось в ширину.
struct Band {
    gap: f32,
    high: f32,
    spare: Spare,
}

/// Место части: в какой она полосе, где по ширине и сколько ей нужно.
struct Cell {
    band: usize,
    x: f32,
    w: f32,
    h: f32,
    is_alone: bool,
}

/// Воздух над частью после той, что стоит выше.
fn gap(above: Option<&str>, kind: &str) -> f32 {
    match (above, kind) {
        (None, _) => 0.0,
        (Some("head"), "text") => 8.0,
        (Some("head"), _) => 16.0,
        (Some("text"), "text") => 12.0,
        (_, "head") => 36.0,
        (Some("text"), _) => 22.0,
        (Some("buttons"), "buttons") => 10.0,
        _ => 30.0,
    }
}

/// Имя рода и имя самой части.
fn named(block: &Block) -> (&'static str, &str) {
    match block {
        Block::Head(_) | Block::Row(_) => ("head", ""),
        Block::Text(_) => ("text", ""),
        Block::Note { name, .. } => ("note", name),
        Block::List { name, .. } => ("list", name),
        Block::Timer { name, .. } => ("timer", name),
        Block::Watch { name, .. } => ("watch", name),
        Block::Clock { name, .. } => ("clock", name),
        Block::Count { name, .. } => ("count", name),
        Block::Number { name, .. } => ("number", name),
        Block::Bars { name, .. } => ("bars", name),
        Block::Table { .. } => ("table", ""),
        Block::Buttons(_) => ("buttons", ""),
        Block::Slider { name, .. } => ("slider", name),
        Block::Choice { name, .. } => ("choice", name),
        Block::Picture(_) => ("picture", ""),
    }
}

fn piece(n: usize, block: Block) -> Box<dyn Piece> {
    match block {
        Block::Head(text) => Box::new(Head(text)),
        Block::Text(text) => Box::new(Text(text)),
        Block::Note { name, text } => Box::new(Note::new(n, name, text)),
        Block::List { name, items } => Box::new(List::new(n, name, items)),
        Block::Timer {
            name,
            secs,
            go,
            run,
        } => {
            let left = run.map_or(secs, |(left, _)| left);
            Box::new(Timer::new(n, name, secs, go).from(left))
        }
        Block::Watch { name, go, run } => {
            let passed = run.map_or(0.0, |(passed, _)| passed);
            Box::new(Watch::new(n, name, go).from(passed))
        }
        Block::Clock { name, utc } => Box::new(Clock::new(n, name, utc)),
        Block::Count { name, at, goal } => Box::new(Count::new(n, name, at, goal)),
        Block::Number { name, at, note } => Box::new(Number::new(n, name, at, note)),
        Block::Bars { name, of } => Box::new(Bars::new(n, name, of)),
        Block::Table { head, rows } => Box::new(Table::new(n, head, rows)),
        Block::Buttons(of) => Box::new(Buttons::new(n, of, n.is_multiple_of(SAME))),
        Block::Slider {
            name,
            span,
            at,
            step,
            say,
        } => Box::new(Slider::new(n, name, span, at, step, say)),
        Block::Choice { name, of, at, say } => Box::new(Choice::new(n, name, of, at, say)),
        Block::Picture(rows) => Box::new(Picture::new(n, &rows)),
        // Ряд разобран на части раньше, внутри него ряда не бывает.
        Block::Row(_) => Box::new(Text(String::new())),
    }
}

impl Flow {
    pub(super) fn new(blocks: &[Block], window: &str) -> Self {
        let mut counts = [0; KINDS.len()];
        let mut head = String::new();
        let mut unit = |block: &Block| {
            if let Block::Head(text) = block {
                head.clone_from(text);
            }
            let (kind, name) = named(block);
            let at = KINDS.iter().position(|one| *one == kind).unwrap_or(0);
            let count = counts.get_mut(at).map_or(0, |count| {
                *count += 1;
                *count - 1
            });
            let n = at * SAME + count;
            Unit {
                kind,
                name: if name.is_empty() { &head } else { name }.to_owned(),
                n,
                block: block.clone(),
                piece: piece(n, block.clone()),
                known: false,
            }
        };
        // Заголовок, который повторяет строку окна, говорит то же самое второй раз.
        let again = |block: &Block| match block {
            Block::Head(text) => text.trim().to_lowercase() == window.trim().to_lowercase(),
            _ => false,
        };
        let skip = usize::from(blocks.first().is_some_and(again) && blocks.len() > 1);
        let mut lines = Vec::new();
        for block in blocks.iter().skip(skip) {
            let line: Vec<_> = match block {
                Block::Row(parts) => parts.iter().map(&mut unit).collect(),
                block => vec![unit(block)],
            };
            if !line.is_empty() {
                lines.push(line);
            }
        }
        Self {
            lines,
            ..Self::default()
        }
    }

    fn units(&self) -> impl Iterator<Item = &Unit> {
        self.lines.iter().flatten()
    }

    fn units_mut(&mut self) -> impl Iterator<Item = &mut Unit> {
        self.lines.iter_mut().flatten()
    }

    /// Род первой живой части: по нему окно выбирает свой знак.
    pub(super) fn main(&self) -> &'static str {
        let mut kinds = self.units().map(|unit| unit.kind);
        kinds
            .find(|kind| !matches!(*kind, "head" | "text"))
            .unwrap_or("text")
    }

    /// Встать полосами в такую ширину.
    fn lay(&mut self, ui: &mut Ui<'_>, wide: f32) -> (Vec<Band>, Vec<Cell>) {
        let mut bands: Vec<Band> = Vec::new();
        let mut cells = Vec::new();
        let mut above = None;
        let mut most = MAIN;
        for line in &mut self.lines {
            let least = line.iter().map(|u| u.piece.least()).fold(0.0, f32::max);
            let fit = ((wide + BESIDE) / (least + BESIDE)).floor().max(1.0) as usize;
            // Пять частей по четыре в ряд это четыре и одна; три и две стоят ровнее.
            let rows = line.len().div_ceil(fit);
            let across = line.len().div_ceil(rows.max(1)).max(1);
            let w = (wide - BESIDE * (across - 1) as f32) / across as f32;
            for (row, some) in line.chunks_mut(across).enumerate() {
                let kind = some.first().map_or("", |unit| unit.kind);
                let mut band = Band {
                    gap: if row > 0 { 26.0 } else { gap(above, kind) },
                    high: 0.0,
                    spare: Spare::No,
                };
                let is_alone = some.len() == 1;
                let mut tie = Tie { most, named: false };
                for unit in some.iter() {
                    tie = tie.meet(unit.piece.asks(ui, w, most));
                }
                if some.iter().any(|unit| BIG.contains(&unit.kind)) {
                    most = REST;
                }
                for (i, unit) in some.iter_mut().enumerate() {
                    unit.piece.tie(tie);
                    let h = unit.piece.high(ui, w);
                    band.high = band.high.max(h);
                    band.spare = match (band.spare, unit.piece.spare()) {
                        (Spare::No, one) | (one, Spare::No) => one,
                        (Spare::Some(a), Spare::Some(b)) => Spare::Some(a.max(b)),
                        _ => Spare::All,
                    };
                    cells.push(Cell {
                        band: bands.len(),
                        x: (w + BESIDE) * i as f32,
                        w,
                        h,
                        is_alone,
                    });
                }
                bands.push(band);
                above = Some(kind);
            }
        }
        (bands, cells)
    }

    /// Описать все части в этом месте окна.
    pub(super) fn draw(&mut self, ui: &mut Ui<'_>, body: Rect, desk: &mut Desk) {
        let side = if body.w < NARROW { 20.0 } else { 28.0 };
        let wide = (body.w - 2.0 * side).min(MOST);
        let left = body.x + (body.w - wide) / 2.0;
        let (mut bands, cells) = self.lay(ui, wide);
        let whole = |bands: &[Band]| -> f32 {
            let all: f32 = bands.iter().map(|band| band.gap + band.high).sum();
            all + TOP + BOTTOM
        };
        let loose = body.h - whole(&bands);
        stretch(&mut bands, loose);
        let tall = whole(&bands);
        // Приборы без текста встают посередине, а список и слова начинаются сверху.
        let is_page = |unit: &Unit| matches!(unit.kind, "text" | "note" | "list" | "table");
        let free = (body.h - tall).max(0.0);
        let drop = if self.units().any(is_page) {
            0.0
        } else {
            free * 0.42
        };
        // Нижнее поле может стать чуть уже: ради пары точек окно не прокручивают.
        let far = tall - body.h;
        let far = if far > BOTTOM / 2.0 { far } else { 0.0 };
        self.gone = self.gone.clamp(0.0, far);
        (self.far, self.page) = (far, body.h);
        let mut y = body.y + TOP + drop - self.gone;
        let mut tops = Vec::with_capacity(bands.len());
        for band in &bands {
            y += band.gap;
            tops.push(y);
            y += band.high;
        }
        let units = self.lines.iter_mut().flatten();
        ui.within(body, |ui| {
            for (unit, cell) in units.zip(&cells) {
                let (Some(band), Some(top)) = (bands.get(cell.band), tops.get(cell.band)) else {
                    continue;
                };
                let h = match unit.piece.spare() {
                    Spare::No => cell.h,
                    _ => band.high,
                };
                let low = matches!(unit.kind, "buttons" | "slider" | "choice" | "text");
                // Рядом с высоким прибором низкий стоит посередине, а не висит у верхнего края.
                let down = if low && !cell.is_alone {
                    (band.high - h) / 2.0
                } else {
                    0.0
                };
                let place = Rect::new(left + cell.x, top + down, cell.w, h);
                unit.piece.draw(ui, place, desk);
            }
        });
        // Прокрутка спрашивает о колесе последней: лист для записей крутит себя сам.
        if far > 0.0 {
            let id = Id("own", 0);
            if let Some(seek) = desk.seek.take() {
                let (top, bottom) = (seek.y - body.y - 12.0, seek.bottom() - body.bottom() + 12.0);
                if bottom > 0.0 {
                    ui.scroll_to(id, self.gone + bottom);
                } else if top < 0.0 {
                    ui.scroll_to(id, self.gone + top);
                }
            }
            if let Some(way) = self.roll.take() {
                ui.scroll_to(id, way.from(self.gone, body.h, far));
            }
            let gone = ui.scroll(id, body, tall);
            if (gone - self.gone).abs() > 0.01 {
                self.gone = gone;
                ui.stay_awake();
            }
        }
        desk.seek = None;
    }

    /// Клавиши и буквы, которые не забрало ни одно поле.
    pub(super) fn keys(&mut self, ui: &mut Ui<'_>, desk: &mut Desk) {
        for unit in self.units_mut() {
            unit.piece.keys(ui, desk);
        }
    }

    pub(super) fn turn(&mut self, now: f64, desk: &mut Desk) -> bool {
        let mut news = false;
        for unit in self.units_mut() {
            news |= unit.piece.turn(now, desk);
        }
        news
    }

    pub(super) fn next_turn(&self, now: f64) -> Option<f64> {
        let turns = self.units().filter_map(|unit| unit.piece.next_turn(now));
        turns.reduce(f64::min)
    }

    /// Звенит ли в окне таймер.
    pub(super) fn rings(&self) -> bool {
        self.units().any(|unit| unit.piece.rings())
    }

    /// Звонок погашен.
    pub(super) fn hushed(&mut self) {
        self.units_mut().for_each(|unit| unit.piece.hushed());
    }

    /// Сколько осталось, парой слов.
    pub(super) fn brief(&self, now: f64) -> Option<String> {
        self.units().find_map(|unit| unit.piece.brief(now))
    }

    /// Что сделал хозяин, часть за частью.
    pub(super) fn kept(&self, now: f64) -> Vec<Part> {
        self.units().filter_map(|unit| unit.part(now)).collect()
    }

    /// Раздать частям то, что они помнят. Отвечает тем, что не подошло ни одной: описание могло
    /// потерять часть на время, а записи хозяина в ней остаются его записями.
    pub(super) fn recall(&mut self, mut parts: Vec<Part>, now: Option<f64>) -> Vec<Part> {
        for unit in self.units_mut().filter(|unit| !unit.known) {
            let same = |part: &Part| part.kind == unit.kind && part.name == unit.name;
            if let Some(at) = parts.iter().position(same) {
                unit.piece.recall(&parts.remove(at).has, now);
                unit.known = true;
            }
        }
        // Часть переименовали: если такая была и осталась одна, это она и есть.
        for kind in KINDS {
            let only = self.units().filter(|unit| unit.kind == kind).count() == 1;
            let mut left = parts.iter().enumerate().filter(|(_, p)| p.kind == kind);
            let (Some((at, _)), None, true) = (left.next(), left.next(), only) else {
                continue;
            };
            let unit = self.units_mut().find(|unit| unit.kind == kind);
            if let Some(unit) = unit.filter(|unit| !unit.known) {
                unit.piece.recall(&parts.remove(at).has, now);
                unit.known = true;
            }
        }
        parts
    }

    /// Описание того, что в окне сейчас, вместе со сделанным хозяином.
    pub(super) fn inside(&self, now: f64) -> Vec<Block> {
        let block = |unit: &Unit| {
            let mut block = unit.block.clone();
            unit.piece.live(&mut block, now);
            block
        };
        let row = |line: &Vec<Unit>| match line.as_slice() {
            [one] => block(one),
            many => Block::Row(many.iter().map(block).collect()),
        };
        self.lines.iter().map(row).collect()
    }

    /// Мозг правил окно, глядя на него: то, что он видел, теперь и есть прежнее описание.
    pub(super) fn hear(&mut self, seen: Self) {
        let mut seen: Vec<Unit> = seen.lines.into_iter().flatten().collect();
        for unit in self.units_mut() {
            let same = |was: &Unit| was.kind == unit.kind && was.name == unit.name;
            if let Some(at) = seen.iter().position(same) {
                unit.block = seen.remove(at).block;
                unit.piece.hear(&unit.block);
            }
        }
    }

    /// Встать на место прежнего содержимого. Часть, описание которой не сменилось, переезжает целиком:
    /// таймер идёт дальше, а рисунок не собирается второй раз.
    pub(super) fn follow(&mut self, old: Self, now: f64) -> Vec<Part> {
        self.gone = old.gone;
        let mut old: Vec<Unit> = old.lines.into_iter().flatten().collect();
        for unit in self.units_mut() {
            let same = |was: &Unit| was.n == unit.n && was.block == unit.block;
            if let Some(at) = old.iter().position(same) {
                unit.piece = old.remove(at).piece;
                unit.piece.again();
                unit.known = true;
            }
        }
        let parts = old.iter().filter_map(|unit| unit.part(now)).collect();
        self.recall(parts, Some(now))
    }

    /// Размер окна, в котором всё это видно. Настоящих букв ещё нет, их ширина прикинута.
    pub(super) fn size(mut self, look: &Palette) -> [f32; 2] {
        let (mut scene, mut hands) = (Scene::default(), Hands::default());
        let mut letters = Guess;
        let mut ui = Ui::new(&mut scene, &mut hands, look, &mut letters);
        // Таблица знает свою ширину только после того, как её померили.
        let _ = self.lay(&mut ui, MOST);
        let line = |line: &Vec<Unit>| match line.as_slice() {
            [one] => one.piece.likes(),
            many => {
                let some = many.iter().map(|unit| unit.piece.likes().min(300.0));
                some.fold(0.0, f32::max) * many.len() as f32 * 0.8 + BESIDE
            }
        };
        let likes = self.lines.iter().map(line).fold(0.0, f32::max);
        // С крупными буквами растёт всё окно, и строки ломаются на тех же словах.
        let most = 760.0 * look.text;
        let wide = (likes * look.text + 56.0).clamp(340.0, most);
        let (bands, _) = self.lay(&mut ui, wide - 56.0);
        let mut tall: f32 = bands.iter().map(|band| band.gap + band.high).sum();
        // Пустому листу для записей нужен воздух, а не одна строка.
        if bands.iter().any(|band| band.spare == Spare::All) {
            tall = tall.max(400.0);
        }
        let tall = tall + TOP + BOTTOM + HEAD;
        [wide.ceil(), tall.ceil().clamp(260.0, most)]
    }
}

/// Раздать свободную высоту тем, кому она нужна: сначала листам для записей, потом столбикам.
fn stretch(bands: &mut [Band], loose: f32) {
    let count = |is: fn(Spare) -> bool| bands.iter().filter(|band| is(band.spare)).count();
    let all = count(|spare| spare == Spare::All);
    let some = count(|spare| matches!(spare, Spare::Some(_)));
    let loose = loose.max(0.0);
    for band in bands {
        band.high += match band.spare {
            Spare::All => loose / all as f32,
            Spare::Some(most) if all == 0 => most.min(loose / some as f32),
            _ => 0.0,
        };
    }
}

impl Unit {
    fn part(&self, now: f64) -> Option<Part> {
        let has = self.piece.kept(now);
        (!has.is_null()).then(|| Part {
            kind: self.kind.to_owned(),
            name: self.name.clone(),
            has,
        })
    }
}

/// Буквы на глаз: окно ещё не открыто, и мерить нечем.
pub(super) struct Guess;

impl Letters for Guess {
    fn measure(&mut self, text: &str, style: &Style, wide: f32) -> [f32; 2] {
        let one = style.size * if style.strong { 0.6 } else { 0.56 };
        let mut longest: f32 = 0.0;
        let mut rows = 0.0;
        for line in text.split('\n') {
            let long = line.chars().count() as f32 * one;
            longest = longest.max(long.min(wide));
            rows += (long / wide.max(1.0) * 1.04).ceil().max(1.0);
        }
        if style.lines > 0 {
            rows = rows.min(f32::from(style.lines));
        }
        [longest, rows * style.size * style.lead]
    }
}
