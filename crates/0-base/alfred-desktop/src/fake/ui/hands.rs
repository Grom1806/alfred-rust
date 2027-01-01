//! [`UiHands`] для поддельных рук.

use super::{FakeUiHands, UiState};
use crate::fake::field::NewSheet;
use crate::{
    DesktopError, ElementState, ExpandState, FieldText, InvokeOutcome, OpenText, Patterns,
    ToggleState, UiActed, UiElement, UiHands, UiOp, UiQuery,
};
use alfred_domain::{WebScroll, WindowRef};
use std::ops::Range;
use std::time::Duration;

/// Открыта одна вкладка: остальные выбранные вкладки больше не открыты.
fn only_tab(s: &mut UiState, id: &[i32]) {
    let tabs: Vec<Box<[i32]>> = s
        .elements
        .iter()
        .filter(|(e, _)| e.role == crate::UiRole::Tab)
        .map(|(e, _)| e.runtime_id.clone())
        .collect();
    s.props.retain(|(p, _)| **p == *id || !tabs.contains(p));
    if !s.props.iter().any(|(p, _)| **p == *id) {
        let state = ElementState {
            enabled: true,
            selected: Some(true),
            ..ElementState::default()
        };
        s.props.push((id.into(), state));
    }
}

/// `Ctrl+N` и ответ на вопрос, который программа из-за него задала.
fn sheet_key(s: &mut UiState, chord: &str) {
    let (new, asks) = (s.new_sheet, s.new_sheet == NewSheet::Asks);
    if chord == "escape" && asks {
        s.dialog = None;
        return;
    }
    let Some(field) = s.field.as_mut().filter(|_| chord == "ctrl+n") else {
        return;
    };
    match new {
        NewSheet::Here => field.fresh(false),
        NewSheet::Window => field.fresh(true),
        NewSheet::Asks => {
            let role = crate::UiRole::Button;
            let name = "Не сохранять".into();
            s.dialog = Some(vec![crate::Focused { name, role }]);
        }
        NewSheet::Nothing => {}
    }
}

/// Лист в десять экранов.
fn scrolled(at: u32, dir: WebScroll) -> u32 {
    const SCREEN: u32 = ElementState::BOTTOM / 10;
    match dir {
        WebScroll::Up => at.saturating_sub(SCREEN),
        WebScroll::Down => (at + SCREEN).min(ElementState::BOTTOM),
        WebScroll::Top => 0,
        WebScroll::Bottom => ElementState::BOTTOM,
    }
}

impl UiHands for FakeUiHands {
    fn tap(&self, _window: WindowRef, point: (i32, i32)) -> Result<(), DesktopError> {
        let mut s = self.lock();
        let tapped = s.tapped.as_mut().ok_or(DesktopError::UiUnsupported)?;
        tapped.push(point);
        Ok(())
    }

    fn partial(&self, _window: WindowRef) -> bool {
        false
    }

    fn drag(
        &self,
        _window: WindowRef,
        path: &[(i32, i32)],
        _stop: &dyn Fn() -> bool,
    ) -> Result<(), DesktopError> {
        let mut s = self.lock();
        let dragged = s.dragged.as_mut().ok_or(DesktopError::UiUnsupported)?;
        dragged.extend_from_slice(path);
        Ok(())
    }

    fn mouse(
        &self,
        _window: WindowRef,
        job: &crate::MouseJob<'_>,
        _stop: &dyn Fn() -> bool,
    ) -> Result<(), DesktopError> {
        let mut s = self.lock();
        let dragged = s.dragged.as_mut().ok_or(DesktopError::UiUnsupported)?;
        dragged.extend_from_slice(job.path);
        s.moused.push((job.act, job.held, job.path.to_vec()));
        s.halted
            .take()
            .map_or(Ok(()), |why| Err(DesktopError::Broken(why)))
    }

    fn click_field(
        &self,
        window: WindowRef,
        el: &UiElement,
        stop: &dyn Fn() -> bool,
    ) -> Result<(), DesktopError> {
        let r = el.rect.ok_or(DesktopError::UiUnsupported)?;
        let middle = (
            i32::midpoint(r.left, r.right),
            i32::midpoint(r.top, r.bottom),
        );
        self.drag(window, &[middle], stop)
    }

    fn input_at(&self) -> Result<crate::InputAt, DesktopError> {
        Ok(self.lock().input)
    }

    fn input_back(&self, _window: WindowRef) -> Result<bool, DesktopError> {
        let mut s = self.lock();
        if s.gives_back {
            s.input = crate::InputAt::Place;
        }
        Ok(s.gives_back)
    }

