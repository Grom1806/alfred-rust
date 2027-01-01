//! Куда идёт набор и как вернуть его туда, где пишут.
//!
//! Щелчок мышью по кнопке панели ввода не забирает, а то же нажатие через UI Automation бывает
//! забирает: в Writer буквы после кнопки списка уходили в саму кнопку и пропадали. Поэтому перед
//! своим нажатием запоминается место, где писали, и перед набором ввод возвращается туда.

use std::time::{Duration, Instant};

use ::windows::Win32::UI::Accessibility::{
    IUIAutomationCacheRequest, IUIAutomationElement, UIA_ButtonControlTypeId, UIA_CONTROLTYPE_ID,
    UIA_CheckBoxControlTypeId, UIA_ControlTypePropertyId, UIA_IsPasswordPropertyId,
    UIA_ListControlTypeId, UIA_ListItemControlTypeId, UIA_MenuBarControlTypeId,
    UIA_MenuControlTypeId, UIA_MenuItemControlTypeId, UIA_RadioButtonControlTypeId,
    UIA_SplitButtonControlTypeId, UIA_TabControlTypeId, UIA_TabItemControlTypeId,
    UIA_ToolBarControlTypeId, UIA_TreeControlTypeId, UIA_TreeItemControlTypeId,
};
use alfred_desktop::InputAt;

use super::{Uia, UiaFail, fail};

/// Дольше место не помнится: хозяин мог давно перейти в другое поле.
const PLACE_LIFE: Duration = Duration::from_secs(120);
/// Панель над кнопкой не выше стольких ступеней.
const BAR_STEPS: usize = 4;
/// Столько раз с таким шагом смотрим, послушалась ли программа.
const BACK_TRIES: usize = 5;
const BACK_STEP: Duration = Duration::from_millis(20);

/// Место, где писали перед своим нажатием.
pub(super) struct Place {
    hwnd: u64,
    el: IUIAutomationElement,
    /// Буквы здесь выбирают строку, а не пишутся.
    picks: bool,
    at: Instant,
}

/// Списки, деревья и вкладки: буква в них переходит к пункту на эту букву.
const PICKED: [UIA_CONTROLTYPE_ID; 6] = [
    UIA_ListControlTypeId,
    UIA_ListItemControlTypeId,
    UIA_TreeControlTypeId,
    UIA_TreeItemControlTypeId,
    UIA_TabControlTypeId,
    UIA_TabItemControlTypeId,
];

/// Что за место по одному виду элемента. `None`: кнопка, и решает то, внутри чего она стоит.
fn by_kind(kind: UIA_CONTROLTYPE_ID) -> Option<InputAt> {
    const MENUS: [UIA_CONTROLTYPE_ID; 3] = [
        UIA_MenuControlTypeId,
        UIA_MenuBarControlTypeId,
        UIA_MenuItemControlTypeId,
    ];
    const BUTTONS: [UIA_CONTROLTYPE_ID; 4] = [
        UIA_ButtonControlTypeId,
        UIA_SplitButtonControlTypeId,
        UIA_CheckBoxControlTypeId,
        UIA_RadioButtonControlTypeId,
    ];
    if MENUS.contains(&kind) {
        Some(InputAt::Menu)
    } else if kind == UIA_ToolBarControlTypeId {
        Some(InputAt::Bar)
    } else {
        (!BUTTONS.contains(&kind)).then_some(InputAt::Place)
    }
}

impl Uia {
    /// Элемент, в который сейчас идёт ввод, и что это за место.
    fn input_now(&self) -> Result<(IUIAutomationElement, InputAt), UiaFail> {
        // SAFETY: `automation` жив, запрос и элемент на нашем владении; спрошенные свойства
        // пришли вместе с элементом.
        unsafe {
            let signs = self.automation.CreateCacheRequest().map_err(|e| fail(&e))?;
            for id in [UIA_ControlTypePropertyId, UIA_IsPasswordPropertyId] {
                signs.AddProperty(id).map_err(|e| fail(&e))?;
            }
            let el = self.focused(Some(&signs))?;
            let kind = el.CachedControlType().map_err(|e| fail(&e))?;
            let at = match by_kind(kind) {
                Some(at) => at,
                None => self.around(&el, &signs)?,
            };
            Ok((el, at))
        }
    }

