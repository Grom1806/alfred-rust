//! Список с галочками: нажал, и строка перечеркнулась точками. Строки дописывают, убирают и таскают.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::piece::{Caption, Desk, Piece, Tie, id};
use super::plan::{Block, Item};
use super::rows::{CROSS, TEXT};
use crate::deed::{Deed, Did};
use crate::kit::{Rect, Style, Ui};

/// Высота строки из одной строчки слов.
pub(super) const ROW: f32 = 46.0;
/// Высота «2 из 5».
const TALLY: f32 = 62.0;
/// Высота строки, в которую дописывают.
pub(super) const FOOT: f32 = 50.0;
/// Столько секунд убранное можно вернуть.
const BACK: f64 = 8.0;
/// Столько же, если убрали словами: пока хозяин посмотрит и скажет «верни», проходит больше.
const BACK_SAID: f64 = 60.0;
/// Буквы строк.
pub(super) const WORDS: Style = Style::new(16.0).lines(2);

/// Строка списка.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Row {
    /// Номер строки: по нему она остаётся собой, когда её двигают.
    pub(super) key: usize,
    pub(super) text: String,
    pub(super) done: bool,
    /// Для какой ширины и какого размера букв посчитана высота, и она сама.
    #[serde(skip)]
    pub(super) high: [f32; 3],
}

/// Строка в руке.
pub(super) struct Drag {
    pub(super) key: usize,
    /// Где в строке взялась рука.
    pub(super) grip: f32,
    /// Её уже повели, а не просто нажали.
    pub(super) moved: bool,
}

/// Убранное только что.
pub(super) struct Gone {
    rows: Vec<(usize, Row)>,
    pub(super) until: f64,
}

/// Что сделали со строкой.
pub(super) enum Act {
    Flip(usize),
    Remove(usize),
}

/// Что помнится о списке.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// Каким он был в описании.
    asked: Vec<(String, Option<bool>)>,
    /// Каким его сделал хозяин.
    rows: Vec<Row>,
    /// Сколько номеров уже роздано.
    made: usize,
    /// Что он начал дописывать.
    add: String,
}

/// Список.
pub(super) struct List {
    pub(super) n: usize,
    name: Caption,
    asked: Vec<Item>,
    pub(super) rows: Vec<Row>,
    /// Сколько номеров уже роздано: номер убранной строки другой не достаётся, её ещё могут вернуть.
    made: usize,
    /// Что Альфред вписал, пока окно открыто: это надо показать.
    fresh: Vec<usize>,
    /// Строка, которую он тронул: её должно быть видно.
    looked: Option<usize>,
    /// Что сейчас дописывают.
    pub(super) add: String,
    /// Строка только что дописана: поле под ней должно остаться на виду.
    pub(super) follows: bool,
    pub(super) drag: Option<Drag>,
    pub(super) gone: Option<Gone>,
    /// Ссылка справа внизу не поместилась рядом с полем и стоит под ним.
    pub(super) low: bool,
}

/// Одно и то же слово, даже если его написали с большой буквы.
fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

impl List {
    pub(super) fn new(n: usize, name: String, asked: Vec<Item>) -> Self {
        let rows = asked.iter().enumerate().map(|(key, item)| Row {
            key,
            text: item.text.clone(),
            done: item.done.unwrap_or(false),
            ..Row::default()
        });
        Self {
            n,
            name: Caption::new(name),
            rows: rows.collect(),
            made: asked.len(),
            fresh: Vec::new(),
            looked: None,
            asked,
            add: String::new(),
            follows: false,
            drag: None,
            gone: None,
            low: false,
        }
    }

    fn next(&mut self) -> usize {
        self.made += 1;
        self.made - 1
    }

    pub(super) fn done(&self) -> usize {
        self.rows.iter().filter(|row| row.done).count()
    }

    fn above(&self, ui: &Ui<'_>) -> f32 {
        let tally = if self.rows.is_empty() { 0.0 } else { TALLY };
        self.name.high(ui) + tally
    }

