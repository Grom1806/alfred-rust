//! Кусок текста в поле: прочитать поле целиком и выделить в нём ровно названное место.
//!
//! Сам текст отсюда не меняется: выделенное заменит обычный набор, и у хозяина остаётся «отменить»
//! его программы.

use std::ops::Range;
use std::time::{Duration, Instant};

use ::windows::Win32::System::Variant::{VARIANT, VT_BOOL};
use ::windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationTextPattern, IUIAutomationTextRange,
    IUIAutomationValuePattern, TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start,
    TextUnit_Character, UIA_IsReadOnlyAttributeId, UIA_IsTextPatternAvailablePropertyId,
    UIA_ValuePatternId,
};
use alfred_desktop::{
    CHANGED, DesktopError, FIELD_CHARS, FieldText, READ_ONLY, TOO_LONG, one_break,
};

use super::{Uia, UiaFail, element::runtime_id, fail, text::pattern};
use crate::hands::uia_error;

/// Поле и его образец текста.
type Field = (IUIAutomationElement, IUIAutomationTextPattern);

/// Говорит ли программа сама, что текст меняется. Молчит: считаем, что нет, иначе `Delete` в письме,
/// которое только читают, удалил бы само письмо.
fn editable(el: &IUIAutomationElement, all: &IUIAutomationTextRange) -> bool {
    // SAFETY: элемент и диапазон живы, свойства только читаются.
    unsafe {
        let whole = all.GetAttributeValue(UIA_IsReadOnlyAttributeId).ok();
        // Не да и не нет: программа атрибута не знает или часть текста закрыта, а часть нет.
        let whole = whole.filter(|v| v.vt() == VT_BOOL);
        if let Some(closed) = whole.and_then(|v| bool::try_from(&v).ok()) {
            return !closed;
        }
        el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .and_then(|p| p.CurrentIsReadOnly())
            .is_ok_and(|closed| !closed.as_bool())
    }
}

/// Текст диапазона как есть. `None`: он длиннее [`FIELD_CHARS`].
fn exact(range: &IUIAutomationTextRange) -> Result<Option<String>, UiaFail> {
    // Перевод строки бывает из двух знаков, а знак из двух единиц UTF-16: запас втрое.
    let ask = i32::try_from(FIELD_CHARS * 3).unwrap_or(i32::MAX);
    // SAFETY: диапазон жив, строка переходит нам.
    let raw = unsafe { range.GetText(ask) }.map_err(|e| fail(&e))?;
    if raw.len() >= FIELD_CHARS * 3 {
        return Ok(None);
    }
    let text = one_break(&String::from_utf16_lossy(&raw));
    Ok((text.chars().count() <= FIELD_CHARS).then_some(text))
}

/// Кусок от начала текста ровно в `want`.
///
/// Программы считают знаки по-своему: перевод строки за один или два, смайлик тоже. Поэтому конец
/// двигается на недостающее, пока прочитанное не совпадёт.
fn up_to(all: &IUIAutomationTextRange, want: &str) -> Result<IUIAutomationTextRange, UiaFail> {
    const TRIES: usize = 8;
    let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
    let need = want.chars().count();
    // SAFETY: диапазон жив, копия принадлежит этой функции, текста она не меняет.
    let head = unsafe {
        let head = all.Clone().map_err(|e| fail(&e))?;
        head.MoveEndpointByRange(end, all, start)
            .map_err(|e| fail(&e))?;
        head
    };
    let mut have = 0;
    for _ in 0..TRIES {
        let step = i32::try_from(need).unwrap_or(i32::MAX) - i32::try_from(have).unwrap_or(0);
        if step != 0 {
            // SAFETY: двигается только наша копия.
            unsafe { head.MoveEndpointByUnit(end, TextUnit_Character, step) }
                .map_err(|e| fail(&e))?;
        }
        let text = exact(&head)?.ok_or(UiaFail::Unsupported)?;
        if text == want {
            return Ok(head);
        }
        have = text.chars().count();
        if have == need {
            break;
        }
    }
    Err(UiaFail::Unsupported)
}

