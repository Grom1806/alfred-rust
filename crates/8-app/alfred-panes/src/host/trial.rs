//! Проба: рука по строкам и снимок кадра в файл. Нужна, чтобы проверить окно без хозяина, и
//! включается только словом запуска `--shots`: Альфред её никогда не просит.
//!
//! ```text
//! {"tap":[533,329]}   {"point":[600,200]}   {"press":[x,y]}   {"release":[x,y]}
//! {"twice":[x,y]}     {"reach":[x,y]}       {"listen":false}  {"clip":"текст в буфер"}
//! {"key":"space"}     {"type":"рассвет"}    {"roll":2}        {"size":[420,700]}
//! {"key":"ctrl+shift+left"}                 {"shot":"имя"}
//! ```
//!
//! Клавиши: space, enter, escape, left, right, up, down, home, end, tab, erase, delete и с `ctrl+`
//! буквы a, c, x, v, z, y. Перед любой можно поставить `ctrl+` и `shift+`.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::hidden::Hidden;
use crate::kit::{Key, Press, Walk};
use crate::sys::Event;

/// Проба с папкой для снимков.
pub(super) struct Trial {
    home: PathBuf,
}

/// Что сделать.
pub(super) enum Deed {
    Hand(Vec<Event>),
    Size([f32; 2]),
    Clip(Hidden),
    Shot(PathBuf),
    Fly(PathBuf),
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Line {
    Tap([f32; 2]),
    Twice([f32; 2]),
    Reach([f32; 2]),
    Point([f32; 2]),
    Press([f32; 2]),
    Release([f32; 2]),
    Key(String),
    Type(String),
    Roll(f32),
    Listen(bool),
    Clip(Hidden),
    Size([f32; 2]),
    Shot(String),
    /// `{"fly":"имя"}`: дальше каждый полёт окна ложится в файлы `имя-in-0`…`имя-in-9` и
    /// `имя-out-0`…`имя-out-5`.
    Fly(String),
}

impl Trial {
    pub(super) fn new(home: PathBuf) -> Self {
        Self { home }
    }

    /// Строка пробы или `None`, если это обычная строка Альфреда.
    pub(super) fn line(&self, line: &str) -> Option<Deed> {
        let line: Line = serde_json::from_str(line).ok()?;
        let at = |at| Event::Point(Some(at));
        let tap = |spot, how| vec![at(spot), Event::Press(how), Event::Release];
        Some(match line {
            Line::Tap(spot) => Deed::Hand(tap(spot, Press::Once)),
            Line::Twice(spot) => Deed::Hand(tap(spot, Press::Twice)),
            Line::Reach(spot) => Deed::Hand(tap(spot, Press::Reach)),
            Line::Point(spot) => Deed::Hand(vec![at(spot)]),
            Line::Press(spot) => Deed::Hand(vec![at(spot), Event::Press(Press::Once)]),
            Line::Release(spot) => Deed::Hand(vec![at(spot), Event::Release]),
            Line::Roll(steps) => Deed::Hand(vec![Event::Roll(steps)]),
            Line::Type(text) => Deed::Hand(text.chars().map(Event::Write).collect()),
            Line::Key(name) => Deed::Hand(vec![Event::Key(key(&name)?)]),
            Line::Listen(on) => Deed::Hand(vec![Event::Listen(on)]),
            Line::Clip(text) => Deed::Clip(text),
            Line::Size(size) => Deed::Size(size),
            Line::Shot(name) => Deed::Shot(self.home.join(format!("{name}.bmp"))),
            Line::Fly(name) => Deed::Fly(self.home.join(name)),
        })
    }

    /// Записать кадр картинкой BMP: её открывает что угодно, а писать её почти нечем.
    pub(super) fn save(path: &Path, [wide, high]: [u32; 2], pixels: &[u8]) {
        const HEAD: u32 = 54;
        let size = pixels.len() as u32;
        let mut file = Vec::with_capacity(pixels.len() + HEAD as usize);
        file.extend(b"BM");
        for value in [HEAD + size, 0, HEAD, 40, wide] {
            file.extend(value.to_le_bytes());
        }
        // Отрицательная высота: строки идут сверху вниз.
        file.extend((-(high as i32)).to_le_bytes());
        file.extend([1, 0, 32, 0]);
        for value in [0, size, 0, 0, 0, 0] {
            file.extend(u32::to_le_bytes(value));
        }
        file.extend(pixels);
        if let Err(why) = std::fs::write(path, file) {
            eprintln!("Окна: снимок {} не записался: {why}", path.display());
        }
    }
}

fn key(name: &str) -> Option<Key> {
    let (mut ctrl, mut shift) = (false, false);
    let mut name = name;
    while let Some((with, rest)) = name.split_once('+') {
        ctrl |= with == "ctrl";
        shift |= with == "shift";
        name = rest;
    }
    let mut letters = name.chars();
    let key = match name {
        "space" => Key::Space,
        "enter" => Key::Enter,
        "escape" => Key::Escape,
        "left" => Key::Left,
        "right" => Key::Right,
        "up" => Key::Up,
        "down" => Key::Down,
        "home" => Key::Walk(Walk::Home, false),
        "end" => Key::Walk(Walk::End, false),
        "tab" => Key::Tab(false),
        "erase" => Key::Erase(false),
        "delete" => Key::Delete(false),
        _ if ctrl => Key::of_letter(letters.next()?, shift)?,
        _ => return None,
    };
    Some(key.with(ctrl, shift))
}
