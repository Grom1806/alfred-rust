//! Что сейчас в фокусе и под точкой: поле, ячейка, пароль, диалог.

use crate::tree_gate::Skips;
use ::windows::Win32::Foundation::POINT;
use ::windows::Win32::UI::Accessibility::{
    IUIAutomationCacheRequest, IUIAutomationElement, IUIAutomationValuePattern, TreeScope_Subtree,
    UIA_ComboBoxControlTypeId, UIA_DataItemControlTypeId, UIA_EditControlTypeId,
    UIA_IsDialogPropertyId, UIA_ValuePatternId, UIA_WindowIsModalPropertyId,
};
use alfred_desktop::{UiElement, UiRect, UiRole};

use crate::sys::{private_at, private_in_front};

use super::{
    MAX_ANCESTORS, Uia, UiaFail,
    element::{listed, read_items, role_of, runtime_id, within},
    fail,
};

/// Готовый редактор текста внутри программы (см. [`crate::fields::text_component`]).
fn is_component(el: &IUIAutomationElement) -> bool {
    // SAFETY: `el` — живой элемент, свойство только читается.
    unsafe { el.CurrentClassName() }
        .is_ok_and(|c| crate::fields::text_component(&String::from_utf16_lossy(&c)))
}

/// Текст такого редактора: значения через UIA он не отдаёт, но отвечает на обычное сообщение.
/// Пароль отсеивает вызывающий.
fn component_text(el: &IUIAutomationElement) -> Option<Box<str>> {
    if !is_component(el) {
        return None;
    }
    // SAFETY: `el` — живой элемент, свойство только читается.
    let hwnd = unsafe { el.CurrentNativeWindowHandle() }.ok()?;
    crate::sys::field_text::read(hwnd)
}

impl Uia {
    /// Элемент в фокусе, вместе с признаками `signs`, если они нужны. Впереди личное окно Альфреда:
    /// отказ, в фокусе там данные хозяина. Окно сверяется и после ответа: выйти вперёд оно могло,
    /// пока мы спрашивали.
    pub(super) fn focused(
        &self,
        signs: Option<&IUIAutomationCacheRequest>,
    ) -> Result<IUIAutomationElement, UiaFail> {
        if private_in_front() {
            return Err(UiaFail::Private);
        }
        // SAFETY: `automation` и запрос живые, элемент отдаётся на наше владение.
        let el = unsafe {
            match signs {
                Some(signs) => self.automation.GetFocusedElementBuildCache(signs),
                None => self.automation.GetFocusedElement(),
            }
        }
        .map_err(|e| fail(&e))?;
        if private_in_front() {
            return Err(UiaFail::Private);
        }
        Ok(el)
    }

    /// Стоит ли фокус в ячейке таблицы. Во время набора в ней фокус уходит в строку правки.
    pub(crate) fn focused_is_cell(&self) -> Result<bool, UiaFail> {
        // SAFETY: `automation` жив; `GetFocusedElement` отдаёт элемент на наше владение.
        unsafe {
            let el = self.focused(None)?;
            let kind = el.CurrentControlType().map_err(|e| fail(&e))?;
            Ok(kind == UIA_DataItemControlTypeId)
        }
    }

    /// Где на экране поле с фокусом и всё окно. `None`: в фокусе не редактор текста.
    pub(crate) fn focused_field(&self, hwnd: u64) -> Result<Option<(UiRect, UiRect)>, UiaFail> {
        let area = |el: &IUIAutomationElement| {
            // SAFETY: `el` — живой элемент, свойство только читается.
            let r = unsafe { el.CurrentBoundingRectangle() }.map_err(|e| fail(&e))?;
            Ok(UiRect {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            })
        };
        // SAFETY: `automation` жив, элементы отдаются на наше владение, HWND — число для системы.
        unsafe {
            let el = self.focused(None)?;
            let role = role_of(el.CurrentControlType().map_err(|e| fail(&e))?.0);
            if !matches!(role, UiRole::Edit | UiRole::Document) && !is_component(&el) {
                return Ok(None);
            }
            let root = self
                .automation
                .ElementFromHandle(super::to_hwnd(hwnd))
                .map_err(|_| UiaFail::WindowGone)?;
            Ok(Some((area(&el)?, area(&root)?)))
        }
    }

