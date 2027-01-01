//! [`UiHands`] поверх окон с содержимым: каждый вызов уходит своему окну, а нажатое в нём действует.

use std::ops::Range;
use std::time::Duration;

use alfred_domain::WindowRef;

use super::sheet::{PAPER, Pressed, Sheet};
use super::strip::ADDRESS;
use super::{FakeRoom, Inside, State};
use crate::{
    CHANGED, Content, ContentLimits, Desktop, DesktopError, ElementState, FieldText, Focused,
    InputAt, InvokeOutcome, MouseJob, OpenText, Properties, PropertyLimits, UiActed, UiElement,
    UiHands, UiOp, UiQuery, UiRect,
};

/// Что вышло из клавиш в окне.
enum Went {
    /// Окно ответило само.
    Changed,
    /// Клавиши ушли в обычное окно: стол их помнит, но ничего не меняет.
    Kept,
    /// Лист просит сохранить этот текст под этим именем.
    Save(String, String),
}

impl FakeRoom {
    /// Нажать клавиши в окне по одной.
    fn press(&self, window: WindowRef, keys: &str) {
        for key in keys.split_whitespace() {
            let mut state = self.lock();
            let at = self.room(&mut state, window);
            self.settle(&mut state);
            let went = press_one(&mut state, at, key);
            let is_empty = matches!(&state.rooms[at].inside, Inside::Strip(s) if s.is_empty());
            if is_empty {
                // С последней вкладкой закрывается и окно.
                let _ = self.desk.close(window);
                return;
            }
            if !matches!(went, Went::Kept) {
                self.draw(&mut state, at);
            }
            let saves = state.saves.clone();
            // Сохранение пишет настоящий файл: чужой код под замком стола не зовётся.
            drop(state);
            if let (Went::Save(name, text), Some(saves)) = (went, saves) {
                saves(&name, &text);
            }
        }
    }

    /// Записать в элемент весь текст заново. `false`: это не лист и не адресная строка.
    fn put_text(&self, window: WindowRef, el: &UiElement, text: &str) -> bool {
        let mut state = self.lock();
        let at = self.room(&mut state, window);
        self.settle(&mut state);
        match &mut state.rooms[at].inside {
            Inside::Sheet(sheet) if *el.runtime_id == PAPER => sheet.set(text),
            Inside::Strip(strip) if *el.runtime_id == ADDRESS => strip.focus_address(text),
            _ => return false,
        }
        self.draw(&mut state, at);
        true
    }

    fn refuse(&self, what: &str) -> DesktopError {
        self.cannot(what);
        DesktopError::UiUnsupported
    }
}

fn press_one(state: &mut State, at: usize, key: &str) -> Went {
    let pressed = match &mut state.rooms[at].inside {
        Inside::Sheet(sheet) => sheet.press(key),
        Inside::Strip(strip) => {
            if !strip.press(key) {
                state.lack(format!("клавиши {key} в браузере"));
            }
            return Went::Changed;
        }
        Inside::Plain | Inside::Text(_) | Inside::Rows(_) => {
            // Сохранение и отмена содержимого окна не меняют, показывать нечего.
            if matches!(key, "ctrl+s" | "escape" | "esc") {
                return Went::Kept;
            }
            state.lack(format!("показать, что вышло из клавиш {key} в этом окне"));
            return Went::Kept;
        }
    };
    match pressed {
        Pressed::Done => {}
        Pressed::Save(name, text) => return Went::Save(name, text),
        Pressed::Copy(text) => state.clip = Some(text),
        Pressed::Paste => match (state.clip.clone(), &mut state.rooms[at].inside) {
            (Some(text), Inside::Sheet(sheet)) => sheet.write(&text),
            _ => state.lack("вставить то, что скопировано не здесь".to_owned()),
        },
        Pressed::New => {
            let room = &mut state.rooms[at];
            if let Inside::Sheet(sheet) = &mut room.inside {
                room.behind.push(std::mem::replace(sheet, Sheet::blank()));
            }
        }
        Pressed::Unknown => state.lack(format!("клавиши {key} в Блокноте")),
    }
    Went::Changed
}

