//! Поле, которое меняют по кусочкам: набор на столе ложится в выделенное.

use std::ops::Range;

use alfred_domain::WindowRef;

use super::FakeDesktop;
use crate::{CHANGED, Desktop, DesktopError, FieldText, TOO_LONG, one_break};

#[derive(Debug)]
pub(super) struct FakeField {
    desk: FakeDesktop,
    window: WindowRef,
    text: String,
    cut: Range<usize>,
    /// Сколько на столе уже набрано: остальное ляжет в `cut`.
    taken: usize,
    /// Прежние листы, оставленные `Ctrl+N`.
    behind: Vec<String>,
    /// Текст, который программа вернёт на лист после стольких чтений.
    comes: Option<(usize, String)>,
    /// Прежний текст длиннее, чем читается целиком. Чистого листа это уже не касается.
    long: bool,
}

/// Что программа делает по `Ctrl+N`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NewSheet {
    /// Даёт чистый лист в том же окне.
    #[default]
    Here,
    /// Даёт чистый лист в своём новом окне.
    Window,
    /// Сперва спрашивает, сохранить ли прежний.
    Asks,
    /// Ничего.
    Nothing,
}

impl FakeField {
    pub(super) fn new(desk: FakeDesktop, window: WindowRef, text: &str) -> Self {
        let taken = desk.typed().len();
        Self {
            desk,
            window,
            text: text.to_owned(),
            cut: text.len()..text.len(),
            taken,
            behind: Vec::new(),
            comes: None,
            long: false,
        }
    }

    /// Чистый лист, может быть в новом окне той же программы: прежний остаётся позади.
    pub(super) fn fresh(&mut self, own_window: bool) {
        self.settle();
        self.behind.push(std::mem::take(&mut self.text));
        self.long = false;
        self.cut = 0..0;
        if own_window && let Ok(was) = self.desk.observe(self.window) {
            self.window = self.desk.add_sibling(self.window, was.app);
            self.desk.set_foreground(self.window);
        }
    }

    pub(super) fn behind(&self) -> Vec<String> {
        self.behind.clone()
    }

    pub(super) fn comes_after(&mut self, reads: usize, text: &str) {
        self.comes = Some((reads, text.to_owned()));
    }

    pub(super) const fn too_long(&mut self) {
        self.long = true;
    }

    pub(super) fn rewrite(&mut self, text: &str) {
        self.settle();
        text.clone_into(&mut self.text);
        self.cut = text.len()..text.len();
    }

    fn put(&mut self, text: &str) {
        self.text.replace_range(self.cut.clone(), text);
        let end = self.cut.start + text.len();
        self.cut = end..end;
    }

    fn settle(&mut self) {
        let typed = self.desk.typed();
        for text in typed.get(self.taken..).unwrap_or_default() {
            self.put(&one_break(text).replace('⇧', ""));
        }
        self.taken = typed.len();
    }

    pub(super) fn delete(&mut self) {
        self.settle();
        self.put("");
    }

    pub(super) fn read(&mut self, window: WindowRef) -> Result<FieldText, DesktopError> {
        self.settle();
        if window != self.window {
            return Err(DesktopError::UiUnsupported);
        }
        if self.long {
            return Err(DesktopError::Refused(TOO_LONG));
        }
        match self.comes.take() {
            Some((0, text)) => self.rewrite(&text),
            Some((reads, text)) => self.comes = Some((reads - 1, text)),
            None => {}
        }
        Ok(FieldText {
            id: [77].into(),
            text: self.text.as_str().into(),
        })
    }

    pub(super) fn select(
        &mut self,
        window: WindowRef,
        field: &FieldText,
        cut: Range<usize>,
    ) -> Result<(), DesktopError> {
        if self.read(window)? != *field {
            return Err(DesktopError::Refused(CHANGED));
        }
        self.cut = cut;
        Ok(())
    }
}