    /// Значение поля, которое сейчас в фокусе (`ValuePattern`). `None` — прочитать нельзя:
    /// нет образца или это поле пароля (пароли не читаем никогда).
    pub(crate) fn focused_value(&self) -> Result<Option<Box<str>>, UiaFail> {
        // SAFETY: `automation` жив; `GetFocusedElement` отдаёт элемент на наше владение,
        // образец запрошен у него же, строка BSTR живёт до конца выражения.
        unsafe {
            let el = self.focused(None)?;
            // Не смогли узнать, пароль ли это, — считаем паролем.
            if el
                .CurrentIsPassword()
                .map_or(true, ::windows::core::BOOL::as_bool)
            {
                return Ok(None);
            }
            // Ячейка таблицы отдаёт значение только после `Enter` или `Tab`: пока идёт набор,
            // в ней прежнее, и это не значит, что не напечатано.
            if el
                .CurrentControlType()
                .is_ok_and(|c| c == UIA_DataItemControlTypeId)
            {
                return Ok(None);
            }
            let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            else {
                return Ok(component_text(&el));
            };
            let v = p.CurrentValue().map_err(|e| fail(&e))?;
            Ok(Some(String::from_utf16_lossy(&v).into_boxed_str()))
        }
    }

    /// Стоит ли фокус на поле пароля (`IsPassword`). Не смогли узнать - считаем, что да.
    pub(crate) fn focused_is_password(&self) -> Result<bool, UiaFail> {
        // SAFETY: `automation` жив; `GetFocusedElement` отдаёт элемент на наше владение.
        unsafe {
            let el = self.focused(None)?;
            Ok(el
                .CurrentIsPassword()
                .map_or(true, ::windows::core::BOOL::as_bool))
        }
    }

    /// Имя элемента под точкой экрана. Поле пароля, личное окно Альфреда и безымянный элемент дают
    /// `None`: такой элемент нажимать вслепую нельзя.
    pub(crate) fn name_at(&self, x: i32, y: i32) -> Result<Option<String>, UiaFail> {
        if private_at(x, y) {
            return Ok(None);
        }
        // SAFETY: `automation` жив; элемент под точкой отдаётся на наше владение.
        unsafe {
            let el = self
                .automation
                .ElementFromPoint(POINT { x, y })
                .map_err(|e| fail(&e))?;
            if el
                .CurrentIsPassword()
                .map_or(true, ::windows::core::BOOL::as_bool)
            {
                return Ok(None);
            }
            let name = String::from_utf16_lossy(&el.CurrentName().map_err(|e| fail(&e))?);
            Ok((!name.trim().is_empty()).then_some(name))
        }
    }

    /// `runtime_id` элемента в фокусе. Поле пароля и нечитаемый фокус дают `None`.
    pub(crate) fn focused_runtime_id(&self) -> Result<Option<Box<[i32]>>, UiaFail> {
        // SAFETY: `automation` жив; `GetFocusedElement` отдаёт элемент на наше владение.
        unsafe {
            let el = self.focused(None)?;
            if el
                .CurrentIsPassword()
                .map_or(true, ::windows::core::BOOL::as_bool)
            {
                return Ok(None);
            }
            Ok(runtime_id(&el))
        }
    }

    /// Под серединой поля всё ещё оно само или поле внутри его рамки: лента могла сдвинуться,
    /// пока читали окно, и щелчок попал бы в чужую кнопку. Личное окно Альфреда сверху тоже «нет».
    pub(crate) fn field_at_middle(&self, want: &UiElement) -> Result<bool, UiaFail> {
        let Some(area) = want.rect else {
            return Ok(false);
        };
        let middle = POINT {
            x: i32::midpoint(area.left, area.right),
            y: i32::midpoint(area.top, area.bottom),
        };
        if private_at(middle.x, middle.y) {
            return Ok(false);
        }
        // SAFETY: `automation` жив; элемент под точкой отдаётся на наше владение.
        unsafe {
            let el = self
                .automation
                .ElementFromPoint(middle)
                .map_err(|e| fail(&e))?;
            if runtime_id(&el).as_deref() == Some(&*want.runtime_id) {
                return Ok(true);
            }
            let kind = el.CurrentControlType().map_err(|e| fail(&e))?;
            let class = el.CurrentClassName().map_err(|e| fail(&e))?;
            let field = kind == UIA_EditControlTypeId
                || kind == UIA_ComboBoxControlTypeId
                || crate::fields::class_role(&String::from_utf16_lossy(&class)).is_some();
            let r = el.CurrentBoundingRectangle().map_err(|e| fail(&e))?;
            Ok(field && within(r, area))
        }
    }

    /// Стоит ли фокус в поле ввода внутри рамки. Список без ввода и пароль не считаются.
    pub(crate) fn input_focused_within(&self, area: UiRect) -> Result<bool, UiaFail> {
        // SAFETY: `automation` жив; `GetFocusedElement` отдаёт элемент на наше владение.
        unsafe {
            let el = self.focused(None)?;
            if el
                .CurrentIsPassword()
                .map_or(true, ::windows::core::BOOL::as_bool)
            {
                return Ok(false);
            }
            // Буквы в списке без ввода сами выбирают пункт: набирать можно только в поле.
            let kind = el.CurrentControlType().map_err(|e| fail(&e))?;
            let class = el.CurrentClassName().map_err(|e| fail(&e))?;
            let input = kind == UIA_EditControlTypeId
                || crate::fields::class_role(&String::from_utf16_lossy(&class))
                    == Some(UiRole::Edit);
            let r = el.CurrentBoundingRectangle().map_err(|e| fail(&e))?;
            Ok(input && within(r, area))
        }
    }

