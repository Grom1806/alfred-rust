//! Курсор в тексте: где он стоит, что выделено и как вернуть прежнее. Рисует его [`super::edit`].

use std::ops::Range;

use super::steps::{sign_after, sign_before, word_after, word_before};
use super::{Letter, Walk};
use crate::hidden::Hidden;

/// Столько правок можно вернуть.
const STEPS: usize = 200;
/// Длиннее текст в поле бывает только из случайной вставки, а раскладывать его пришлось бы на каждой
/// букве.
const MOST: usize = 100_000;

/// Курсор и правки, которые можно вернуть.
#[derive(Default)]
pub(super) struct Caret {
    /// Перед каким байтом стоит.
    pub(super) at: usize,
    /// Другой край выделенного; совпал с `at`, значит, не выделено ничего.
    from: usize,
    /// Стоит за своим знаком, а не перед следующим. На переносе это разные строки, хотя байт один.
    late: bool,
    /// К какому месту строки возвращаются стрелки вверх и вниз, пройдя через короткую строку.
    column: Option<f32>,
    undo: Vec<Change>,
    redo: Vec<Change>,
}

/// Правка: с этого байта было `was`, а стало столько новых байт.
struct Change {
    at: usize,
    was: Hidden,
    now: usize,
}

impl Caret {
    /// Курсор в конце текста; `all`: и весь он выделен.
    pub(super) fn at_end(text: &str, all: bool) -> Self {
        Self {
            at: text.len(),
            from: if all { 0 } else { text.len() },
            ..Self::default()
        }
    }

    /// Выделенное.
    pub(super) fn chosen(&self) -> Range<usize> {
        self.at.min(self.from)..self.at.max(self.from)
    }

    /// Встать сюда; `stretch`: потянув за собой выделение.
    pub(super) fn go(&mut self, at: usize, stretch: bool) {
        self.land(at, false, stretch);
        self.column = None;
    }

    /// То же туда, куда показала рука.
    pub(super) fn go_to(&mut self, (at, late): (usize, bool), stretch: bool) {
        self.land(at, late, stretch);
        self.column = None;
    }

    fn land(&mut self, at: usize, late: bool, stretch: bool) {
        self.at = at;
        self.late = late;
        if !stretch {
            self.from = at;
        }
    }

    /// Выделить этот кусок.
    pub(super) fn choose(&mut self, part: Range<usize>) {
        self.go(part.start, false);
        self.go(part.end, true);
    }

    /// Вписать на место выделенного. Отвечает, сменился ли текст.
    pub(super) fn put(&mut self, text: &mut String, piece: &str) -> bool {
        self.replace(text, self.chosen(), piece)
    }

    /// Стереть от курсора до этого места, а если что-то выделено, то выделенное.
    pub(super) fn erase_to(&mut self, text: &mut String, to: usize) -> bool {
        let part = match self.chosen() {
            none if none.is_empty() => self.at.min(to)..self.at.max(to),
            chosen => chosen,
        };
        self.replace(text, part, "")
    }

    /// Край соседнего знака или слова: после курсора или перед ним.
    pub(super) fn beside(&self, text: &str, after: bool, word: bool) -> usize {
        match (after, word) {
            (true, true) => word_after(text, self.at),
            (true, false) => sign_after(text, self.at),
            (false, true) => word_before(text, self.at),
            (false, false) => sign_before(text, self.at),
        }
    }

    fn replace(&mut self, text: &mut String, part: Range<usize>, piece: &str) -> bool {
        let room = MOST.saturating_sub(text.len() - part.len());
        let piece = piece.get(..piece.floor_char_boundary(room));
        let (Some(was), Some(piece)) = (text.get(part.clone()), piece) else {
            return false;
        };
        if was.is_empty() && piece.is_empty() {
            return false;
        }
        let change = Change {
            at: part.start,
            was: Hidden::new(was.to_owned()),
            now: piece.len(),
        };
        // Буквы одного слова возвращаются вместе, а новое слово это уже новая правка.
        let before = text.get(..part.start).and_then(|t| t.chars().next_back());
        let inside = before.is_some_and(|c| !c.is_whitespace()) || piece.trim().is_empty();
        let typed = piece.chars().nth(1).is_none();
        text.replace_range(part.clone(), piece);
        self.go(part.start + piece.len(), false);
        self.redo.clear();
        self.remember(change, typed && inside);
        true
    }

