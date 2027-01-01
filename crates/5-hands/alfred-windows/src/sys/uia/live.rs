//! Живое зеркало окна на UI Automation: события с адресом узла и перечитывание только изменённого.
//!
//! Включается `ALFRED_LIVE=1`, без флага ничего не меняется. Всё чтение дерева идёт через
//! `guarded_by_nodes` (защита `tree_gate`), вредные узлы пропускаются так же, как в обычном снимке.
//! Зеркалу верим только когда подписка на окно подтверждена и зеркало построено уже под ней:
//! иначе (нет хода, подписка ещё заказана, срыв) каждое обновление читает окно целиком, как раньше.
//! Окна больше `MAX_ELEMENTS` не зеркалятся: обрезанный кусок выглядел бы как исчезнувшие узлы.

use core::ffi::c_void;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Instant;

use ::windows::Win32::System::Com::SAFEARRAY;
use ::windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData,
};
use ::windows::Win32::UI::Accessibility::{
    IUIAutomationCondition, IUIAutomationElement, TreeScope_Children,
};
use ::windows::core::Interface;
use alfred_live::{
    ChangeFeed, ChangeKind, Drained, FragNode, Fragment, Mirror, NodeData, NodeKey, ReadError,
    Reader, WindowDelta,
};

use super::{
    ELEMENT_NOT_AVAILABLE, MAX_ELEMENTS, MAX_RUNTIME_ID, TURN_ON, Uia, UiaFail, WALK_BUDGET,
    WATCHER, careful, runtime_id, to_hwnd,
};
use crate::tree_gate::Skips;

/// Сколько окон зеркалится одновременно.
const MAX_MIRRORS: usize = 2;

/// Сколько разных узлов копит очередь окна, прежде чем сдаться и читать окно целиком.
const FEED_CAP: usize = 256;

/// Общая очередь перемен: в неё пишут обработчики событий, читает рука.
pub(super) fn feed() -> &'static ChangeFeed {
    static FEED: OnceLock<ChangeFeed> = OnceLock::new();
    FEED.get_or_init(|| ChangeFeed::new(FEED_CAP))
}

/// Включено ли живое зеркало (флаг читается один раз).
pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("ALFRED_LIVE").is_some_and(|v| v == "1"))
}

/// Адрес узла по `RuntimeId`, принадлежащему вызывающему (массив не уничтожаем).
fn key_of_array(psa: *const SAFEARRAY) -> Option<NodeKey> {
    if psa.is_null() {
        return None;
    }
    // SAFETY: система передаёт в обработчик действительный одномерный SAFEARRAY из `i32` и
    // владеет им; размерность и размер элемента проверяем до чтения, границы берём у массива,
    // данные копируем между Access/Unaccess и не уничтожаем.
    unsafe {
        let psa = psa.cast_mut();
        if (*psa).cDims != 1 || usize::try_from((*psa).cbElements).ok()? != size_of::<i32>() {
            return None;
        }
        let lower = SafeArrayGetLBound(psa, 1).ok()?;
        let upper = SafeArrayGetUBound(psa, 1).ok()?;
        let count = usize::try_from(upper.checked_sub(lower)?.checked_add(1)?).ok()?;
        if count == 0 || count > MAX_RUNTIME_ID {
            return None;
        }
        let mut data: *mut c_void = core::ptr::null_mut();
        SafeArrayAccessData(psa, &raw mut data).ok()?;
        let key = if data.is_null() {
            None
        } else {
            Some(NodeKey::from_runtime_id(core::slice::from_raw_parts(
                data.cast::<i32>(),
                count,
            )))
        };
        let _ = SafeArrayUnaccessData(psa);
        key
    }
}

/// Адрес узла-отправителя события. Это один вызов к программе: при переполненной очереди его
/// не делаем (см. `push_sender`).
fn key_of_sender(sender: *mut c_void) -> Option<NodeKey> {
    // SAFETY: `sender` — действительный `IUIAutomationElement` на время обработчика; берём
    // его взаймы, ссылку не забираем и не отпускаем.
    let el = unsafe { IUIAutomationElement::from_raw_borrowed(&sender) }?;
    runtime_id(el).map(|id| NodeKey::from_runtime_id(&id))
}

/// Перестройка: у отправителя (и у узла из `RuntimeId`, если он другой) поменялись дети.
pub(super) fn on_structure(window: u64, sender: *mut c_void, runtime_id: *const SAFEARRAY) {
    let feed = feed();
    if !enabled() || window == 0 || feed.saturated(window) {
        return;
    }
    let from_id = key_of_array(runtime_id);
    let from_sender = key_of_sender(sender);
    for key in [from_sender, from_id].into_iter().flatten() {
        feed.push(window, key, ChangeKind::Children);
    }
}