/// Дождаться, что выделено ровно `want`: программа меняет выделение чуть позже ответа.
fn comes_selected(p: &IUIAutomationTextPattern, want: &IUIAutomationTextRange) -> bool {
    const WAIT: Duration = Duration::from_millis(400);
    const STEP: Duration = Duration::from_millis(5);
    let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
    // SAFETY: образец и диапазон живы, выделение только читается.
    let same = || unsafe {
        let all = p.GetSelection()?;
        let now = all.GetElement(0)?;
        ::windows::core::Result::Ok(
            all.Length()? == 1
                && now.CompareEndpoints(start, want, start)? == 0
                && now.CompareEndpoints(end, want, end)? == 0,
        )
    };
    let began = Instant::now();
    loop {
        if same().unwrap_or(false) {
            return true;
        }
        if began.elapsed() >= WAIT {
            return false;
        }
        std::thread::sleep(STEP);
    }
}

impl Uia {
    /// Весь текст поля, в котором пишут в этом окне.
    pub(crate) fn field_text(&self, hwnd: u64, pid: u32) -> Result<FieldText, DesktopError> {
        let ((el, _), all) = self.writable(hwnd, pid)?;
        let text = exact(&all).map_err(uia_error)?;
        Ok(FieldText {
            id: runtime_id(&el).ok_or(DesktopError::UiUnsupported)?,
            text: text.ok_or(DesktopError::Refused(TOO_LONG))?.into(),
        })
    }

    /// Выделить в поле кусок и отдать полю ввод.
    pub(crate) fn select_piece(
        &self,
        hwnd: u64,
        pid: u32,
        field: &FieldText,
        cut: Range<usize>,
    ) -> Result<(), DesktopError> {
        let ((el, p), all) = self.writable(hwnd, pid)?;
        let now = exact(&all).map_err(uia_error)?;
        if runtime_id(&el).as_deref() != Some(&*field.id) || now.as_deref() != Some(&*field.text) {
            return Err(DesktopError::Refused(CHANGED));
        }
        let (Some(before), Some(with)) = (field.text.get(..cut.start), field.text.get(..cut.end))
        else {
            return Err(DesktopError::UiUnsupported);
        };
        let piece = up_to(&all, with).map_err(uia_error)?;
        let head = up_to(&all, before).map_err(uia_error)?;
        let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
        // SAFETY: диапазоны и элемент живы; меняются только наше выделение и место ввода.
        unsafe {
            piece
                .MoveEndpointByRange(start, &head, end)
                .and_then(|()| {
                    if el.CurrentHasKeyboardFocus()?.as_bool() {
                        Ok(())
                    } else {
                        el.SetFocus()
                    }
                })
                // Фокус в поле иногда выделяет в нём всё: наше выделение ставится после.
                .and_then(|()| piece.Select())
                .map_err(|e| uia_error(fail(&e)))?;
        }
        if comes_selected(&p, &piece) {
            Ok(())
        } else {
            Err(DesktopError::UiUnsupported)
        }
    }

    /// Поле с фокусом, а если фокус не в изменяемом тексте, то первый документ окна.
    fn writable(
        &self,
        hwnd: u64,
        pid: u32,
    ) -> Result<(Field, IUIAutomationTextRange), DesktopError> {
        let ready = |el: IUIAutomationElement| {
            let p = pattern(&el)?;
            // SAFETY: образец жив, диапазон переходит нам.
            let all = unsafe { p.DocumentRange() }.ok()?;
            Some(((el, p), all))
        };
        let open = |((el, _), all): &(Field, IUIAutomationTextRange)| editable(el, all);
        let focused = match self.focused(None) {
            Ok(el) => Some(el),
            Err(UiaFail::Private) => return Err(uia_error(UiaFail::Private)),
            Err(_) => None,
        };
        let focused = focused
            // SAFETY: только чтение свойства живого элемента.
            .filter(|el| unsafe { el.CurrentProcessId() }.is_ok_and(|p| p.cast_unsigned() == pid));
        if let Some(found) = focused.and_then(ready).filter(open) {
            return Ok(found);
        }
        let has_text = VARIANT::from(true);
        let page = self
            .first_document(hwnd, UIA_IsTextPatternAvailablePropertyId, &has_text)
            .map_err(uia_error)?;
        let found = page.and_then(ready).ok_or(DesktopError::UiUnsupported)?;
        if open(&found) {
            Ok(found)
        } else {
            Err(DesktopError::Refused(READ_ONLY))
        }
    }
}