    /// Высота каждой строки. Длинные слова ложатся в две строчки; меряются они один раз.
    fn measure(&mut self, ui: &mut Ui<'_>, wide: f32) {
        let scale = ui.look.text;
        for row in &mut self.rows {
            let [for_wide, for_scale, _] = row.high;
            if (for_wide - wide).abs() < 0.01 && (for_scale - scale).abs() < 0.001 {
                continue;
            }
            let [_, high] = ui.measure(&row.text, WORDS, wide - TEXT - CROSS);
            let one = WORDS.size * scale * WORDS.lead;
            row.high = [wide, scale, ROW + (high - one).max(0.0)];
        }
    }

    fn flip(&mut self, key: usize) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.key == key) {
            row.done = !row.done;
        }
    }

    /// Убрать строки, но так, чтобы их можно было вернуть.
    pub(super) fn remove(&mut self, now: f64, out: impl Fn(&Row) -> bool) {
        let mut rows = Vec::new();
        for (at, row) in std::mem::take(&mut self.rows).into_iter().enumerate() {
            if out(&row) {
                rows.push((at, row));
            } else {
                self.rows.push(row);
            }
        }
        self.gone = Some(Gone {
            rows,
            until: now + BACK,
        });
    }

    /// Убрать по просьбе. В одной просьбе убирают и несколько строк: вернутся они все вместе.
    fn remove_said(&mut self, now: f64, out: impl Fn(&Row) -> bool) -> bool {
        if !self.rows.iter().any(&out) {
            return false;
        }
        let until = now + BACK_SAID;
        let same = |gone: &Gone| (gone.until - until).abs() < 1e-6;
        let was = self.gone.take().filter(same);
        self.remove(now, out);
        if let Some(gone) = &mut self.gone {
            gone.until = until;
            // Убранное позже возвращается раньше: иначе места сойдутся не те.
            gone.rows.extend(was.into_iter().flat_map(|was| was.rows));
        }
        true
    }

    /// Отметить строку с этими словами, а без слов все. Отвечает, сменилось ли что-то.
    fn tick(&mut self, name: &str, on: bool) -> bool {
        let mut changed = false;
        for row in &mut self.rows {
            if (name.is_empty() || row.text == name) && row.done != on {
                row.done = on;
                self.looked = Some(row.key);
                changed = true;
            }
        }
        changed
    }

    /// Дописать строку. Та же вещь второй раз в список не встаёт.
    fn write(&mut self, text: &str) -> bool {
        let text = text.trim();
        if text.is_empty() || self.rows.iter().any(|row| same(&row.text, text)) {
            return false;
        }
        let key = self.next();
        self.rows.push(Row {
            key,
            text: text.to_owned(),
            ..Row::default()
        });
        self.fresh.push(key);
        true
    }

    /// Ссылка под списком.
    pub(super) fn link(&self) -> Option<&'static str> {
        match &self.gone {
            Some(_) => Some("Вернуть"),
            None if self.done() > 0 => Some("Убрать отмеченное"),
            None => None,
        }
    }

    pub(super) fn give_back(&mut self) {
        for (at, row) in self.gone.take().into_iter().flat_map(|gone| gone.rows) {
            self.rows.insert(at.min(self.rows.len()), row);
        }
    }

    /// Вписанное Альфредом проступает, а окно прокручивается к нему.
    fn show(&mut self, ui: &mut Ui<'_>, place: Rect, desk: &mut Desk) {
        let mut seen: Option<Rect> = None;
        let looked = self.looked.take();
        let mut y = place.y;
        for row in &self.rows {
            let is_fresh = self.fresh.contains(&row.key);
            if is_fresh {
                ui.set_spring(id("list in", self.n, row.key), 0.0);
            }
            if is_fresh || looked == Some(row.key) {
                let line = Rect::new(place.x, y, place.w, row.high[2]);
                let from = seen.map_or(line.y, |seen| seen.y);
                seen = Some(Rect::new(line.x, from, line.w, line.bottom() - from));
            }
            y += row.high[2];
        }
        self.fresh.clear();
        desk.seek = seen.or(desk.seek);
    }

    /// Дописать то, что стоит в поле.
    pub(super) fn put(&mut self, ui: &mut Ui<'_>) -> bool {
        let text = self.add.trim().to_owned();
        self.add.clear();
        if text.is_empty() {
            return false;
        }
        let key = self.next();
        ui.set_spring(id("list in", self.n, key), 0.0);
        self.rows.push(Row {
            key,
            text,
            ..Row::default()
        });
        true
    }
}