    fn input_focused_within(&self, area: crate::UiRect) -> bool {
        let s = self.lock();
        let last = s.dragged.as_ref().and_then(|d| d.last());
        last.is_some_and(|&(x, y)| {
            (area.left..area.right).contains(&x) && (area.top..area.bottom).contains(&y)
        })
    }

    fn inside(
        &self,
        _window: WindowRef,
        el: &UiElement,
        _deadline: Duration,
    ) -> Result<Vec<UiElement>, DesktopError> {
        let mut s = self.lock();
        s.inside_calls += 1;
        s.within(el)
    }

    fn outside_documents(&self, _window: WindowRef) -> Result<Vec<UiElement>, DesktopError> {
        let mut s = self.lock();
        if let Some(why) = s.refuses {
            return Err(DesktopError::Refused(why));
        }
        if s.deaf() {
            return Err(DesktopError::UiUnsupported);
        }
        s.outside_calls += 1;
        s.looked();
        Ok((0..s.elements.len())
            .filter(|&i| !s.in_document(i))
            .map(|i| s.elements[i].0.clone())
            .collect())
    }

    fn in_view(
        &self,
        _window: WindowRef,
        el: &UiElement,
        _deadline: Duration,
    ) -> Result<Vec<UiElement>, DesktopError> {
        let s = self.lock();
        let mut seen = s.within(el)?;
        let typed = |e: &&UiElement| {
            matches!(e.role, crate::UiRole::Edit | crate::UiRole::ComboBox)
                && s.below.contains(&e.runtime_id)
        };
        seen.extend(s.elements.iter().map(|(e, _)| e).filter(typed).cloned());
        Ok(seen)
    }

    fn open_text(
        &self,
        window: WindowRef,
        document: Option<&UiElement>,
        max_chars: usize,
        _deadline: Duration,
    ) -> Result<Option<OpenText>, DesktopError> {
        let mut s = self.lock();
        s.open_calls += 1;
        s.open_from = document.map(|d| d.runtime_id.clone());
        let (until, chars) = s.half_open;
        let max_chars = if s.open_calls <= until {
            max_chars.min(chars)
        } else {
            max_chars
        };
        Ok(s.opened
            .as_ref()
            .filter(|(w, _)| *w == window)
            .map(|(_, t)| OpenText {
                text: t.text.chars().take(max_chars).collect::<String>().into(),
                selected: t.selected,
                cut: t.cut || t.text.chars().count() > max_chars,
            }))
    }

    fn field_text(
        &self,
        window: WindowRef,
        _deadline: Duration,
    ) -> Result<FieldText, DesktopError> {
        let mut s = self.lock();
        let field = s.field.as_mut().ok_or(DesktopError::UiUnsupported)?;
        field.read(window)
    }

    fn select_piece(
        &self,
        window: WindowRef,
        field: &FieldText,
        cut: Range<usize>,
        _deadline: Duration,
    ) -> Result<(), DesktopError> {
        let mut s = self.lock();
        let ours = s.field.as_mut().ok_or(DesktopError::UiUnsupported)?;
        ours.select(window, field, cut)
    }

    fn selected_text(
        &self,
        window: WindowRef,
        document: &UiElement,
        max_chars: usize,
        deadline: Duration,
    ) -> Result<Option<OpenText>, DesktopError> {
        let found = self.open_text(window, Some(document), max_chars, deadline)?;
        Ok(found.filter(|t| t.selected))
    }

    fn properties(
        &self,
        _window: WindowRef,
        limits: crate::PropertyLimits,
        _deadline: Duration,
    ) -> Result<crate::Properties, DesktopError> {
        let mut p = self
            .lock()
            .properties
            .clone()
            .ok_or(DesktopError::UiUnsupported)?;
        if p.items.len() > limits.max_fields {
            p.items.truncate(limits.max_fields);
            p.cut = Some(crate::ContentCut::Count);
        }
        Ok(p)
    }

    fn content(
        &self,
        _window: WindowRef,
        limits: crate::ContentLimits,
        _deadline: Duration,
    ) -> Result<crate::Content, DesktopError> {
        let mut g = self.lock();
        g.content_calls += 1;
        let mut c = g.content.clone().ok_or(DesktopError::UiUnsupported)?;
        if c.items.len() > limits.max_items {
            c.items.truncate(limits.max_items);
            c.cut = Some(crate::ContentCut::Count);
        }
        Ok(c)
    }

    fn find(&self, _window: WindowRef, query: &UiQuery) -> Result<Vec<UiElement>, DesktopError> {
        let mut scratch = String::new();
        let mut guard = self.lock();
        if let Some(why) = guard.refuses {
            return Err(DesktopError::Refused(why));
        }
        guard.find_calls += 1;
        guard.looked();
        let hidden = guard.wide_without_patterns && query.name.is_empty();
        Ok(guard
            .elements
            .iter()
            .filter(|(e, _)| query.matches(&e.name, e.role, &mut scratch))
            .map(|(e, _)| {
                let mut e = e.clone();
                if hidden {
                    e.patterns = Patterns::ALL;
                }
                e
            })
            .collect())
    }

