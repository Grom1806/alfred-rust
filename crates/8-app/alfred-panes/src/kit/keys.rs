//! Клавиши: что значит нажатая и в каком порядке пришло набранное.

use crate::hidden::Hidden;

/// Клавиша, которая что-то значит для окна.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Пробел.
    Space,
    /// Ввод.
    Enter,
    /// Отмена.
    Escape,
    /// Стрелка влево.
    Left,
    /// Стрелка вправо.
    Right,
    /// Стрелка вверх.
    Up,
    /// Стрелка вниз.
    Down,
    /// Следующее, что можно нажать; `true`: предыдущее.
    Tab(bool),
    /// Стереть букву перед курсором; `true`: слово.
    Erase(bool),
    /// Стереть букву за курсором; `true`: слово.
    Delete(bool),
    /// Пройти по тексту дальше, чем простой стрелкой; `true`: выделяя пройденное.
    Walk(Walk, bool),
    /// Выделить всё.
    All,
    /// Выделенное в буфер Windows.
    Copy,
    /// То же, а из текста убрать.
    Cut,
    /// Вставить из буфера. Окно читает его само и отдаёт полю уже текст.
    Paste,
    /// Вернуть, как было.
    Undo,
    /// Передумал возвращать.
    Redo,
}

/// Куда идёт курсор в тексте.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Walk {
    /// На знак влево.
    Left,
    /// На знак вправо.
    Right,
    /// На строку вверх.
    Up,
    /// На строку вниз.
    Down,
    /// К началу слова.
    WordLeft,
    /// К следующему слову.
    WordRight,
    /// В начало строки.
    Home,
    /// В конец строки.
    End,
    /// В начало текста.
    Top,
    /// В конец текста.
    Bottom,
}

impl Key {
    /// Что значит эта же клавиша вместе с Ctrl и Shift.
    #[must_use]
    pub fn with(self, ctrl: bool, shift: bool) -> Self {
        let walk = |plain, word| Self::Walk(if ctrl { word } else { plain }, shift);
        match self {
            Self::Left if ctrl || shift => walk(Walk::Left, Walk::WordLeft),
            Self::Right if ctrl || shift => walk(Walk::Right, Walk::WordRight),
            Self::Up if shift => Self::Walk(Walk::Up, true),
            Self::Down if shift => Self::Walk(Walk::Down, true),
            Self::Walk(Walk::Home, _) => walk(Walk::Home, Walk::Top),
            Self::Walk(Walk::End, _) => walk(Walk::End, Walk::Bottom),
            Self::Tab(_) => Self::Tab(shift),
            Self::Erase(_) => Self::Erase(ctrl),
            // Прежние сочетания Windows: их помнят руки.
            Self::Delete(_) if shift && !ctrl => Self::Cut,
            Self::Delete(_) => Self::Delete(ctrl),
            same => same,
        }
    }

    /// Что значит Ctrl с этой буквой. Буква латинская, какой бы язык ни был включён.
    pub fn of_letter(letter: char, shift: bool) -> Option<Self> {
        Some(match letter.to_ascii_lowercase() {
            'a' => Self::All,
            'c' => Self::Copy,
            'x' => Self::Cut,
            'v' => Self::Paste,
            'z' if shift => Self::Redo,
            'z' => Self::Undo,
            'y' => Self::Redo,
            _ => return None,
        })
    }

    /// Куда по тексту ведёт эта клавиша и выделяет ли по дороге.
    pub(super) const fn walk(self) -> Option<(Walk, bool)> {
        Some(match self {
            Self::Left => (Walk::Left, false),
            Self::Right => (Walk::Right, false),
            Self::Up => (Walk::Up, false),
            Self::Down => (Walk::Down, false),
            Self::Walk(to, stretch) => (to, stretch),
            _ => return None,
        })
    }