impl Piece for List {
    fn high(&mut self, ui: &mut Ui<'_>, wide: f32) -> f32 {
        self.measure(ui, wide);
        let rows: f32 = self.rows.iter().map(|row| row.high[2]).sum();
        self.above(ui) + rows + FOOT + if self.low { 34.0 } else { 0.0 }
    }

    fn asks(&self, _ui: &mut Ui<'_>, _wide: f32, most: f32) -> Tie {
        self.name.asks(most)
    }

    fn tie(&mut self, tie: Tie) {
        self.name.tie(tie);
    }

    fn least(&self) -> f32 {
        200.0
    }

    fn likes(&self) -> f32 {
        410.0
    }

    fn draw(&mut self, ui: &mut Ui<'_>, place: Rect, desk: &mut Desk) {
        self.measure(ui, place.w);
        let mut rest = self.name.draw(ui, place);
        if !self.rows.is_empty() {
            let (line, below) = rest.cut_top(TALLY);
            self.tally(ui, line);
            rest = below;
        }
        let high = self.rows.iter().map(|row| row.high[2]).sum();
        let (rows, below) = rest.cut_top(high);
        self.show(ui, rows, desk);
        let act = self.lines(ui, rows, desk);
        let now = ui.now();
        match act {
            Some(Act::Flip(key)) => self.flip(key),
            Some(Act::Remove(key)) => self.remove(now, |row| row.key == key),
            None => {}
        }
        desk.touched |= act.is_some();
        self.foot(ui, Rect { h: FOOT, ..below }, desk);
    }

    fn kept(&self, _now: f64) -> Value {
        let asked = self.asked.iter();
        let kept = Kept {
            asked: asked.map(|item| (item.text.clone(), item.done)).collect(),
            rows: self.rows.clone(),
            made: self.made,
            add: self.add.clone(),
        };
        serde_json::to_value(kept).unwrap_or_default()
    }

    /// Описание меняет только то, что сменилось в нём самом. Отметки, дописанное и убранное хозяином
    /// остаются как есть.
    fn recall(&mut self, kept: &Value, now: Option<f64>) {
        let Ok(kept) = Kept::deserialize(kept) else {
            return;
        };
        let was = |text: &str| kept.asked.iter().find(|(known, _)| same(known, text));
        let news = std::mem::take(&mut self.asked);
        self.rows = kept.rows;
        self.add = kept.add;
        let most = self.rows.iter().map(|row| row.key + 1).max();
        self.made = kept.made.max(most.unwrap_or(0));
        self.rows.retain(|row| {
            was(&row.text).is_none() || news.iter().any(|item| same(&item.text, &row.text))
        });
        let mut after = 0;
        for item in &news {
            let known = was(&item.text);
            let at = self.rows.iter().position(|row| same(&row.text, &item.text));
            if let Some(row) = at.and_then(|at| self.rows.get_mut(at)) {
                let said = known.and_then(|(_, done)| *done);
                if let Some(done) = item.done.filter(|_| item.done != said) {
                    row.done = done;
                }
                after = at.unwrap_or(0) + 1;
            } else if known.is_none() {
                let row = Row {
                    key: self.next(),
                    text: item.text.clone(),
                    done: item.done.unwrap_or(false),
                    ..Row::default()
                };
                if now.is_some() {
                    self.fresh.push(row.key);
                }
                self.rows.insert(after.min(self.rows.len()), row);
                after += 1;
            }
        }
        self.asked = news;
    }

    fn live(&self, block: &mut Block, _now: f64) {
        if let Block::List { items, .. } = block {
            let item = |row: &Row| Item {
                text: row.text.clone(),
                done: row.done.then_some(true),
            };
            *items = self.rows.iter().map(item).collect();
        }
    }

    fn hear(&mut self, block: &Block) {
        if let Block::List { items, .. } = block {
            self.asked.clone_from(items);
        }
    }

    fn takes(&self, deed: &Deed) -> bool {
        match deed {
            // Возвращать нечего: речь о другой части окна.
            Deed::Back => self.gone.is_some(),
            Deed::Tick(..) | Deed::Add(_) | Deed::Remove(_) | Deed::Clear(_) => true,
            _ => false,
        }
    }