    fn invoke(
        &self,
        _window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<InvokeOutcome, DesktopError> {
        // Как настоящие руки: без образцов нажатия, переключения и выбора нажимать нечем.
        if !el.patterns.intersects(
            Patterns::INVOKE
                .with(Patterns::TOGGLE)
                .with(Patterns::SELECT),
        ) {
            return Err(DesktopError::UiUnsupported);
        }
        self.run_script(el, deadline, |s| {
            s.invoked.push(el.runtime_id.clone());
            if let Some((_, at)) = s.thief.as_ref().filter(|(name, _)| *name == el.name) {
                s.input = *at;
            }
        })
    }

    fn set_text(
        &self,
        _window: WindowRef,
        el: &UiElement,
        text: &str,
        deadline: Duration,
    ) -> Result<InvokeOutcome, DesktopError> {
        self.run_script(el, deadline, |s| {
            s.texts.push((el.runtime_id.clone(), text.into()));
        })
    }

    fn focused_value(&self) -> Result<Option<Box<str>>, DesktopError> {
        Ok(self.lock().focused.clone())
    }

    fn focused_element(&self) -> Result<Option<crate::Focused>, DesktopError> {
        Ok(self.lock().focused_el.clone())
    }

    fn dialog_in_focus(&self) -> Result<Option<Vec<crate::Focused>>, DesktopError> {
        Ok(self.lock().dialog.clone())
    }

    fn focused_is_password(&self) -> Result<bool, DesktopError> {
        Ok(self.lock().focused_password)
    }

    fn focused_is_cell(&self) -> Result<bool, DesktopError> {
        let s = self.lock();
        let entered = s.keys.iter().filter(|k| k.contains("enter")).count();
        let open = s.edits_in.is_some_and(|d| d.typed().len() > entered);
        Ok(s.focused_cell && !open)
    }

    fn focused_runtime_id(&self) -> Result<Option<Box<[i32]>>, DesktopError> {
        Ok(self.lock().focused_rid.clone())
    }

    fn act(
        &self,
        _window: WindowRef,
        el: &UiElement,
        op: &UiOp,
        deadline: Duration,
    ) -> Result<UiActed, DesktopError> {
        if !el.patterns.contains(op.needs()) {
            return Err(DesktopError::UiUnsupported);
        }
        if matches!(op, UiOp::Focus) && self.lock().click_only {
            return Err(DesktopError::UiUnsupported);
        }
        if matches!(op, UiOp::SetValue(_)) && self.lock().keyboard_only {
            return Err(DesktopError::ValueRefused);
        }
        if matches!(op, UiOp::ShowText(_)) && self.lock().opened.is_none() {
            return Err(DesktopError::UiUnsupported);
        }
        let outcome = self.run_script(el, deadline, |s| {
            s.ops.push((el.runtime_id.clone(), op.clone()));
            if s.ignore_ops {
                return;
            }
            let idx = s.props.iter().position(|(id, _)| *id == el.runtime_id);
            let idx = idx.unwrap_or_else(|| {
                s.props.push((
                    el.runtime_id.clone(),
                    ElementState {
                        enabled: el.enabled,
                        ..ElementState::default()
                    },
                ));
                s.props.len() - 1
            });
            let st = &mut s.props[idx].1;
            match op {
                UiOp::Toggle(want) => {
                    let now = st.toggle.is_some_and(ToggleState::is_on);
                    let next = want.unwrap_or(!now);
                    st.toggle = Some(if next {
                        ToggleState::On
                    } else {
                        ToggleState::Off
                    });
                }
                UiOp::Select => {
                    st.selected = Some(true);
                    if el.role == crate::UiRole::Tab {
                        only_tab(s, &el.runtime_id);
                    }
                }
                UiOp::Expand(open) => {
                    st.expanded = Some(if *open {
                        ExpandState::Expanded
                    } else {
                        ExpandState::Collapsed
                    });
                    let parent = el.runtime_id.clone();
                    if *open {
                        let shown: Vec<_> = s
                            .hidden
                            .iter()
                            .filter(|(p, _, _)| *p == parent)
                            .map(|(_, e, sc)| (e.clone(), *sc))
                            .collect();
                        s.elements.extend(shown);
                    } else {
                        let gone: Vec<_> = s
                            .hidden
                            .iter()
                            .filter(|(p, _, _)| *p == parent)
                            .map(|(_, e, _)| e.runtime_id.clone())
                            .collect();
                        s.elements.retain(|(e, _)| !gone.contains(&e.runtime_id));
                    }
                }
                UiOp::SetValue(text) => st.value = Some(text.clone()),
                UiOp::Scroll(dir) => st.scrolled = st.scrolled.map(|at| scrolled(at, *dir)),
                UiOp::ShowText(words) => {
                    let text = s.opened.as_ref().map(|(_, t)| t.text.to_lowercase());
                    st.selected = text.map(|t| t.contains(&words.to_lowercase()));
                }
                UiOp::Focus if s.types.is_some() => {
                    s.settle();
                    s.focused_rid = Some(el.runtime_id.clone());
                    s.types = s.types.map(|(desk, _)| (desk, desk.typed().len()));
                }
                UiOp::Invoke | UiOp::Focus | UiOp::ScrollIntoView => {}
            }
        })?;
        let state = self.state_of(&el.runtime_id).unwrap_or_default();
        Ok(UiActed { outcome, state })
    }

    fn states(
        &self,
        _window: WindowRef,
        all: &[UiElement],
        _budget: Duration,
    ) -> Vec<Option<ElementState>> {
        all.iter().map(|e| self.state_of(&e.runtime_id)).collect()
    }

    fn read(
        &self,
        _window: WindowRef,
        el: &UiElement,
        _deadline: Duration,
    ) -> Result<ElementState, DesktopError> {
        let mut s = self.lock();
        s.settle();
        if !s
            .elements
            .iter()
            .any(|(e, _)| e.runtime_id == el.runtime_id)
        {
            return Err(DesktopError::ElementGone);
        }
        Ok(s.props
            .iter()
            .find(|(id, _)| *id == el.runtime_id)
            .map_or_else(
                || ElementState {
                    enabled: el.enabled,
                    ..ElementState::default()
                },
                |(_, st)| st.clone(),
            ))
    }

    fn find_by_id(
        &self,
        _window: WindowRef,
        automation_id: &str,
    ) -> Result<Option<UiElement>, DesktopError> {
        let mut s = self.lock();
        s.id_calls += 1;
        Ok(s.elements
            .iter()
            .find(|(e, _)| !e.automation_id.is_empty() && *e.automation_id == *automation_id)
            .map(|(e, _)| e.clone()))
    }

    fn turn_events(&self, on: bool) {
        self.lock().turn_log.push(on);
    }

    fn can_send_keys(&self, _chord: &str) -> bool {
        self.lock().keys_on
    }

    fn send_keys(&self, _window: WindowRef, chord: &str) -> Result<(), DesktopError> {
        let mut s = self.lock();
        if !s.keys_on {
            return Err(DesktopError::UiUnsupported);
        }
        s.keys.push(chord.into());
        if chord == "delete"
            && let Some(field) = s.field.as_mut()
        {
            field.delete();
        }
        if chord == "escape" {
            s.input = crate::InputAt::Place;
        }
        if s.field.is_some() && matches!(chord, "ctrl+n" | "escape") {
            sheet_key(&mut s, chord);
        }
        if s.focused_cell
            && let Some(cell) = s.focused_el.as_mut()
        {
            for key in chord.split_whitespace() {
                cell.name = walked(&cell.name, key);
            }
        }
        if let Some((el, script)) = s.by_key.pop() {
            let id = el.runtime_id.clone();
            // Открывшаяся строка поиска забирает курсор.
            if el.role == crate::UiRole::Edit {
                s.focused_rid = Some(id.clone());
                s.focused_el = Some(crate::Focused {
                    name: el.name.clone(),
                    role: el.role,
                });
            }
            s.elements.push((el, script));
            only_tab(&mut s, &id);
        }
        Ok(())
    }

    fn can_send_sequence(&self, _sequence: &str) -> bool {
        self.lock().keys_on
    }

    fn send_sequence(&self, window: WindowRef, sequence: &str) -> Result<(), DesktopError> {
        self.send_keys(window, sequence)
    }
}

/// Клетка после клавиши: столбец в подделке одна буква, `Enter` уводит вниз.
fn walked(cell: &str, key: &str) -> Box<str> {
    let (Some(col), Some(row)) = (
        cell.bytes().next().filter(u8::is_ascii_uppercase),
        cell.get(1..).and_then(|r| r.parse::<u32>().ok()),
    ) else {
        return cell.into();
    };
    let (col, row) = match key {
        "up" => (col, row - 1),
        "down" | "enter" => (col, row + 1),
        "left" => (col - 1, row),
        "right" | "tab" => (col + 1, row),
        "ctrl+home" => (b'A', 1),
        _ => (col, row),
    };
    format!("{}{row}", char::from(col)).into()
}
