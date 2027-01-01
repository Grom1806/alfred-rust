//! Действия над элементом через образцы UI Automation и чтение состояния после них.
//!
//! Каждый образец запрашивается у самого элемента; нет образца — [`UiaFail::Unsupported`], и
//! вызывающий решает, идти ли клавишами. После действия состояние читается заново тем же
//! вызовом: это и есть доказательство.

use ::windows::Win32::UI::Accessibility::{
    ExpandCollapseState_Collapsed, ExpandCollapseState_Expanded,
    ExpandCollapseState_PartiallyExpanded, IUIAutomationElement,
    IUIAutomationExpandCollapsePattern, IUIAutomationRangeValuePattern,
    IUIAutomationScrollItemPattern, IUIAutomationScrollPattern, IUIAutomationSelectionItemPattern,
    IUIAutomationTogglePattern, IUIAutomationValuePattern, ScrollAmount_LargeDecrement,
    ScrollAmount_LargeIncrement, ScrollAmount_NoAmount, ToggleState_Off, ToggleState_On,
    UIA_ExpandCollapsePatternId, UIA_RangeValuePatternId, UIA_ScrollItemPatternId,
    UIA_ScrollPatternId, UIA_ScrollPatternNoScroll, UIA_SelectionItemPatternId,
    UIA_TogglePatternId, UIA_ValuePatternId,
};
use alfred_desktop::{
    ElementState, ExpandState, InvokeOutcome, Patterns, ToggleState, UiActed, UiElement, UiOp,
    UiRole,
};
use alfred_domain::WebScroll;

use super::{Uia, UiaFail, fail, modal_title_len, press, pressed_fail, write_value};

/// Сколько раз повторить `Toggle`, пока не получится нужное: у трёхсостоящих флажков круг из трёх.
const TOGGLE_TRIES: usize = 3;

impl Uia {
    /// Выполнить действие и прочитать состояние элемента сразу после него.
    pub(crate) fn act(&self, hwnd: u64, el: &UiElement, op: &UiOp) -> Result<UiActed, UiaFail> {
        let target = self.locate_known(hwnd, el)?;
        // Остальные действия ввод не забирают или сами его ставят.
        if matches!(
            op,
            UiOp::Invoke | UiOp::Toggle(_) | UiOp::Select | UiOp::Expand(_)
        ) {
            self.mark_input(hwnd);
        }
        let r = crate::owner::own_action(|| match op {
            UiOp::ShowText(words) => super::text::show(&target, words).map(Some),
            _ => do_op(&target, op).map(|()| None),
        });
        // Окно могло перестроиться: снимок и всё построенное до этого устарели.
        self.invalidate();
        let shown = match r.unwrap_or(Err(UiaFail::Refused)) {
            Err(UiaFail::Silent) => {
                return Ok(UiActed {
                    outcome: InvokeOutcome::TimedOut,
                    state: ElementState::default(),
                });
            }
            other => other?,
        };
        if let Some(title_len) = modal_title_len(hwnd) {
            return Ok(UiActed {
                outcome: InvokeOutcome::DialogOpened { title_len },
                state: ElementState::default(),
            });
        }
        let mut state = read_state(&target, el);
        state.selected = shown.or(state.selected);
        Ok(UiActed {
            outcome: InvokeOutcome::Done,
            state,
        })
    }

    /// Прочитать состояние элемента, ничего не меняя.
    pub(crate) fn read(&self, hwnd: u64, el: &UiElement) -> Result<ElementState, UiaFail> {
        let target = self.locate_known(hwnd, el)?;
        Ok(read_state(&target, el))
    }
}