    fn remember(&mut self, new: Change, joins: bool) {
        if let Some(last) = self.undo.last_mut().filter(|_| joins) {
            if new.was.text().is_empty() && new.at == last.at + last.now {
                last.now += new.now;
                return;
            }
            let (was, gone) = (last.was.text(), new.was.text());
            if new.now == 0 && last.now == 0 && new.at + gone.len() == last.at {
                last.was = Hidden::new([gone, was].concat());
                last.at = new.at;
                return;
            }
            if new.now == 0 && last.now == 0 && new.at == last.at {
                last.was = Hidden::new([was, gone].concat());
                return;
            }
        }
        if self.undo.len() >= STEPS {
            self.undo.remove(0);
        }
        self.undo.push(new);
    }

    /// Вернуть последнюю правку; `again`: вернуть возвращённую. Отвечает, было ли что.
    pub(super) fn turn_back(&mut self, text: &mut String, again: bool) -> bool {
        let (from, to) = if again {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let Some(change) = from.pop() else {
            return false;
        };
        let part = change.at..change.at + change.now;
        let Some(now) = text.get(part.clone()) else {
            return false;
        };
        let was = change.was.text();
        to.push(Change {
            at: change.at,
            was: Hidden::new(now.to_owned()),
            now: was.len(),
        });
        text.replace_range(part, was);
        self.go(change.at + was.len(), false);
        true
    }

    /// Пройти по тексту.
    pub(super) fn walk(&mut self, rows: &Rows<'_>, to: Walk, stretch: bool) {
        let text = rows.text;
        let chosen = self.chosen();
        let [x, row] = rows.caret(self.at, self.late);
        // Внутри арабского слова «вперёд» по тексту это влево на экране.
        let back = rows.runs_back(self.at);
        let at = match to {
            // Без Shift первая стрелка только снимает выделение.
            Walk::Left if !stretch && !chosen.is_empty() => chosen.start,
            Walk::Right if !stretch && !chosen.is_empty() => chosen.end,
            Walk::Left => self.beside(text, back, false),
            Walk::Right => self.beside(text, !back, false),
            Walk::WordLeft => self.beside(text, back, true),
            Walk::WordRight => self.beside(text, !back, true),
            Walk::Home => rows.span(row as usize).start,
            Walk::End => {
                let end = rows.span(row as usize).end;
                self.go_to((end, true), stretch);
                return;
            }
            Walk::Top => 0,
            Walk::Bottom => text.len(),
            Walk::Up | Walk::Down => {
                let next = if to == Walk::Up { row - 1.0 } else { row + 1.0 };
                let x = self.column.unwrap_or(x);
                let (at, late) = match next {
                    n if n < 0.0 => (0, false),
                    n if n > rows.last() as f32 => (text.len(), false),
                    n => rows.near([x, n]),
                };
                self.land(at, late, stretch);
                self.column = Some(x);
                return;
            }
        };
        self.go(at, stretch);
    }

    /// Где курсор стоит в этой надписи: место в строке и её номер.
    pub(super) fn place(&self, rows: &Rows<'_>) -> [f32; 2] {
        rows.caret(self.at, self.late)
    }
}

/// Надпись, разложенная по строкам. Высоту строки здесь никто не знает: вниз считают строками.
pub(super) struct Rows<'a> {
    pub(super) letters: &'a [Letter],
    pub(super) text: &'a str,
}

