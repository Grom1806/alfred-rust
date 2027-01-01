//! Окна, память и обходчик по узлам для [`crate::tree_gate`]: всё, что читает дерево
//! окна, идёт через [`guarded`].

use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use ::windows::Win32::Foundation::{HWND, LPARAM};
use ::windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationCacheRequest, IUIAutomationCondition, IUIAutomationElement,
    IUIAutomationTreeWalker, TreeScope_Children, UIA_ClassNamePropertyId,
    UIA_ControlTypePropertyId,
};
use ::windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetWindowThreadProcessId};
use ::windows::core::BOOL;

use super::{Uia, UiaFail, to_hwnd};
use crate::sys::{
    dialogs_of, exe_file, exe_version_hint, front_dialog, is_private, process_memory,
    top_level_windows, window_class,
};
use crate::tree_gate::{Env, Expanded, Gate, Node, Refusal, Skips, Steps, Window};

/// Сколько ждать ответа окна между пачками обхода.
const PROBE_MS: u32 = 500;

/// Пометки лежат рядом с картами программ.
static GATE: LazyLock<Gate> = LazyLock::new(|| {
    Gate::new(std::env::var_os("LOCALAPPDATA").map(|dir| {
        PathBuf::from(dir)
            .join("alfred")
            .join("maps")
            .join("tree-gate.tsv")
    }))
});

unsafe extern "system" fn count(_: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `lparam` — указатель на счётчик, живущий дольше перечисления.
    unsafe { *(lparam.0 as *mut u32) += 1 };
    BOOL(1)
}

fn children(handle: u64) -> u32 {
    let mut n = 0u32;
    // SAFETY: колбэк пишет только в `n`, переживающий вызов; дескриптор годится любой.
    let _ = unsafe {
        EnumChildWindows(
            Some(to_hwnd(handle)),
            Some(count),
            LPARAM(std::ptr::from_mut(&mut n) as isize),
        )
    };
    n
}

struct System;

impl Env for System {
    fn program(&self, pid: u32) -> (Box<str>, Box<str>) {
        (
            exe_file(pid).unwrap_or_default().into(),
            exe_version_hint(pid).unwrap_or_default().into(),
        )
    }

    fn windows(&self, pid: u32) -> Vec<Window> {
        let mut plain = Vec::new();
        top_level_windows(&mut plain);
        let dialogs = dialogs_of(pid);
        let front = front_dialog();
        let mut all: Vec<(u64, bool)> = Vec::new();
        let listed = plain
            .iter()
            .map(|w| (w, false))
            .chain(dialogs.iter().map(|w| (w, true)))
            .chain(front.iter().map(|w| (w, true)));
        for (w, owned) in listed {
            if w.pid != pid {
                continue;
            }
            match all.iter_mut().find(|(h, _)| *h == w.handle) {
                Some(seen) => seen.1 |= owned,
                None => all.push((w.handle, owned)),
            }
        }
        all.into_iter()
            .map(|(handle, owned)| Window {
                handle,
                owned,
                class: window_class(handle).unwrap_or_default().into(),
                children: children(handle),
            })
            .collect()
    }

    fn memory(&self, pid: u32) -> Option<u64> {
        process_memory(pid)
    }

    fn responds(&self, handle: u64) -> bool {
        // Здесь важно, можно ли сейчас вызвать окно, не застряв: занятое, но не зависшее окно тоже «нет».
        let p = crate::sys::responsive::probe(handle, PROBE_MS);
        p.answered && !p.hung
    }
}

/// Вид узла из кэша запроса, которым он получен.
pub(super) fn node_of(el: &IUIAutomationElement) -> Node {
    // SAFETY: элемент живой; свойства без кэша дают ошибку, а не неопределённое поведение.
    unsafe {
        let role = el.CachedControlType().map_or(0, |t| t.0);
        let class = el.CachedClassName().map(|c| String::from_utf16_lossy(&c));
        (role, class.unwrap_or_default().into())
    }
}

/// Проверочный обход незнакомого окна: один элемент за вызов программы. Запрос всех детей сразу
/// здесь нельзя: у вредного узла он раздувает программу раньше, чем вернётся к проверке памяти,
/// и остановить его снаружи нечем.
struct Probe {
    walker: IUIAutomationTreeWalker,
    cache: IUIAutomationCacheRequest,
    skips: Skips,
    /// Текущая ветвь от корня.
    path: Vec<IUIAutomationElement>,
    /// Детей последнего узла ветви уже спросили.
    asked: bool,
}

impl Probe {
    fn new(automation: &IUIAutomation, handle: u64, skips: &Skips) -> Option<Self> {
        // SAFETY: `automation` жив; мёртвый HWND даёт ошибку, а не неопределённое поведение.
        unsafe {
            // В кэше только то, по чему узнаётся вредный узел.
            let cache = automation.CreateCacheRequest().ok()?;
            cache.AddProperty(UIA_ControlTypePropertyId).ok()?;
            cache.AddProperty(UIA_ClassNamePropertyId).ok()?;
            Some(Self {
                walker: automation.ControlViewWalker().ok()?,
                cache,
                skips: skips.clone(),
                path: vec![automation.ElementFromHandle(to_hwnd(handle)).ok()?],
                asked: false,
            })
        }
    }

    /// Узел, детей которого сейчас перебираем; корень безымянен.
    fn parent(&self) -> Option<Node> {
        (self.path.len() > 1).then(|| self.path.last().map(node_of))?
    }