    /// Элемент в фокусе: имя и вид, без значения. Поле пароля не отдаётся никогда.
    pub(crate) fn focused_element(&self) -> Result<Option<alfred_desktop::Focused>, UiaFail> {
        // SAFETY: `automation` жив; `GetFocusedElement` отдаёт элемент на наше владение,
        // строка BSTR живёт до конца выражения.
        unsafe {
            let el = self.focused(None)?;
            // Не смогли узнать, пароль ли это, — считаем паролем.
            if el
                .CurrentIsPassword()
                .map_or(true, ::windows::core::BOOL::as_bool)
            {
                return Ok(None);
            }
            let name = el.CurrentName().map_err(|e| fail(&e))?;
            let role = el
                .CurrentControlType()
                .map_or(UiRole::Other, |c| role_of(c.0));
            // Однострочное поле того же класса UIA и сама зовёт полем: им оно и остаётся.
            let role = if role != UiRole::Edit && is_component(&el) {
                UiRole::Document
            } else {
                role
            };
            Ok(Some(alfred_desktop::Focused {
                name: String::from_utf16_lossy(&name).into_boxed_str(),
                role,
            }))
        }
    }

    /// Надписи и кнопки диалога, внутри которого стоит фокус: программа сама назвала его
    /// диалогом (`IsDialog`, роль `dialog` на странице) или модальным окном. Поднимаемся от
    /// фокуса к окну; не дошли до верха — ошибка, а не «диалога нет».
    pub(crate) fn dialog_in_focus(&self) -> Result<Option<Vec<alfred_desktop::Focused>>, UiaFail> {
        // Личное окно Альфреда мозгу ни о чём не спрашивает, а отказ запер бы и соседние окна: не
        // прочитанный вопрос считается заданным.
        if private_in_front() {
            return Ok(None);
        }
        match crate::sys::foreground_root() {
            Some(front) => self.guarded_by_nodes(front.handle, |skips| self.read_dialog(skips)),
            None => self.read_dialog(&Skips::new()),
        }
    }

    pub(super) fn read_dialog(
        &self,
        skips: &Skips,
    ) -> Result<Option<Vec<alfred_desktop::Focused>>, UiaFail> {
        // SAFETY: `automation` жив; элементы и обходчик на нашем владении, `cache` — запрос
        // этого же объекта, массив живёт в этой функции.
        unsafe {
            let walker = self.automation.ControlViewWalker().map_err(|e| fail(&e))?;
            // Признаки приходят вместе с самим элементом: один запрос на ступень вместо трёх.
            // Занятая таблица отвечает на каждый по десяткам миллисекунд.
            let signs = self.automation.CreateCacheRequest().map_err(|e| fail(&e))?;
            for id in [UIA_IsDialogPropertyId, UIA_WindowIsModalPropertyId] {
                signs.AddProperty(id).map_err(|e| fail(&e))?;
            }
            let mut el = self.focused(Some(&signs))?;
            for _ in 0..MAX_ANCESTORS {
                let yes = |id| {
                    el.GetCachedPropertyValue(id)
                        .ok()
                        .and_then(|v| bool::try_from(&v).ok())
                        .unwrap_or(false)
                };
                if yes(UIA_IsDialogPropertyId) || yes(UIA_WindowIsModalPropertyId) {
                    let all = if skips.is_empty() {
                        let any = self
                            .automation
                            .CreateTrueCondition()
                            .map_err(|e| fail(&e))?;
                        listed(
                            &el.FindAllBuildCache(TreeScope_Subtree, &any, &self.cache)
                                .map_err(|e| fail(&e))?,
                        )
                    } else {
                        // Сам диалог тоже часть ответа, обход отдаёт только потомков.
                        let own = el.BuildUpdatedCache(&self.cache).map_err(|e| fail(&e))?;
                        let mut all = vec![own.clone()];
                        let (rest, whole) = self.walked(own, skips)?;
                        // В непрочитанной части могла быть опасная кнопка: ответа нет.
                        if !whole {
                            return Err(UiaFail::Guarded);
                        }
                        all.extend(rest);
                        all
                    };
                    let items = read_items(&all)
                        .into_iter()
                        .map(|i| alfred_desktop::Focused {
                            name: i.name,
                            role: i.role,
                        });
                    return Ok(Some(items.collect()));
                }
                // У рабочего стола родителя нет: дошли до верха.
                el = match walker.GetParentElementBuildCache(&el, &signs) {
                    Ok(up) => up,
                    Err(e) if e.code().is_ok() => return Ok(None),
                    Err(e) => return Err(fail(&e)),
                };
            }
        }
        Err(UiaFail::Unavailable)
    }
}