    fn names(&self, deed: &Deed) -> Vec<String> {
        let mut names: Vec<_> = self.rows.iter().map(|row| row.text.clone()).collect();
        if matches!(deed, Deed::Press(_)) {
            names.extend(self.link().map(str::to_owned));
        }
        names
    }

    fn does(&mut self, deed: &Deed, now: f64, desk: &mut Desk) -> Did {
        let is_done = match deed {
            Deed::Tick(name, on) => self.tick(name, *on),
            Deed::Add(text) => self.write(text),
            Deed::Remove(name) => {
                let row = self.rows.iter().find(|row| row.text == *name);
                let key = row.map(|row| row.key);
                self.remove_said(now, |row| Some(row.key) == key)
            }
            Deed::Clear(only_done) => self.remove_said(now, |row| row.done || !only_done),
            Deed::Back => {
                let has = self.gone.is_some();
                self.give_back();
                has
            }
            Deed::Press(name) if self.link() == Some(&**name) => {
                if self.gone.is_some() {
                    self.give_back();
                } else {
                    self.remove(now, |row| row.done);
                }
                true
            }
            Deed::Press(name) => {
                let row = self.rows.iter().find(|row| row.text == *name);
                let on = row.is_some_and(|row| !row.done);
                self.tick(name, on)
            }
            _ => false,
        };
        if !is_done {
            return Did::Same;
        }
        desk.touched = true;
        desk.grown = true;
        Did::Done
    }

    /// Начал печатать, значит, дописывает.
    fn keys(&mut self, ui: &mut Ui<'_>, desk: &mut Desk) {
        let typed = ui.take_typed();
        if !typed.trim().is_empty() {
            self.add.push_str(&typed);
            ui.choose(Some(id("list add", self.n, 0)));
            ui.stay_awake();
            desk.touched = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(all: &[&str]) -> Vec<Item> {
        all.iter()
            .map(|text| Item {
                text: (*text).to_owned(),
                done: None,
            })
            .collect()
    }

    fn list(all: &[&str]) -> List {
        List::new(0, String::new(), items(all))
    }

    fn shown(list: &List) -> Vec<String> {
        let mark = |row: &Row| format!("{}{}", if row.done { "+" } else { "" }, row.text);
        list.rows.iter().map(mark).collect()
    }

    #[test]
    fn a_new_description_keeps_what_the_owner_did() {
        let mut was = list(&["хлеб", "молоко", "сыр"]);
        was.flip(1);
        was.remove(0.0, |row| row.text == "сыр");
        let key = was.next();
        was.rows.push(Row {
            key,
            text: "яйца".into(),
            done: true,
            ..Row::default()
        });
        let kept = was.kept(0.0);
        let after = |all: &[&str]| {
            let mut list = list(all);
            list.recall(&kept, None);
            shown(&list)
        };
        // То же описание: ничего не сменилось, убранное не вернулось.
        assert_eq!(
            after(&["Хлеб", "молоко", "сыр"]),
            ["хлеб", "+молоко", "+яйца"]
        );
        // Альфред убрал хлеб и вписал чай после молока.
        assert_eq!(
            after(&["молоко", "чай", "сыр"]),
            ["+молоко", "чай", "+яйца"]
        );
        // Альфред сам поставил отметку.
        let mut marked = items(&["хлеб", "молоко", "сыр"]);
        marked[0].done = Some(true);
        let mut list = List::new(0, String::new(), marked);
        list.recall(&kept, None);
        assert_eq!(shown(&list), ["+хлеб", "+молоко", "+яйца"]);
    }

    #[test]
    fn removed_rows_come_back_to_their_places() {
        let mut list = list(&["а", "б", "в", "г"]);
        list.flip(1);
        list.flip(3);
        list.remove(0.0, |row| row.done);
        assert_eq!(shown(&list), ["а", "в"]);
        // Дописанное, пока убранное ещё можно вернуть, не занимает его номер.
        let key = list.next();
        assert_eq!(key, 4);
        list.give_back();
        assert_eq!(shown(&list), ["а", "+б", "в", "+г"]);
        // Одной просьбой убрали две: вернулись обе и на свои места.
        for gone in ["в", "а"] {
            assert!(list.remove_said(5.0, |row| row.text == gone));
        }
        assert_eq!(shown(&list), ["+б", "+г"]);
        list.give_back();
        assert_eq!(shown(&list), ["а", "+б", "в", "+г"]);
    }
}