fn do_op(target: &IUIAutomationElement, op: &UiOp) -> Result<(), UiaFail> {
    // SAFETY (для всех вызовов ниже): `target` — живой элемент; образец запрошен у него же по
    // собственному идентификатору, строки и числа живут до конца вызова.
    unsafe {
        match op {
            UiOp::Invoke => press(target),
            UiOp::Toggle(want) => {
                let p = target
                    .GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
                    .map_err(|_| UiaFail::Unsupported)?;
                for _ in 0..TOGGLE_TRIES {
                    let now = p.CurrentToggleState().map_err(|e| fail(&e))?;
                    if want.is_some_and(|w| w == (now == ToggleState_On)) {
                        return Ok(());
                    }
                    p.Toggle().map_err(|e| pressed_fail(&e))?;
                    if want.is_none() {
                        return Ok(());
                    }
                }
                Ok(())
            }
            UiOp::Select => target
                .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                    UIA_SelectionItemPatternId,
                )
                .map_err(|_| UiaFail::Unsupported)?
                .Select()
                .map_err(|e| fail(&e)),
            UiOp::Expand(open) => {
                let p = target
                    .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                        UIA_ExpandCollapsePatternId,
                    )
                    .map_err(|_| UiaFail::Unsupported)?;
                if *open { p.Expand() } else { p.Collapse() }.map_err(|e| fail(&e))
            }
            UiOp::SetValue(text) => write_value(target, text),
            // Идёт своим путём: ответ не «сделано», а «видно ли».
            UiOp::ShowText(_) => Err(UiaFail::Unsupported),
            UiOp::Focus => target.SetFocus().map_err(|e| fail(&e)),
            UiOp::ScrollIntoView => target
                .GetCurrentPatternAs::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId)
                .map_err(|_| UiaFail::Unsupported)?
                .ScrollIntoView()
                .map_err(|e| fail(&e)),
            UiOp::Scroll(dir) => {
                let p = target
                    .GetCurrentPatternAs::<IUIAutomationScrollPattern>(UIA_ScrollPatternId)
                    .map_err(|_| UiaFail::Unsupported)?;
                match dir {
                    WebScroll::Up => p.Scroll(ScrollAmount_NoAmount, ScrollAmount_LargeDecrement),
                    WebScroll::Down => p.Scroll(ScrollAmount_NoAmount, ScrollAmount_LargeIncrement),
                    WebScroll::Top => p.SetScrollPercent(UIA_ScrollPatternNoScroll, 0.0),
                    WebScroll::Bottom => p.SetScrollPercent(UIA_ScrollPatternNoScroll, 100.0),
                }
                .map_err(|e| fail(&e))
            }
        }
    }
}

/// Состояние элемента по тем образцам, что у него есть. Каждое чтение — один вызов к программе,
/// поэтому читаются только образцы из `patterns` (кэш поиска); неизвестные (`ALL`) пробуются все.
fn read_state(el: &IUIAutomationElement, want: &UiElement) -> ElementState {
    let patterns = want.patterns;
    // SAFETY: `el` — живой элемент; образцы запрашиваются у него же.
    unsafe {
        let enabled = el
            .CurrentIsEnabled()
            .is_ok_and(::windows::core::BOOL::as_bool);
        let toggle = patterns
            .contains(Patterns::TOGGLE)
            .then(|| {
                el.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
                    .ok()?
                    .CurrentToggleState()
                    .ok()
            })
            .flatten()
            .map(|s| {
                if s == ToggleState_On {
                    ToggleState::On
                } else if s == ToggleState_Off {
                    ToggleState::Off
                } else {
                    ToggleState::Indeterminate
                }
            });
        let selected = patterns
            .contains(Patterns::SELECT)
            .then(|| {
                el.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                    UIA_SelectionItemPatternId,
                )
                .ok()?
                .CurrentIsSelected()
                .ok()
            })
            .flatten()
            .map(::windows::core::BOOL::as_bool);
        let expanded = patterns
            .contains(Patterns::EXPAND)
            .then(|| {
                el.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                    UIA_ExpandCollapsePatternId,
                )
                .ok()?
                .CurrentExpandCollapseState()
                .ok()
            })
            .flatten()
            .map(|s| {
                if s == ExpandCollapseState_Expanded {
                    ExpandState::Expanded
                } else if s == ExpandCollapseState_Collapsed {
                    ExpandState::Collapsed
                } else if s == ExpandCollapseState_PartiallyExpanded {
                    ExpandState::Partial
                } else {
                    ExpandState::Leaf
                }
            });
        // Пароли не читаем никогда; не смогли узнать, пароль ли это, — считаем паролем.
        let value = (patterns.contains(Patterns::VALUE)
            && el.CurrentIsPassword().is_ok_and(|p| !p.as_bool()))
        .then(|| {
            let p = el
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .ok()?;
            let v = p.CurrentValue().ok()?;
            Some(String::from_utf16_lossy(&v).into_boxed_str())
        })
        .flatten()
        // Ползунок без значения словами отдаёт число.
        .or_else(|| {
            if want.role != UiRole::Number {
                return None;
            }
            let p = el
                .GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId)
                .ok()?;
            p.CurrentValue().ok().map(super::states::number_text)
        });
        let scrolled = patterns
            .contains(Patterns::SCROLL)
            .then(|| scrolled(el))
            .flatten();
        ElementState {
            enabled,
            toggle,
            selected,
            expanded,
            value,
            scrolled,
        }
    }
}

/// Сколько пролистано, как это называет сама программа.
fn scrolled(el: &IUIAutomationElement) -> Option<u32> {
    // SAFETY: `el` — живой элемент; образец запрошен у него же.
    let percent = unsafe {
        let p = el
            .GetCurrentPatternAs::<IUIAutomationScrollPattern>(UIA_ScrollPatternId)
            .ok()?;
        if !p.CurrentVerticallyScrollable().ok()?.as_bool() {
            return None;
        }
        p.CurrentVerticalScrollPercent().ok()?
    };
    // Вне границ программа говорит «не листается».
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "границы проверены"
    )]
    (0.0..=100.0)
        .contains(&percent)
        .then(|| (percent * f64::from(ElementState::BOTTOM) / 100.0).round() as u32)
}
