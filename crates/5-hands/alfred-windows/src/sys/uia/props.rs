//! Поля окна для свойств выделенного объекта: поля ввода, списки, счётчики и надписи.
//!
//! Только чтение. Сначала одним запросом берутся вид, имя и рамка; значение спрашивается
//! отдельно и лишь у полей, которые не являются паролем и видны на экране.

use std::time::{Duration, Instant};

use ::windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationRangeValuePattern, IUIAutomationValuePattern,
    TreeScope_Subtree, UIA_BoundingRectanglePropertyId, UIA_ComboBoxControlTypeId,
    UIA_ControlTypePropertyId, UIA_EditControlTypeId, UIA_IsOffscreenPropertyId,
    UIA_IsPasswordPropertyId, UIA_NamePropertyId, UIA_RangeValuePatternId,
    UIA_SpinnerControlTypeId, UIA_TextControlTypeId, UIA_ValuePatternId,
};
use alfred_desktop::{
    ContentCut, Properties, PropertyLimits, RawField, UiRect, clip_name, pair_properties,
};

use super::{CLOCK_EVERY, Uia, UiaFail, cached_flag, to_hwnd};

/// Больше надписей для подбора подписей не держим.
const MAX_TEXTS: usize = 400;

/// Имя надписи, которую программа сама связала с полем.
fn labeled_by(el: &IUIAutomationElement) -> Option<Box<str>> {
    // SAFETY: чтение связи и имени живых элементов.
    let name = unsafe { el.CurrentLabeledBy().and_then(|label| label.CurrentName()) }.ok()?;
    Some(clip_name(&String::from_utf16_lossy(&name)))
}

/// Значение поля: текстом, а у чистого счётчика — числом.
fn value_of(el: &IUIAutomationElement) -> Option<String> {
    // SAFETY: образцы запрашиваются у самого живого элемента; чтение ничего не меняет.
    unsafe {
        if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            && let Ok(v) = p.CurrentValue()
        {
            return Some(String::from_utf16_lossy(&v));
        }
        el.GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId)
            .and_then(|p| p.CurrentValue())
            .ok()
            .map(|v| v.to_string())
    }
}

impl Uia {
    /// Прочитать свойства окна `hwnd`: не больше `limits.max_fields` полей и не дольше
    /// `deadline`.
    pub(crate) fn properties(
        &self,
        hwnd: u64,
        limits: PropertyLimits,
        deadline: Duration,
    ) -> Result<Properties, UiaFail> {
        const EDIT: i32 = UIA_EditControlTypeId.0;
        const COMBO: i32 = UIA_ComboBoxControlTypeId.0;
        const SPINNER: i32 = UIA_SpinnerControlTypeId.0;
        const TEXT: i32 = UIA_TextControlTypeId.0;

        let started = Instant::now();
        // SAFETY: `automation` жив; запрос кэша и условие — новые объекты этого вызова, HWND —
        // число для системы (мёртвый даёт ошибку). Массив и элементы живут в этой функции.
        let all = self.guarded(hwnd, || unsafe {
            let cache = self
                .automation
                .CreateCacheRequest()
                .map_err(|_| UiaFail::Unavailable)?;
            for id in [
                UIA_NamePropertyId,
                UIA_ControlTypePropertyId,
                UIA_BoundingRectanglePropertyId,
                UIA_IsOffscreenPropertyId,
                UIA_IsPasswordPropertyId,
            ] {
                cache.AddProperty(id).map_err(|_| UiaFail::Unavailable)?;
            }
            let root = self
                .automation
                .ElementFromHandle(to_hwnd(hwnd))
                .map_err(|_| UiaFail::WindowGone)?;
            let control = self
                .automation
                .ControlViewCondition()
                .map_err(|_| UiaFail::Unavailable)?;
            root.FindAllBuildCache(TreeScope_Subtree, &control, &cache)
                .map_err(|_| UiaFail::WindowGone)
        })?;
        // SAFETY: `all` — живой массив.
        let len = usize::try_from(unsafe { all.Length() }.unwrap_or(0)).unwrap_or(0);
        let mut fields = Vec::new();
        let mut texts = Vec::new();
        let mut cut = None;
        let mut read = 0;
        for i in 0..len {
            if i % CLOCK_EVERY == 0 && started.elapsed() > deadline {
                cut = Some(ContentCut::Time);
                break;
            }
            let Ok(idx) = i32::try_from(i) else { break };
            // SAFETY: `idx < Length()`.
            let Ok(el) = (unsafe { all.GetElement(idx) }) else {
                break;
            };
            // SAFETY: элемент построен с кэшем этих свойств.
            let ctype = unsafe { el.CachedControlType() }.map_or(0, |c| c.0);
            if !matches!(ctype, EDIT | COMBO | SPINNER | TEXT)
                || cached_flag(&el, UIA_IsOffscreenPropertyId)
            {
                continue;
            }
            // SAFETY: то же.
            let (name, rect) = unsafe { (el.CachedName(), el.CachedBoundingRectangle()) };
            let Ok(r) = rect else { continue };
            let rect = UiRect {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            };
            if rect.is_empty() {
                continue;
            }
            let password = cached_flag(&el, UIA_IsPasswordPropertyId);
            let mut name = name.map_or_else(
                |_| Box::default(),
                |b| clip_name(&String::from_utf16_lossy(&b)),
            );
            if ctype == TEXT {
                if !password && !name.is_empty() && texts.len() < MAX_TEXTS {
                    texts.push((rect, name));
                }
                continue;
            }
            // Пароль и поля сверх предела не читаются, но место занимают: иначе сосед
            // возьмёт чужую подпись.
            let mut value = Box::default();
            if !password && read < limits.max_fields {
                // Значение — живой вызов в программу: срок проверяется перед каждым.
                if started.elapsed() > deadline {
                    cut = Some(ContentCut::Time);
                    break;
                }
                if let Some(v) = value_of(&el) {
                    value = v.into_boxed_str();
                    read += 1;
                    if name.is_empty() {
                        name = labeled_by(&el).unwrap_or_default();
                    }
                }
            } else if !password {
                cut = Some(ContentCut::Count);
            }
            fields.push(RawField { rect, name, value });
        }
        Ok(Properties {
            items: pair_properties(&fields, &texts),
            cut,
        })
    }
}
