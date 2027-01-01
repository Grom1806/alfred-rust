//! Блокнот: лист текста с курсором, набором и сохранением.

use std::ops::Range;

use alfred_domain::WindowRef;

use super::super::{FakeUiHands, UiScript};
use super::{placed, plain};
use crate::{OpenText, UiRole};

/// Номер листа среди элементов окна.
pub(super) const PAPER: [i32; 2] = [1, -2];
const NAME: &str = "Текстовый редактор";
/// Так зовётся лист, которого ещё не сохраняли.
const UNSAVED: &str = "Без имени";

/// Что вышло из клавиши.
pub(super) enum Pressed {
    Done,
    /// Сохранить этот текст под этим именем.
    Save(String, String),
    /// Скопировать.
    Copy(String),
    /// Вставить скопированное.
    Paste,
    /// Новый лист рядом с этим.
    New,
    /// Стол такого не умеет.
    Unknown,
}

/// Лист.
#[derive(Clone)]
pub(super) struct Sheet {
    name: String,
    text: String,
    /// Прежние тексты, для «отменить».
    was: Vec<String>,
    /// Курсор в конце, а иначе в начале.
    at_end: bool,
    /// Выделено всё.
    is_all: bool,
    /// Курсор или выделение посреди листа: сюда ляжет набор.
    piece: Option<Range<usize>>,
    is_dirty: bool,
}

impl Sheet {
    pub(super) fn new(name: &str, text: &str, at_end: bool) -> Self {
        Self {
            name: name.to_owned(),
            text: text.trim_end_matches('\n').to_owned(),
            was: Vec::new(),
            at_end,
            is_all: false,
            piece: None,
            is_dirty: false,
        }
    }

    pub(super) fn blank() -> Self {
        Self::new(UNSAVED, "", true)
    }

    pub(super) fn text(&self) -> &str {
        &self.text
    }

    /// Звёздочку Блокнот ставит, пока лист не сохранён.
    pub(super) fn title(&self) -> String {
        let star = if self.is_dirty { "*" } else { "" };
        format!("{star}{} – Блокнот", self.name)
    }

    pub(super) fn draw(&self, hands: &FakeUiHands, window: WindowRef) {
        let paper = placed(&PAPER, NAME, UiRole::Document, [0, 100, 1000, 1000]);
        hands
            .add(paper, UiScript::Done)
            .set_focused_runtime_id(&PAPER)
            .set_focused_element(NAME, UiRole::Document)
            .set_focused_value(&self.text)
            .set_open_text(
                window,
                OpenText {
                    selected: self.is_all && !self.text.is_empty(),
                    ..plain(&self.text)
                },
            );
    }

    fn change(&mut self, text: String) {
        self.was.push(std::mem::replace(&mut self.text, text));
        self.is_dirty = true;
        self.is_all = false;
        self.piece = None;
    }

    /// Выделить кусок; пустой ставит курсор.
    pub(super) fn select(&mut self, piece: Range<usize>) {
        self.is_all = false;
        self.piece = Some(piece);
    }

    /// Поставить текст вместо выделенного куска.
    fn put(&mut self, piece: Range<usize>, with: &str) {
        let mut text = self.text.clone();
        let end = piece.start + with.len();
        text.replace_range(piece, with);
        self.change(text);
        self.piece = Some(end..end);
    }

    /// Набрать у курсора; выделенное заменяется.
    pub(super) fn write(&mut self, text: &str) {
        let text = text.replace('⇧', "").replace("\r\n", "\n");
        if let Some(piece) = self.piece.take() {
            return self.put(piece, &text);
        }
        let new = if self.is_all {
            text
        } else if self.at_end {
            format!("{}{text}", self.text)
        } else {
            format!("{text}{}", self.text)
        };
        self.at_end |= self.is_all || self.text.is_empty();
        self.change(new);
    }

    /// Записать весь текст заново.
    pub(super) fn set(&mut self, text: &str) {
        self.change(text.to_owned());
    }

    pub(super) fn press(&mut self, key: &str) -> Pressed {
        match key {
            "ctrl+n" => return Pressed::New,
            "ctrl+a" => {
                self.is_all = true;
                self.piece = None;
            }
            "ctrl+end" | "ctrl+home" => {
                self.at_end = key == "ctrl+end";
                self.is_all = false;
                self.piece = None;
            }
            "escape" | "esc" => {}
            "enter" => self.write("\n"),
            "delete" | "backspace"
                if let Some(piece) = self.piece.clone().filter(|p| !p.is_empty()) =>
            {
                self.put(piece, "");
            }
            // Что рядом с курсором посреди листа, стол не считает.
            _ if self.piece.is_some() && !matches!(key, "ctrl+z" | "ctrl+s") => {
                return Pressed::Unknown;
            }
            "delete" | "backspace" if self.is_all => self.change(String::new()),
            "backspace" if self.at_end => {
                let mut text = self.text.clone();
                text.pop();
                self.change(text);
            }
            "delete" if !self.at_end => {
                let text = self.text.chars().skip(1).collect();
                self.change(text);
            }
            "ctrl+z" => {
                if let Some(was) = self.was.pop() {
                    self.text = was;
                    self.is_all = false;
                    self.piece = None;
                }
            }
            // Безымянный лист спросил бы имя отдельным окном, а его здесь нет.
            "ctrl+s" if self.name != UNSAVED => {
                self.is_dirty = false;
                return Pressed::Save(self.name.clone(), self.text.clone());
            }
            "ctrl+c" if self.is_all => return Pressed::Copy(self.text.clone()),
            "ctrl+x" if self.is_all => {
                let text = self.text.clone();
                self.change(String::new());
                return Pressed::Copy(text);
            }
            "ctrl+v" => return Pressed::Paste,
            _ => return Pressed::Unknown,
        }
        Pressed::Done
    }
}