    /// Та же стрелка для того, кто Ctrl и Shift не различает.
    const fn plain(self) -> Self {
        match self {
            Self::Walk(Walk::Left | Walk::WordLeft, _) => Self::Left,
            Self::Walk(Walk::Right | Walk::WordRight, _) => Self::Right,
            Self::Walk(Walk::Up, _) => Self::Up,
            Self::Walk(Walk::Down, _) => Self::Down,
            same => same,
        }
    }
}

/// Одно нажатие.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Stroke {
    Key(Key),
    Letter(char),
    /// Вставка из буфера: в ней может быть и личное.
    Paste(Hidden),
}

/// Нажатия, доставшиеся кадру, по порядку: буква, набранная после стрелки, встаёт после неё.
#[derive(Default)]
pub(super) struct Strokes {
    now: Vec<Stroke>,
}

impl Strokes {
    pub(super) fn add(&mut self, stroke: Stroke) {
        self.now.push(stroke);
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.now.is_empty()
    }

    /// Кадр кончился; чего никто не взял, пропадает.
    pub(super) fn clear(&mut self) {
        self.now.clear();
    }

    /// Нажимали ли эту клавишу.
    pub(super) fn has(&self, key: Key) -> bool {
        self.now.contains(&Stroke::Key(key))
    }

    /// Поставить вместо клавиши «вставить» то, что лежит в буфере.
    pub(super) fn paste(&mut self, text: &Hidden) {
        for stroke in &mut self.now {
            if *stroke == Stroke::Key(Key::Paste) {
                *stroke = Stroke::Paste(text.clone());
            }
        }
    }

    /// Нажимали ли её; второй раз её никто не получит.
    pub(super) fn take_key(&mut self, key: Key) -> bool {
        let at = self.now.iter().position(|stroke| match stroke {
            Stroke::Key(known) => *known == key || known.plain() == key,
            _ => false,
        });
        at.map(|at| self.now.remove(at)).is_some()
    }

    /// Набранные буквы.
    pub(super) fn take_letters(&mut self) -> String {
        let mut letters = String::new();
        self.now.retain(|stroke| {
            if let Stroke::Letter(letter) = stroke {
                letters.push(*letter);
            }
            !matches!(stroke, Stroke::Letter(_))
        });
        letters
    }

    /// Всё, что досталось кадру: поле разбирает само.
    pub(super) fn take_all(&mut self) -> Vec<Stroke> {
        std::mem::take(&mut self.now)
    }

    /// Поле взяло не всё: остальное другим.
    pub(super) fn give_back(&mut self, rest: Vec<Stroke>) {
        self.now = rest;
    }
}

/// Собрать букву из половин: знаки вне первой плоскости, например рисунки, Windows присылает двумя
/// сообщениями. `half` помнит первую половину до следующего раза.
#[cfg(any(windows, test))]
pub(crate) fn join_halves(half: &mut Option<u16>, unit: u16) -> Option<char> {
    let first = half.take();
    if (0xD800..0xDC00).contains(&unit) {
        *half = Some(unit);
        return None;
    }
    let units = first.into_iter().chain([unit]);
    // Половина без пары пропадает, а следующую за ней букву не портит.
    char::decode_utf16(units).filter_map(Result::ok).last()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_arrow_with_shift_is_still_an_arrow_for_others() {
        let mut strokes = Strokes::default();
        strokes.add(Stroke::Key(Key::Left.with(true, true)));
        assert!(!strokes.take_key(Key::Right));
        assert!(strokes.take_key(Key::Left) && !strokes.take_key(Key::Left));
    }

    #[test]
    fn a_picture_comes_in_two_halves() {
        let mut half = None;
        let whole = |half: &mut Option<u16>, text: &str| -> String {
            let units = text.encode_utf16();
            units.filter_map(|unit| join_halves(half, unit)).collect()
        };
        assert_eq!(whole(&mut half, "я🙂سلام"), "я🙂سلام");
        assert_eq!(join_halves(&mut half, 0xD83D), None);
        assert_eq!(join_halves(&mut half, u16::from(b'z')), Some('z'));
    }
}