    /// Учесть ответ программы. «Нет такого элемента» приходит ошибкой с успешным кодом.
    fn take(&mut self, got: ::windows::core::Result<IUIAutomationElement>) -> Expanded {
        let node = self.parent();
        let children = match got {
            Ok(next) => {
                self.path.push(next);
                self.asked = false;
                Ok(1)
            }
            Err(e) if e.code().is_err() => Err(()),
            Err(_) => {
                self.asked = true;
                Ok(0)
            }
        };
        Expanded { node, children }
    }
}

impl Steps for Probe {
    fn step(&mut self) -> Option<Expanded> {
        let top = self.path.last()?;
        if !self.asked {
            if self.parent().is_some_and(|n| self.skips.contains(&n)) {
                self.asked = true;
            } else {
                // SAFETY: обходчик, запрос кэша и элемент живые; вызов только читает.
                let first = unsafe { self.walker.GetFirstChildElementBuildCache(top, &self.cache) };
                return Some(self.take(first));
            }
        }
        if self.path.len() < 2 {
            return None;
        }
        let done = self.path.pop()?;
        // SAFETY: то же.
        let next = unsafe {
            self.walker
                .GetNextSiblingElementBuildCache(&done, &self.cache)
        };
        Some(self.take(next))
    }
}

/// Потомки `root` без поддеревьев вредных узлов и тех, чей вид назвал `ends`, в порядке «в глубину»,
/// не больше `max`. Дети узла берутся одним запросом: окно уже прошло [`Probe`]. `false` — не все:
/// кончилось место или время либо встретился вредный узел.
pub(super) fn descendants_without(
    automation: &IUIAutomation,
    cache: &IUIAutomationCacheRequest,
    root: IUIAutomationElement,
    (skips, ends): (&Skips, fn(i32) -> bool),
    max: usize,
    budget: Duration,
) -> Option<(Vec<IUIAutomationElement>, bool)> {
    // SAFETY: `automation` жив.
    let condition: IUIAutomationCondition = unsafe { automation.ControlViewCondition() }.ok()?;
    let (mut found, mut whole) = (Vec::new(), true);
    let mut at_root = true;
    // Узлы, детей которых ещё не спрашивали; следующий — последний.
    let mut left = vec![root];
    let began = Instant::now();
    while let Some(top) = left.pop() {
        if found.len() >= max || began.elapsed() >= budget {
            return Some((found, false));
        }
        if !std::mem::take(&mut at_root) {
            found.push(top.clone());
            let node = node_of(&top);
            if skips.contains(&node) {
                whole = false;
                continue;
            }
            if ends(node.0) {
                continue;
            }
        }
        // Узел не ответил: дальше эту программу не спрашиваем.
        // SAFETY: элемент, условие и кэш живые; номера в пределах длины массива.
        unsafe {
            let kids = top
                .FindAllBuildCache(TreeScope_Children, &condition, cache)
                .ok()?;
            for i in (0..kids.Length().ok()?).rev() {
                left.push(kids.GetElement(i).ok()?);
            }
        }
    }
    Some((found, whole))
}

pub(super) fn pid_of(handle: u64) -> u32 {
    let mut pid = 0;
    // SAFETY: дескриптор годится любой, `pid` живёт на стеке.
    unsafe { GetWindowThreadProcessId(to_hwnd(handle), Some(&raw mut pid)) };
    pid
}

fn gated<T, E>(
    automation: &IUIAutomation,
    handle: u64,
    by_nodes: bool,
    read: impl FnOnce(&Skips) -> Result<T, E>,
) -> Result<Result<T, E>, Refusal> {
    // Личное окно самого Альфреда не читается никогда, что бы ни знали о его программе.
    if is_private(handle) {
        return Err(Refusal::Marked);
    }
    GATE.read(
        &System,
        pid_of(handle),
        handle,
        by_nodes,
        |window, skips| Probe::new(automation, window, skips),
        read,
    )
}

/// Выполнить чтение всего дерева окна `handle`, если его программе это не вредит.
pub(crate) fn guarded<T, E>(
    automation: &IUIAutomation,
    handle: u64,
    read: impl FnOnce() -> Result<T, E>,
) -> Result<Result<T, E>, Refusal> {
    gated(automation, handle, false, |_| read())
}

/// Нет ли запрета на дерево окна `handle`. Само ничего в программе не читает.
pub(super) fn allowed(handle: u64) -> bool {
    !is_private(handle) && GATE.check(&System, pid_of(handle)).is_ok()
}

/// Можно ли читать всё дерево окна одним запросом.
pub(super) fn whole(handle: u64) -> bool {
    !is_private(handle) && GATE.whole(&System, pid_of(handle)).is_ok()
}

/// Чем рукам назвать отказ читать окно `handle`: у личного окна Альфреда причина своя.
pub(super) fn refused(handle: u64) -> UiaFail {
    if is_private(handle) {
        UiaFail::Private
    } else {
        UiaFail::Guarded
    }
}

impl Uia {
    /// [`guarded`] для рук: отказ называет [`refused`], а не пустой ответ.
    pub(super) fn guarded<T>(
        &self,
        handle: u64,
        read: impl FnOnce() -> Result<T, UiaFail>,
    ) -> Result<T, UiaFail> {
        guarded(&self.automation, handle, read).unwrap_or_else(|_| Err(refused(handle)))
    }

    /// То же для чтения, которое умеет обойти вредные узлы, перечисленные в аргументе.
    pub(super) fn guarded_by_nodes<T>(
        &self,
        handle: u64,
        read: impl FnOnce(&Skips) -> Result<T, UiaFail>,
    ) -> Result<T, UiaFail> {
        gated(&self.automation, handle, true, read).unwrap_or_else(|_| Err(refused(handle)))
    }
}