/// Поменялось свойство (имя, «включён») отправителя.
pub(super) fn on_property(window: u64, sender: *mut c_void) {
    let feed = feed();
    if !enabled() || window == 0 || feed.saturated(window) {
        return;
    }
    if let Some(key) = key_of_sender(sender) {
        feed.push(window, key, ChangeKind::Property);
    }
}

/// Зеркало одного окна и живые элементы его узлов (чтобы перечитать узел по адресу).
struct Win {
    mirror: Mirror,
    elems: HashMap<NodeKey, IUIAutomationElement>,
    /// Последнее обновление началось под подтверждённой подпиской: зеркало видело все события.
    armed: bool,
}

/// Зеркала окон одного потока рук.
#[derive(Default)]
pub(super) struct Store(RefCell<HashMap<u64, Win>>);

impl Store {
    /// Забыть все зеркала (ход кончился): живые элементы не должны переживать его.
    pub(super) fn clear(&self) {
        self.0.borrow_mut().clear();
    }
}

/// Читатель узлов окна через UI Automation. Дерево читает только по `skips` (защита).
struct UiaReader<'a> {
    uia: &'a Uia,
    skips: &'a Skips,
    elems: &'a mut HashMap<NodeKey, IUIAutomationElement>,
    root: NodeKey,
    root_el: IUIAutomationElement,
    pid: u32,
}

fn failed(e: &::windows::core::Error) -> ReadError {
    if e.code().0 == ELEMENT_NOT_AVAILABLE {
        ReadError::WindowGone
    } else {
        ReadError::Failed
    }
}

impl UiaReader<'_> {
    /// Данные узла из кэша; `None` — узла больше нет.
    fn data(
        &self,
        el: &IUIAutomationElement,
    ) -> Result<Option<(IUIAutomationElement, NodeData)>, ReadError> {
        // SAFETY: `el` и кэш-запрос живые; обновлённый элемент несёт кэш этих свойств.
        let fresh = match unsafe { el.BuildUpdatedCache(&self.uia.cache) } {
            Ok(f) => f,
            Err(e) if e.code().0 == ELEMENT_NOT_AVAILABLE => return Ok(None),
            Err(e) => return Err(failed(&e)),
        };
        Ok(Some((fresh.clone(), cached_data(&fresh, self.pid))))
    }
}

/// Данные узла из кэша запроса, которым он получен.
fn cached_data(el: &IUIAutomationElement, pid: u32) -> NodeData {
    // SAFETY: элемент получен с кэшем этих свойств.
    unsafe {
        let rect = el.CachedBoundingRectangle().ok();
        NodeData {
            name: el
                .CachedName()
                .map_or_else(|_| String::new(), |n| String::from_utf16_lossy(&n))
                .into_boxed_str(),
            role: el
                .CachedControlType()
                .ok()
                .and_then(|t| u16::try_from(t.0).ok())
                .unwrap_or(0),
            rect: rect.map_or([0; 4], |r| [r.left, r.top, r.right, r.bottom]),
            enabled: el
                .CachedIsEnabled()
                .is_ok_and(::windows::core::BOOL::as_bool),
            pid,
        }
    }
}

impl Reader for UiaReader<'_> {
    fn root(&self) -> NodeKey {
        self.root
    }

    fn read(&mut self, node: NodeKey, deep: bool) -> Result<Option<Fragment>, ReadError> {
        let el = if node == self.root {
            if deep {
                self.elems.clear();
            }
            self.root_el.clone()
        } else {
            // Узла нет и у нас: мёртвым его не объявляем, зеркало прочтёт окно целиком.
            self.elems.get(&node).cloned().ok_or(ReadError::Unknown)?
        };
        let Some((me, data)) = self.data(&el)? else {
            return Ok(None);
        };
        self.elems.insert(node, me.clone());
        let mut nodes = vec![FragNode {
            key: node,
            parent: None,
            data,
        }];
        if deep {
            self.children(&me, &mut nodes)?;
        }
        Ok(Some(Fragment {
            outer_parent: None,
            nodes,
        }))
    }
}

