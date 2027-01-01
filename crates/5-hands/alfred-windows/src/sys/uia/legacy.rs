//! Окна, которые рисуют свои кнопки сами и рассказывают о них только через старый MSAA.
//!
//! `ElementFromHandle` для такого окна знает одну рамку («Свернуть», «Закрыть»): внутри пусто. Те
//! же кнопки, меню и списки UI Automation отдаёт, если дать ей объект самой программы. Дальше
//! это обычные элементы: читаются, нажимаются и проверяются тем же кодом и теми же правилами.

use std::fmt::Write as _;
use std::sync::Mutex;
use std::time::Instant;

use ::windows::Win32::Foundation::{E_ABORT, E_FAIL, E_INVALIDARG, POINT, RECT};
use ::windows::Win32::Graphics::Gdi::ClientToScreen;
use ::windows::Win32::UI::Accessibility::{
    AccessibleObjectFromWindow, IAccessible, IUIAutomation, IUIAutomationElement,
    TreeScope_Descendants, UIA_SplitButtonControlTypeId,
};
use ::windows::Win32::UI::WindowsAndMessaging::{GetClientRect, OBJID_CLIENT};
use ::windows::core::{Interface, Result as WinResult};
use alfred_desktop::{UiRect, UiRole, id_by_place};

use super::{
    Uia,
    careful::pid_of,
    element::{read_items, runtime_id},
    listed, to_hwnd,
};
use crate::fields::{Item, middle_in, silent_inside};
use crate::sys::process_memory;
use crate::tree_gate::grown;

/// Окно и то, что оно рассказало о себе при последнем чтении.
struct Known {
    hwnd: u64,
    pid: u32,
    /// О своей внутренности промолчало: знает о ней только сама программа.
    silent: bool,
}

/// Окна программ, у которых хотя бы одно окно молчит. Поле пароля в таком окне обычным путём не
/// видно, поэтому перед снимком его ищут и здесь (см. `capture`).
static WINDOWS: Mutex<Vec<Known>> = Mutex::new(Vec::new());
/// Больше окон не помним: их номера всё равно устаревают.
const REMEMBERED: usize = 64;

/// Программы, которые раздувались от чтения своего описания, и сколько раз.
static SWOLLEN: Mutex<Vec<(u32, u8)>> = Mutex::new(Vec::new());
/// Один раз память растёт и от запуска; со второго программу об этом больше не просим.
const MAX_SWELLS: u8 = 2;

/// Знает ли о внутренности окна `hwnd` только сама программа: при последнем чтении оно промолчало,
/// а если его ещё не читали, промолчало другое её окно.
pub(crate) fn draws_itself(hwnd: u64) -> bool {
    let pid = pid_of(hwnd);
    WINDOWS.lock().is_ok_and(|known| {
        let same = known.iter().find(|w| w.hwnd == hwnd && w.pid == pid);
        same.map_or_else(
            || known.iter().any(|w| w.pid == pid && w.silent),
            |w| w.silent,
        )
    })
}

/// Запомнить, что окно рассказало. Говорящее помнится, только если рядом молчит другое той же
/// программы.
fn note(hwnd: u64, silent: bool) {
    let pid = pid_of(hwnd);
    if let Ok(mut known) = WINDOWS.lock() {
        known.retain(|w| w.hwnd != hwnd);
        if silent || known.iter().any(|w| w.pid == pid && w.silent) {
            if known.len() == REMEMBERED {
                known.remove(0);
            }
            known.push(Known { hwnd, pid, silent });
        }
    }
}

/// Программа раздулась от чтения своего описания ещё раз.
fn swelled(pid: u32) {
    if let Ok(mut all) = SWOLLEN.lock() {
        match all.iter_mut().find(|(p, _)| *p == pid) {
            Some((_, times)) => *times = times.saturating_add(1),
            None => all.push((pid, 1)),
        }
    }
}

fn harmful(pid: u32) -> bool {
    SWOLLEN.lock().is_ok_and(|all| {
        all.iter()
            .any(|(p, times)| *p == pid && *times >= MAX_SWELLS)
    })
}

/// Корень того же окна, каким его описывает сама программа. `None`: своего описания у неё нет, за
/// окно отвечает Windows, и обычный путь рассказал всё, что можно узнать (`ElementFromIAccessible`
/// отвечает на такое `E_INVALIDARG`). Ошибка: описание может быть, но не прочиталось.
pub(crate) fn root(
    automation: &IUIAutomation,
    hwnd: u64,
) -> WinResult<Option<IUIAutomationElement>> {
    if harmful(pid_of(hwnd)) {
        return Err(E_ABORT.into());
    }
    let mut raw = core::ptr::null_mut();
    // SAFETY: мёртвый HWND даёт ошибку; `raw` живёт на время вызова, а после успеха это указатель
    // запрошенного интерфейса на наше владение, `from_raw` забирает его один раз.
    let own = unsafe {
        AccessibleObjectFromWindow(
            to_hwnd(hwnd),
            OBJID_CLIENT.0.cast_unsigned(),
            &IAccessible::IID,
            &raw mut raw,
        )?;
        if raw.is_null() {
            return Err(E_FAIL.into());
        }
        let object = IAccessible::from_raw(raw);
        automation.ElementFromIAccessible(&object, 0)
    };
    match own {
        Ok(el) => Ok(Some(el)),
        Err(e) if e.code() == E_INVALIDARG => Ok(None),
        // Пустой ответ при успешном коде это тоже непрочитанное описание, а не «описания нет».
        Err(e) if e.code().is_ok() => Err(E_FAIL.into()),
        Err(e) => Err(e),
    }
}