impl UiHands for FakeRoom {
    fn find(&self, window: WindowRef, query: &UiQuery) -> Result<Vec<UiElement>, DesktopError> {
        self.seen(window).find(window, query)
    }

    fn inside(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<Vec<UiElement>, DesktopError> {
        self.seen(window).inside(window, el, deadline)
    }

    fn outside_documents(&self, window: WindowRef) -> Result<Vec<UiElement>, DesktopError> {
        self.seen(window).outside_documents(window)
    }

    fn in_view(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<Vec<UiElement>, DesktopError> {
        self.seen(window).in_view(window, el, deadline)
    }

    fn invoke(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<InvokeOutcome, DesktopError> {
        let outcome = self.seen(window).invoke(window, el, deadline)?;
        self.with_strip(window, |strip| strip.click(&el.runtime_id));
        Ok(outcome)
    }

    fn partial(&self, _window: WindowRef) -> bool {
        false
    }

    fn set_text(
        &self,
        window: WindowRef,
        el: &UiElement,
        text: &str,
        deadline: Duration,
    ) -> Result<InvokeOutcome, DesktopError> {
        let outcome = self.seen(window).set_text(window, el, text, deadline)?;
        self.put_text(window, el, text);
        Ok(outcome)
    }

    fn focused_value(&self) -> Result<Option<Box<str>>, DesktopError> {
        self.front().map_or(Ok(None), |h| h.focused_value())
    }

    fn focused_is_password(&self) -> Result<bool, DesktopError> {
        Ok(false)
    }

    fn dialog_in_focus(&self) -> Result<Option<Vec<Focused>>, DesktopError> {
        self.front().map_or(Ok(None), |h| h.dialog_in_focus())
    }

    fn focused_element(&self) -> Result<Option<Focused>, DesktopError> {
        self.front().map_or(Ok(None), |h| h.focused_element())
    }

    fn focused_is_cell(&self) -> Result<bool, DesktopError> {
        self.front().map_or(Ok(false), |h| h.focused_is_cell())
    }

    fn focused_runtime_id(&self) -> Result<Option<Box<[i32]>>, DesktopError> {
        self.front().map_or(Ok(None), |h| h.focused_runtime_id())
    }

    fn input_at(&self) -> Result<InputAt, DesktopError> {
        self.front().map_or(Ok(InputAt::Place), |h| h.input_at())
    }

    fn input_back(&self, window: WindowRef) -> Result<bool, DesktopError> {
        self.seen(window).input_back(window)
    }

    fn click_field(
        &self,
        window: WindowRef,
        el: &UiElement,
        _stop: &dyn Fn() -> bool,
    ) -> Result<(), DesktopError> {
        let is_address = || {
            *el.runtime_id == ADDRESS && self.with_strip(window, |s| s.focus_address("")).is_some()
        };
        if *el.runtime_id == PAPER || is_address() {
            return Ok(());
        }
        Err(self.refuse("щёлкнуть мышью"))
    }

    fn input_focused_within(&self, area: UiRect) -> bool {
        self.front().is_some_and(|h| h.input_focused_within(area))
    }

    fn can_send_keys(&self, _chord: &str) -> bool {
        true
    }

    fn send_keys(&self, window: WindowRef, chord: &str) -> Result<(), DesktopError> {
        // Клавиши идут в окно впереди: чужому они не достались бы и на настоящем столе.
        if self.desk.foreground()? != Some(window) {
            return Err(DesktopError::Refused("окно не впереди"));
        }
        self.seen(window).send_keys(window, chord)?;
        self.press(window, chord);
        Ok(())
    }

    fn can_send_sequence(&self, _sequence: &str) -> bool {
        true
    }

    fn send_sequence(&self, window: WindowRef, sequence: &str) -> Result<(), DesktopError> {
        self.send_keys(window, sequence)
    }

    fn act(
        &self,
        window: WindowRef,
        el: &UiElement,
        op: &UiOp,
        deadline: Duration,
    ) -> Result<UiActed, DesktopError> {
        let acted = self.seen(window).act(window, el, op, deadline)?;
        match op {
            UiOp::SetValue(text) => {
                self.put_text(window, el, text);
            }
            UiOp::Focus if *el.runtime_id == ADDRESS => {
                self.with_strip(window, |strip| strip.focus_address(""));
            }
            UiOp::Invoke | UiOp::Select => {
                self.with_strip(window, |strip| strip.click(&el.runtime_id));
            }
            _ => {}
        }
        Ok(acted)
    }

    fn read(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<ElementState, DesktopError> {
        self.seen(window).read(window, el, deadline)
    }

    fn states(
        &self,
        window: WindowRef,
        all: &[UiElement],
        budget: Duration,
    ) -> Vec<Option<ElementState>> {
        self.seen(window).states(window, all, budget)
    }

    fn find_by_id(
        &self,
        window: WindowRef,
        automation_id: &str,
    ) -> Result<Option<UiElement>, DesktopError> {
        self.seen(window).find_by_id(window, automation_id)
    }

    fn content(
        &self,
        window: WindowRef,
        limits: ContentLimits,
        deadline: Duration,
    ) -> Result<Content, DesktopError> {
        self.seen(window).content(window, limits, deadline)
    }

    fn open_text(
        &self,
        window: WindowRef,
        document: Option<&UiElement>,
        max_chars: usize,
        deadline: Duration,
    ) -> Result<Option<OpenText>, DesktopError> {
        self.seen(window)
            .open_text(window, document, max_chars, deadline)
    }

    fn field_text(&self, window: WindowRef, deadline: Duration) -> Result<FieldText, DesktopError> {
        if let Some(text) = self.sheet_text(window) {
            return Ok(FieldText {
                id: PAPER.into(),
                text: text.into(),
            });
        }
        self.seen(window).field_text(window, deadline)
    }

    fn select_piece(
        &self,
        window: WindowRef,
        field: &FieldText,
        cut: Range<usize>,
        deadline: Duration,
    ) -> Result<(), DesktopError> {
        let Some(text) = self.sheet_text(window) else {
            return self.seen(window).select_piece(window, field, cut, deadline);
        };
        if *text != *field.text {
            return Err(DesktopError::Refused(CHANGED));
        }
        let mut state = self.lock();
        let at = self.room(&mut state, window);
        if let Inside::Sheet(sheet) = &mut state.rooms[at].inside {
            sheet.select(cut);
        }
        Ok(())
    }

    fn selected_text(
        &self,
        window: WindowRef,
        document: &UiElement,
        max_chars: usize,
        deadline: Duration,
    ) -> Result<Option<OpenText>, DesktopError> {
        self.seen(window)
            .selected_text(window, document, max_chars, deadline)
    }

    fn properties(
        &self,
        window: WindowRef,
        limits: PropertyLimits,
        deadline: Duration,
    ) -> Result<Properties, DesktopError> {
        self.seen(window).properties(window, limits, deadline)
    }

    fn tap(&self, _window: WindowRef, _point: (i32, i32)) -> Result<(), DesktopError> {
        Err(self.refuse("нажать точку окна"))
    }

    fn drag(
        &self,
        _window: WindowRef,
        _path: &[(i32, i32)],
        _stop: &dyn Fn() -> bool,
    ) -> Result<(), DesktopError> {
        Err(self.refuse("провести мышью"))
    }

    fn mouse(
        &self,
        _window: WindowRef,
        _job: &MouseJob<'_>,
        _stop: &dyn Fn() -> bool,
    ) -> Result<(), DesktopError> {
        Err(self.refuse("работать мышью"))
    }

    fn turn_events(&self, _on: bool) {}
}