impl UiaReader<'_> {
    /// Потомки узла «в глубину» с индексами родителей. Предел числа и времени — ошибка, а не
    /// обрезок: недочитанное выглядело бы как исчезнувшее.
    fn children(
        &mut self,
        top: &IUIAutomationElement,
        out: &mut Vec<FragNode>,
    ) -> Result<(), ReadError> {
        // SAFETY: `automation` жив.
        let cond: IUIAutomationCondition =
            unsafe { self.uia.automation.ControlViewCondition() }.map_err(|e| failed(&e))?;
        let began = Instant::now();
        // Узлы, детей которых ещё не спрашивали: (элемент, индекс в `out`).
        let mut left = vec![(top.clone(), 0_usize)];
        while let Some((el, at)) = left.pop() {
            if out.len() > MAX_ELEMENTS || began.elapsed() >= WALK_BUDGET {
                return Err(ReadError::Failed);
            }
            // SAFETY: элемент, условие и кэш живые; номера в пределах длины массива.
            let kids = unsafe { el.FindAllBuildCache(TreeScope_Children, &cond, &self.uia.cache) }
                .map_err(|e| failed(&e))?;
            // SAFETY: массив живой.
            let len = unsafe { kids.Length() }.map_err(|e| failed(&e))?;
            for i in 0..len {
                // SAFETY: номер в пределах длины.
                let kid = unsafe { kids.GetElement(i) }.map_err(|e| failed(&e))?;
                // Вредный узел и узел без адреса пропускаются вместе с поддеревом: окно уже
                // не «целое», и зеркалу верить нельзя.
                if self.skips.contains(&careful::node_of(&kid)) {
                    return Err(ReadError::Guarded);
                }
                let Some(id) = runtime_id(&kid) else {
                    return Err(ReadError::Failed);
                };
                let key = NodeKey::from_runtime_id(&id);
                let data = cached_data(&kid, self.pid);
                self.elems.insert(key, kid.clone());
                // В `out` узел идёт сразу после своего родителя в порядке обнаружения: родитель
                // всегда раньше потомков, как требует `Fragment`.
                out.push(FragNode {
                    key,
                    parent: Some(at),
                    data,
                });
                left.push((kid, out.len() - 1));
            }
        }
        Ok(())
    }
}

impl Uia {
    /// Забыть живые зеркала этого потока (конец хода).
    pub(crate) fn clear_live(&self) {
        self.live.clear();
    }

    /// Обновить живое зеркало окна и вернуть, что в нём изменилось с прошлого раза.
    ///
    /// Вызывающий сам проверяет, что программу можно читать (`alfred_app_maps::may_capture`, окна
    /// самого Альфреда и с повышенными правами). Рамки узлов (`rect`) могут быть устаревшими:
    /// имя и «включён» события приносят, положение нет; перед нажатием по рамке узел читают заново.
    ///
    /// # Errors
    /// Флаг выключен (`Unsupported`), окно под запретом (`Guarded`), окна нет или чтение
    /// не удалось: тогда вызывающий читает окно прежним способом.
    pub(crate) fn live_refresh(&self, hwnd: u64) -> Result<WindowDelta, UiaFail> {
        if !enabled() {
            return Err(UiaFail::Unsupported);
        }
        if !careful::allowed(hwnd) {
            return Err(careful::refused(hwnd));
        }
        feed().watch(hwnd);
        WATCHER.request(hwnd);
        let trusted =
            TURN_ON.load(core::sync::atomic::Ordering::Acquire) && WATCHER.confirmed(hwnd);
        let mut win = self
            .live
            .0
            .borrow_mut()
            .remove(&hwnd)
            .unwrap_or_else(|| Win {
                mirror: Mirror::new(),
                elems: HashMap::new(),
                armed: false,
            });
        // События, накопленные ДО чтения: что придёт во время чтения, достанется следующему разу.
        let queued = feed().drain(hwnd);
        // Зеркало, построенное до подтверждения подписки, могло пропустить события.
        let drained = if trusted && win.armed {
            queued
        } else {
            Drained::Overflow
        };
        // SAFETY: `automation` жив; мёртвый HWND даёт ошибку.
        let root_el = unsafe { self.automation.ElementFromHandle(to_hwnd(hwnd)) }
            .map_err(|_| UiaFail::WindowGone);
        let result = root_el.and_then(|root_el| {
            let root = runtime_id(&root_el)
                .map(|id| NodeKey::from_runtime_id(&id))
                .ok_or(UiaFail::Unavailable)?;
            let pid = careful::pid_of(hwnd);
            self.guarded_by_nodes(hwnd, |skips| {
                let mut reader = UiaReader {
                    uia: self,
                    skips,
                    elems: &mut win.elems,
                    root,
                    root_el,
                    pid,
                };
                win.mirror
                    .refresh(drained, &mut reader)
                    .map_err(|e| match e {
                        ReadError::WindowGone => UiaFail::WindowGone,
                        ReadError::Guarded => UiaFail::Guarded,
                        ReadError::Failed | ReadError::Unknown => UiaFail::Unavailable,
                    })
            })
        });
        win.armed = trusted && result.is_ok();
        if let Ok(delta) = &result {
            for gone in &delta.removed {
                win.elems.remove(&gone.key);
            }
        }
        let mut store = self.live.0.borrow_mut();
        // Вне хода событий нет, зеркалу верить нечем, живые элементы не храним.
        let in_turn = TURN_ON.load(core::sync::atomic::Ordering::Acquire);
        if in_turn && !matches!(result, Err(UiaFail::WindowGone)) {
            store.insert(hwnd, win);
        }
        // Помним не больше двух окон: закрытые окна иначе держали бы живые элементы вечно.
        while store.len() > MAX_MIRRORS {
            let Some(old) = store.keys().copied().find(|k| *k != hwnd) else {
                break;
            };
            store.remove(&old);
        }
        drop(store);
        result
    }
}