/// Внутренность окна на экране, без рамки и заголовка. Пусто: окна нет или оно свёрнуто.
fn inside(hwnd: u64) -> Option<UiRect> {
    let (mut r, mut at) = (RECT::default(), POINT::default());
    // SAFETY: функции принимают любой дескриптор; `r` и `at` живут на время вызова.
    let ok = unsafe {
        GetClientRect(to_hwnd(hwnd), &raw mut r).is_ok()
            && ClientToScreen(to_hwnd(hwnd), &raw mut at).as_bool()
    };
    ok.then_some(UiRect {
        left: at.x,
        top: at.y,
        right: at.x + r.right,
        bottom: at.y + r.bottom,
    })
    .filter(|r| !r.is_empty())
}

impl Uia {
    /// Элементы, о которых окно молчит обычным путём; пусто, если оно не из таких.
    pub(super) fn drawn(&self, hwnd: u64, items: &[Item]) -> Vec<IUIAutomationElement> {
        let Some(area) = inside(hwnd) else {
            return Vec::new();
        };
        let silent = silent_inside(items, area);
        // До чтения: не прочитается, значит и пароля в окне не увидеть, и снимка его не будет.
        note(hwnd, silent);
        if !silent {
            return Vec::new();
        }
        let pid = pid_of(hwnd);
        let before = process_memory(pid);
        let found = self.guarded(hwnd, || Ok(self.own_tree(hwnd).ok().flatten()));
        // Окно уже прочитано обычным путём и считается безвредным: свою цену это чтение меряет само.
        if grown(before, process_memory(pid)) {
            swelled(pid);
        }
        found.ok().flatten().unwrap_or_default()
    }

    /// Все потомки окна в описании самой программы; `None`, если его нет (см. [`root`]).
    fn own_tree(&self, hwnd: u64) -> WinResult<Option<Vec<IUIAutomationElement>>> {
        let Some(root) = root(&self.automation, hwnd)? else {
            return Ok(None);
        };
        // SAFETY: `automation`, `cache` и `root` живы; условие и массив новые.
        let all = unsafe {
            let any = self.automation.CreateTrueCondition()?;
            root.FindAllBuildCache(TreeScope_Descendants, &any, &self.cache)?
        };
        Ok(Some(listed(&all)))
    }

    /// Кто рассказал об окне, одной строкой для замера: обычный путь, затем сама программа. Имён и
    /// текста в строке нет.
    pub(crate) fn sources(&self, hwnd: u64) -> String {
        let Some(area) = inside(hwnd) else {
            return "кто рассказал об окне: окна нет или оно свёрнуто".to_owned();
        };
        let Ok(plain) = self.guarded(hwnd, || self.descendants(hwnd)) else {
            return "кто рассказал об окне: чтение запрещено или не удалось".to_owned();
        };
        let plain = listed(&plain);
        let items = read_items(&plain);
        let mut line = format!(
            "кто рассказал об окне: обычный путь {}, без номера {}, внутри",
            items.len(),
            plain.iter().filter(|el| runtime_id(el).is_none()).count()
        );
        let mut kinds: Vec<(UiRole, usize, usize)> = Vec::new();
        for i in items
            .iter()
            .filter(|i| i.rect.is_some_and(|r| middle_in(r, area)))
        {
            let named = usize::from(!i.name.trim().is_empty());
            match kinds.iter_mut().find(|(role, ..)| *role == i.role) {
                Some((_, all, with)) => (*all, *with) = (*all + 1, *with + named),
                None => kinds.push((i.role, 1, named)),
            }
        }
        for (role, all, named) in kinds {
            let _ = write!(line, " {role:?} {all} (с именем {named})");
        }
        let silent = silent_inside(&items, area);
        let _ = write!(
            line,
            "; окно {}",
            if silent {
                "молчит"
            } else {
                "говорит само"
            }
        );
        let started = Instant::now();
        let own = self.guarded(hwnd, || {
            Ok(match self.own_tree(hwnd) {
                Ok(None) => "нет".to_owned(),
                Ok(Some(all)) => format!("элементов {}", all.len()),
                Err(e) => format!("не прочиталось, {:#010x}", e.code().0),
            })
        });
        let own = own.unwrap_or_else(|_| "запрещено".to_owned());
        let ms = started.elapsed().as_millis();
        let _ = write!(line, "; своё описание программы: {own}, {ms} мс");
        line
    }
}

/// Кнопка со стрелкой списка: главное действие у неё то же, что у кнопки.
pub(super) fn role_here(el: &IUIAutomationElement, role: UiRole) -> UiRole {
    // SAFETY: `el` получен из массива, построенного с кэшем этого свойства.
    let kind = unsafe { el.CachedControlType() };
    if kind.is_ok_and(|k| k == UIA_SplitButtonControlTypeId) {
        UiRole::Button
    } else {
        role
    }
}

/// Личность такого элемента: свой номер программа даёт одинаковый многим, поэтому к нему
/// добавляется место на экране.
pub(super) fn id_here(el: &IUIAutomationElement, item: &Item) -> Option<Box<[i32]>> {
    let r = item.rect?;
    let Some(id) = runtime_id(el) else {
        return id_by_place(item.role, item.rect);
    };
    let mut id = id.into_vec();
    id.extend([r.left, r.top, r.right, r.bottom]);
    Some(id.into())
}