impl Rows<'_> {
    /// Номер последней строки. После перевода строки в конце текста есть ещё одна, пустая.
    pub(super) fn last(&self) -> usize {
        let row = self.letters.last().map_or(0, |letter| letter.row);
        row + usize::from(self.text.ends_with('\n'))
    }

    /// Где кончается этот знак.
    fn end_of(&self, n: usize) -> usize {
        self.letters.get(n + 1).map_or(self.text.len(), |l| l.from)
    }

    fn is_break(&self, letter: &Letter) -> bool {
        self.text
            .get(letter.from..)
            .is_some_and(|t| t.starts_with('\n'))
    }

    /// Место курсора в строке и её номер.
    fn caret(&self, at: usize, late: bool) -> [f32; 2] {
        let next = self.letters.partition_point(|letter| letter.from < at);
        let was = next.checked_sub(1).and_then(|n| self.letters.get(n));
        let was = was.filter(|letter| !self.is_break(letter));
        let is = self.letters.get(next);
        let tail = |l: &Letter| [if l.back { l.x } else { l.x + l.wide }, l.row as f32];
        let head = |l: &Letter| [if l.back { l.x + l.wide } else { l.x }, l.row as f32];
        match (was, is) {
            (Some(was), _) if late => tail(was),
            (_, Some(is)) if is.from == at => head(is),
            // Посреди знака, который шрифт слил из двух букв.
            (Some(was), _) if at < self.end_of(next - 1) => {
                let long = (self.end_of(next - 1) - was.from) as f32;
                let part = (at - was.from) as f32 / long;
                let part = if was.back { 1.0 - part } else { part };
                [was.x + was.wide * part, was.row as f32]
            }
            (Some(was), _) => tail(was),
            (None, _) => [0.0, self.last() as f32],
        }
    }

    /// Идёт ли текст у курсора справа налево.
    fn runs_back(&self, at: usize) -> bool {
        let next = self.letters.partition_point(|letter| letter.from < at);
        let beside = [Some(next), next.checked_sub(1)];
        let mut beside = beside.into_iter().flatten();
        beside.any(|n| self.letters.get(n).is_some_and(|letter| letter.back))
    }

    /// Куда встанет курсор, если нажать сюда: `x` и номер строки.
    pub(super) fn near(&self, [x, row]: [f32; 2]) -> (usize, bool) {
        let row = (row.max(0.0) as usize).min(self.last());
        let mut best = (f32::MAX, (self.text.len(), false));
        let mut offer = |edge: f32, to: (usize, bool)| {
            let far = (edge - x).abs();
            if far < best.0 {
                best = (far, to);
            }
        };
        for (n, letter) in self.letters.iter().enumerate() {
            if letter.row != row {
                continue;
            }
            let (left, right) = (letter.x, letter.x + letter.wide);
            let (head, tail) = if letter.back {
                (right, left)
            } else {
                (left, right)
            };
            offer(head, (letter.from, false));
            if !self.is_break(letter) {
                offer(tail, (self.end_of(n), true));
            }
        }
        best.1
    }

    /// С какого байта строка начинается и перед каким кончается.
    fn span(&self, row: usize) -> Range<usize> {
        let from = self.letters.partition_point(|letter| letter.row < row);
        let to = self.letters.partition_point(|letter| letter.row <= row);
        let start = self.letters.get(from).map_or(self.text.len(), |l| l.from);
        let end = match to.checked_sub(1).filter(|last| *last >= from) {
            Some(last) => match self.letters.get(last) {
                Some(letter) if self.is_break(letter) => letter.from,
                _ => self.end_of(last),
            },
            None => start,
        };
        start..end
    }

    /// Что закрасить под этим куском текста: номер строки и края.
    pub(super) fn cover(&self, part: Range<usize>, stub: f32) -> Vec<(usize, [f32; 2])> {
        let mut made: Vec<(usize, [f32; 2])> = Vec::new();
        for letter in self.letters {
            if !part.contains(&letter.from) {
                continue;
            }
            // Выделенный перевод строки виден коротким хвостом, иначе пустых строк не заметить.
            let wide = if self.is_break(letter) {
                stub
            } else {
                letter.wide
            };
            let (left, right) = (letter.x, letter.x + wide);
            let near = |a: f32, b: f32| (a - b).abs() < 0.5;
            match made.last_mut() {
                Some((row, edges)) if *row == letter.row && near(edges[1], left) => {
                    edges[1] = right;
                }
                Some((row, edges)) if *row == letter.row && near(edges[0], right) => {
                    edges[0] = left;
                }
                _ => made.push((letter.row, [left, right])),
            }
        }
        made
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Буквы по десять, строка шириной в четыре; перевод строки ширины не имеет.
    fn laid(text: &str) -> Vec<Letter> {
        let (mut x, mut row) = (0.0, 0);
        let mut made = Vec::new();
        for (from, letter) in text.char_indices() {
            let wide = if letter == '\n' { 0.0 } else { 10.0 };
            if x + wide > 40.0 {
                (x, row) = (0.0, row + 1);
            }
            let back = ('\u{600}'..'\u{700}').contains(&letter);
            made.push(Letter {
                from,
                x,
                wide,
                row,
                back,
            });
            x += wide;
            if letter == '\n' {
                (x, row) = (0.0, row + 1);
            }
        }
        made
    }

    #[test]
    fn typing_comes_back_by_words_and_erasing_at_once() {
        let mut text = String::new();
        let mut caret = Caret::default();
        for letter in "новый дом".chars() {
            caret.put(&mut text, letter.encode_utf8(&mut [0; 4]));
        }
        assert!(caret.turn_back(&mut text, false));
        assert_eq!(text, "новый ");
        assert!(caret.turn_back(&mut text, true));
        assert_eq!((text.as_str(), caret.at), ("новый дом", text.len()));
        for _ in 0..3 {
            let to = caret.beside(&text, false, false);
            caret.erase_to(&mut text, to);
        }
        assert_eq!(text, "новый ");
        assert!(caret.turn_back(&mut text, false));
        assert_eq!(text, "новый дом");
        // Вставка поверх выделенного это одна правка.
        caret.choose(0.."новый".len());
        caret.put(&mut text, "старый");
        assert_eq!(text, "старый дом");
        caret.turn_back(&mut text, false);
        assert_eq!(text, "новый дом");
        while caret.turn_back(&mut text, false) {}
        assert_eq!(text, "");
    }

    #[test]
    fn arrows_walk_rows_and_remember_the_column() {
        let text = "абвгдежз\nи\nклмн";
        let letters = laid(text);
        let rows = Rows {
            letters: &letters,
            text,
        };
        let mut caret = Caret::default();
        caret.walk(&rows, Walk::End, false);
        // Конец первой строки, а не начало второй, хотя байт у них один.
        assert_eq!((caret.at, caret.place(&rows)), (8, [40.0, 0.0]));
        caret.walk(&rows, Walk::Down, false);
        assert_eq!(caret.place(&rows), [40.0, 1.0]);
        caret.walk(&rows, Walk::Down, false);
        assert_eq!(caret.place(&rows), [10.0, 2.0]);
        caret.walk(&rows, Walk::Down, true);
        assert_eq!(caret.place(&rows), [40.0, 3.0]);
        assert_eq!(text.get(caret.chosen()), Some("\nклмн"));
        caret.walk(&rows, Walk::Home, false);
        assert_eq!(caret.place(&rows), [0.0, 3.0]);
        caret.walk(&rows, Walk::Top, false);
        caret.walk(&rows, Walk::Up, false);
        assert_eq!(caret.at, 0);
    }

    #[test]
    fn a_hand_finds_the_sign_under_it() {
        let text = "абвгд\n";
        let letters = laid(text);
        let rows = Rows {
            letters: &letters,
            text,
        };
        assert_eq!(rows.near([14.0, 0.3]), (2, true));
        assert_eq!(rows.near([900.0, 0.0]), (8, true));
        assert_eq!(rows.near([-5.0, 1.9]), (8, false));
        assert_eq!(rows.near([900.0, 1.0]), (10, true));
        // После перевода строки в конце есть ещё одна строка, пустая.
        assert_eq!(rows.near([3.0, 7.0]), (text.len(), false));
        assert_eq!(rows.caret(text.len(), false), [0.0, 2.0]);
        let seen = rows.cover(2..text.len(), 4.0);
        assert_eq!(seen, [(0, [10.0, 40.0]), (1, [0.0, 14.0])]);
        let none = Rows {
            letters: &[],
            text: "",
        };
        assert_eq!((none.near([5.0, 3.0]), none.last()), ((0, false), 0));
        assert_eq!(none.caret(0, true), [0.0, 0.0]);
    }

    #[test]
    fn in_arabic_the_left_arrow_goes_forward() {
        let text = "سلام";
        let mut letters = laid(text);
        for letter in &mut letters {
            letter.x = 30.0 - letter.x;
        }
        let rows = Rows {
            letters: &letters,
            text,
        };
        let mut caret = Caret::default();
        assert_eq!(caret.place(&rows), [40.0, 0.0]);
        caret.walk(&rows, Walk::Left, false);
        assert_eq!((caret.at, caret.place(&rows)), (2, [30.0, 0.0]));
        assert_eq!(rows.near([1.0, 0.0]), (text.len(), true));
        assert_eq!(rows.cover(0..4, 4.0), [(0, [20.0, 40.0])]);
    }
}