    /// На панели кнопка, в меню или посреди окна.
    fn around(
        &self,
        button: &IUIAutomationElement,
        signs: &IUIAutomationCacheRequest,
    ) -> Result<InputAt, UiaFail> {
        // SAFETY: `automation` жив, обходчик и элементы на нашем владении; вид приходит вместе с
        // элементом.
        unsafe {
            let walker = self.automation.ControlViewWalker().map_err(|e| fail(&e))?;
            let mut el = button.clone();
            for _ in 0..BAR_STEPS {
                // Выше никого нет или программа не сказала: кнопка просто в окне.
                let Ok(up) = walker.GetParentElementBuildCache(&el, signs) else {
                    break;
                };
                let kind = up.CachedControlType().map_err(|e| fail(&e))?;
                if let Some(at @ (InputAt::Bar | InputAt::Menu)) = by_kind(kind) {
                    return Ok(at);
                }
                el = up;
            }
        }
        Ok(InputAt::Button)
    }

    /// Куда сейчас идёт набор.
    pub(crate) fn input_at(&self) -> Result<InputAt, UiaFail> {
        self.input_now().map(|(_, at)| at)
    }

    /// Перед своим нажатием в окне `hwnd`: запомнить, где сейчас пишут. Кнопка прошлого нажатия,
    /// на которой стоит ввод, это место не вытесняет. Пароль не запоминается.
    pub(super) fn mark_input(&self, hwnd: u64) {
        if crate::sys::foreground_root().is_none_or(|w| w.handle != hwnd) {
            return;
        }
        let Ok((el, InputAt::Place)) = self.input_now() else {
            return;
        };
        // SAFETY: `el` — живой элемент, оба свойства пришли вместе с ним.
        let (secret, kind) = unsafe { (el.CachedIsPassword(), el.CachedControlType()) };
        let open = secret.is_ok_and(|s| !s.as_bool());
        *self.place.borrow_mut() = kind.ok().filter(|_| open).map(|kind| Place {
            hwnd,
            el,
            picks: PICKED.contains(&kind),
            at: Instant::now(),
        });
    }

    /// Вернуть ввод туда, где писали в окне `hwnd` до последнего нажатия. `false`: возвращать
    /// некуда, впереди другое окно или программа не послушалась.
    pub(crate) fn input_back(&self, hwnd: u64) -> Result<bool, UiaFail> {
        let now = self.input_at()?;
        // С кнопки посреди окна в список не возвращаемся: буквы выбирали бы в нём строки.
        let fits = |p: &&Place| {
            p.hwnd == hwnd && p.at.elapsed() < PLACE_LIFE && (now == InputAt::Bar || !p.picks)
        };
        let Some(el) = self
            .place
            .borrow()
            .as_ref()
            .filter(fits)
            .map(|p| p.el.clone())
        else {
            return Ok(false);
        };
        if crate::sys::foreground_root().is_none_or(|w| w.handle != hwnd) {
            return Ok(false);
        }
        // SAFETY: `el` — живой элемент окна впереди: ввод переходит внутри него же, другое окно
        // вперёд не выходит.
        let asked = crate::owner::own_action(|| unsafe { el.SetFocus() });
        if asked.ok_or(UiaFail::Refused)?.is_err() {
            return Ok(false);
        }
        for _ in 0..BACK_TRIES {
            if self.input_at()? == InputAt::Place {
                return Ok(true);
            }
            std::thread::sleep(BACK_STEP);
        }
        Ok(false)
    }
}
