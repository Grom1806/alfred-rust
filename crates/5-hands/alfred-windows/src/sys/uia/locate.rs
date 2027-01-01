//! Уже найденный элемент ещё раз: из прежнего снимка или новым обходом.

use std::cell::RefCell;

use crate::tree_gate::Skips;
use ::windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationElementArray, TreeScope_Descendants,
};
use alfred_desktop::UiElement;

use super::{
    MAX_ELEMENTS, Uia, UiaFail, WALK_BUDGET, WinCache, careful,
    element::{identity, read_item, still_named, still_nameless_field, still_placed, to_hwnd},
};

/// Элемент из снимка и то, как узнать, что он всё тот же.
pub(super) struct Cached {
    pub(super) el: IUIAutomationElement,
    /// Вид взят из класса окна, а имя это подпись слева.
    by_class: bool,
    /// Личность записана в самом снимке: у элемента нет номера, или программа дала один номер многим.
    /// Сверка с ней сходится всегда, даже если на этом месте уже другая кнопка.
    by_place: bool,
}

impl Cached {
    /// Имя прежнее, а у узнанного по месту прежняя и рамка: из двух «Удалить» в соседних строках
    /// имя нужную не отличит. Оба спрашиваются у элемента сейчас. У поля по классу имя это подпись
    /// слева, поэтому сверяются класс и пустота.
    fn same_now(&self, want: &UiElement) -> bool {
        let named = if self.by_class {
            still_nameless_field(&self.el, want.role)
        } else {
            still_named(&self.el, want)
        };
        named && (!self.by_place || still_placed(&self.el, want))
    }
}

impl Uia {
    /// Потомки `root` обходом по узлам; `false` — не все: кончилось время или место.
    pub(super) fn walked(
        &self,
        root: IUIAutomationElement,
        skips: &Skips,
    ) -> Result<(Vec<IUIAutomationElement>, bool), UiaFail> {
        careful::descendants_without(
            &self.automation,
            &self.cache,
            root,
            (skips, |_| false),
            MAX_ELEMENTS + 1,
            WALK_BUDGET,
        )
        .ok_or(UiaFail::Unavailable)
    }

    /// Все потомки окна с кэшем свойств (один межпроцессный запрос). Берём вид «управляющие
    /// элементы»: без служебных узлов дерево Проводника и Chromium в разы меньше. Если он пуст
    /// (окно отдаёт всё как сырое дерево), повторяем с полным деревом.
    pub(super) fn descendants(&self, hwnd: u64) -> Result<IUIAutomationElementArray, UiaFail> {
        // SAFETY: HWND — просто число для системы, мёртвый дескриптор даёт ошибку, а не
        // неопределённое поведение.
        let root = unsafe { self.automation.ElementFromHandle(to_hwnd(hwnd)) }
            .map_err(|_| UiaFail::WindowGone)?;
        self.descendants_of(&root)
    }

    /// То же для одного элемента: всё, что внутри него.
    pub(super) fn descendants_of(
        &self,
        root: &IUIAutomationElement,
    ) -> Result<IUIAutomationElementArray, UiaFail> {
        // SAFETY: `automation`, `cache` и `root` живы.
        unsafe {
            if let Ok(control) = self.automation.ControlViewCondition()
                && let Ok(all) =
                    root.FindAllBuildCache(TreeScope_Descendants, &control, &self.cache)
                && all.Length().unwrap_or(0) > 0
            {
                return Ok(all);
            }
            let all = self
                .automation
                .CreateTrueCondition()
                .map_err(|_| UiaFail::Unavailable)?;
            root.FindAllBuildCache(TreeScope_Descendants, &all, &self.cache)
                .map_err(|_| UiaFail::WindowGone)
        }
    }

    /// Найти живой элемент заново: сначала дёшево по имени, виду и `AutomationId` из снимка,
    /// затем по `runtime_id`. Устаревший снимок один раз перестраивается. Номер элемент называет
    /// сам, а узнанный по месту должен ещё и подтвердить имя и рамку.
    pub(super) fn locate(
        &self,
        hwnd: u64,
        want: &UiElement,
    ) -> Result<IUIAutomationElement, UiaFail> {
        let known = || {
            self.locate_cached(want)
                .filter(|c| !c.by_place || c.same_now(want))
        };
        let fresh = self.ensure(hwnd)?;
        if let Some(c) = known() {
            return Ok(c.el);
        }
        if !fresh {
            self.rebuild(hwnd)?;
            if let Some(c) = known() {
                return Ok(c.el);
            }
        }
        // Элемент найден прицельным поиском за пределом снимка: ищем его тем же путём.
        if self.cut() {
            let key: &str = if want.name.is_empty() {
                &want.automation_id
            } else {
                &want.name
            };
            if !key.is_empty()
                && let Some(el) = self.ask_raw(hwnd, key)?.into_iter().find(|el| {
                    identity(el, &read_item(el)).as_deref() == Some(&*want.runtime_id)
                        && still_named(el, want)
                })
            {
                return Ok(el);
            }
        }
        Err(UiaFail::ElementGone)
    }

    /// Уже найденный элемент: берётся из прежнего снимка этого окна, даже устаревшего, если это
    /// тот же живой элемент (`runtime_id` и имя спрашиваются у него сейчас). Программа шлёт
    /// события после каждого шага, и новый снимок всего окна ради уже найденной кнопки стоил бы
    /// дороже самого действия. Не сошлось - обычный поиск с новым снимком.
    pub(super) fn locate_known(
        &self,
        hwnd: u64,
        want: &UiElement,
    ) -> Result<IUIAutomationElement, UiaFail> {
        self.sync_events();
        for kept in self.kept() {
            let kept = kept.borrow();
            if let Some(c) = kept.as_ref().filter(|c| c.hwnd == hwnd)
                && let Some(c) = c.known(want)
                // Имя сверяется живьём: список, который переиспользует строки, отдал бы состояние
                // чужой строки.
                && c.same_now(want)
            {
                return Ok(c.el);
            }
        }
        self.locate(hwnd, want)
    }

    /// Где лежит уже найденное: снимок окна, а у браузера ещё и прочитанные отдельно его кнопки,
    /// видимое на странице и последнее найденное по имени.
    pub(super) const fn kept(&self) -> [&RefCell<Option<WinCache>>; 4] {
        [&self.cached, &self.outside, &self.in_view, &self.named]
    }

    /// Элемент из снимка: вид, имя и личность совпали с записанными в нём.
    pub(super) fn locate_cached(&self, want: &UiElement) -> Option<Cached> {
        self.cached.borrow().as_ref()?.known(want)
    }
}

impl WinCache {
    /// Элемент из снимка: вид, имя и личность совпали с записанными в нём.
    pub(super) fn known(&self, want: &UiElement) -> Option<Cached> {
        for (i, item) in self.items.iter().enumerate() {
            let same = *item.name == *want.name
                || item.name.is_empty() && *item.automation_id == *want.name;
            if item.role != want.role || !same {
                continue;
            }
            let Some(el) = self.elements.get(i) else {
                continue;
            };
            if self.id(i).as_deref() == Some(&*want.runtime_id) {
                return Some(Cached {
                    el: el.clone(),
                    by_class: item.by_class,
                    by_place: i >= self.drawn_from || !want.numbered(),
                });
            }
        }
        None
    }
}
