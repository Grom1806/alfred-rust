//! Поиск элементов: по снимку окна, прицельный за его пределом и по идентификатору.

use crate::fields::Item;
use ::windows::Win32::System::Variant::VARIANT;
use ::windows::Win32::UI::Accessibility::{
    IUIAutomationElement, PropertyConditionFlags, PropertyConditionFlags_IgnoreCase,
    PropertyConditionFlags_MatchSubstring, TreeScope_Descendants, UIA_AutomationIdPropertyId,
    UIA_HelpTextPropertyId, UIA_NamePropertyId,
};
use alfred_desktop::{Patterns, UiElement, UiQuery};

use super::{
    MAX_DIRECT, MAX_PATTERN_ASKS, SILENT_CODES, Uia, UiaFail, WinCache, careful, cover_of,
    element::{cached_patterns, element_of, identity, named_by_id, read_item, to_hwnd},
};

impl Uia {
    /// Элементы окна под запрос. Не больше [`MAX_ELEMENTS`] и [`FIND_BUDGET`] на обход.
    pub(crate) fn find(&self, hwnd: u64, query: &UiQuery) -> Result<Vec<UiElement>, UiaFail> {
        if let Some(found) = self.find_apart(hwnd, query) {
            return Ok(found);
        }
        let fresh = self.ensure(hwnd)?;
        let mut found = self.find_cached(query);
        // Снимок мог устареть между событием и нашим вызовом: пустой ответ проверяем заново.
        if found.is_empty() && !fresh {
            self.rebuild(hwnd)?;
            found = self.find_cached(query);
        }
        // Дерево обрезано: нужное может лежать за пределом — спрашиваем саму программу.
        if !query.name.is_empty() && self.cut() {
            let mut scratch = String::new();
            for el in self.ask(hwnd, &query.name)? {
                if query.matches(&el.name, el.role, &mut scratch)
                    && !found.iter().any(|f| f.runtime_id == el.runtime_id)
                {
                    found.push(el);
                }
            }
        }
        Ok(found)
    }

    pub(super) fn cut(&self) -> bool {
        self.cached.borrow().as_ref().is_some_and(|c| c.truncated)
    }

    /// Поиск силами самой программы: имя или `AutomationId` содержит `text`, регистр не важен.
    pub(super) fn ask(&self, hwnd: u64, text: &str) -> Result<Vec<UiElement>, UiaFail> {
        Ok(self
            .ask_raw(hwnd, text)?
            .into_iter()
            .filter_map(|el| {
                let item = read_item(&el);
                let id = identity(&el, &item)?;
                // Уже спрошено `found` раз или программа замолчала — дальше без вопросов.
                Some((item, id, el))
            })
            .enumerate()
            .map(|(found, (item, id, el))| {
                let patterns = self.patterns_for(&item, &el, found);
                element_of(&item, id, patterns)
            })
            .map(named_by_id)
            .collect())
    }

    pub(super) fn ask_raw(
        &self,
        hwnd: u64,
        text: &str,
    ) -> Result<Vec<IUIAutomationElement>, UiaFail> {
        let flags = PropertyConditionFlags(
            PropertyConditionFlags_IgnoreCase.0 | PropertyConditionFlags_MatchSubstring.0,
        );
        // Прицельный запрос обходит всё дерево: при вредном узле остаётся обычный поиск.
        if careful::allowed(hwnd) && !careful::whole(hwnd) {
            return Ok(Vec::new());
        }
        // SAFETY: `automation` и `cache` живы; условия и массив — новые объекты этого вызова.
        self.guarded(hwnd, || unsafe {
            let root = self
                .automation
                .ElementFromHandle(to_hwnd(hwnd))
                .map_err(|_| UiaFail::WindowGone)?;
            let by = |id| {
                self.automation
                    .CreatePropertyConditionEx(id, &VARIANT::from(text), flags)
                    .map_err(|_| UiaFail::Unavailable)
            };
            let or = |a: &_, b: &_| {
                self.automation
                    .CreateOrCondition(a, b)
                    .map_err(|_| UiaFail::Unavailable)
            };
            let either = or(
                &or(&by(UIA_NamePropertyId)?, &by(UIA_AutomationIdPropertyId)?)?,
                &by(UIA_HelpTextPropertyId)?,
            )?;
            let all = root
                .FindAllBuildCache(TreeScope_Descendants, &either, &self.cache)
                .map_err(|_| UiaFail::WindowGone)?;
            let len = all.Length().unwrap_or(0).min(MAX_DIRECT);
            Ok((0..len).filter_map(|i| all.GetElement(i).ok()).collect())
        })
    }

    pub(super) fn find_cached(&self, query: &UiQuery) -> Vec<UiElement> {
        let cached = self.cached.borrow();
        cached.as_ref().map_or_default(|c| self.find_in(c, query))
    }

    pub(super) fn find_in(&self, c: &WinCache, query: &UiQuery) -> Vec<UiElement> {
        let mut scratch = String::new();
        let mut found = Vec::new();
        for (i, item) in c.items.iter().enumerate() {
            if !query.matches(&item.name, item.role, &mut scratch) {
                continue;
            }
            let Some(el) = c.elements.get(i) else {
                continue;
            };
            if let Some(runtime_id) = c.id(i) {
                // Широкий поиск образцы не спрашивает: кому нужны, спросит по подписи.
                let asked = if query.name.is_empty() {
                    MAX_PATTERN_ASKS
                } else {
                    found.len()
                };
                let patterns = self.patterns_for(item, el, asked);
                found.push(element_of(item, runtime_id, patterns));
            }
        }
        // Второй ключ: у значка без имени и подсказки остаётся только `AutomationId`.
        // Две буквы есть почти в любом идентификаторе («ok» в «BookButton»).
        if found.is_empty() && !query.name.is_empty() {
            for (i, item) in c.items.iter().enumerate() {
                if !item.name.is_empty()
                    || item.automation_id.is_empty()
                    || !crate::fields::id_fits(
                        &query.name,
                        &item.automation_id,
                        item.by_class,
                        || query.matches(&item.automation_id, item.role, &mut scratch),
                    )
                    || !(query.role.is_none() || query.role == Some(item.role))
                {
                    continue;
                }
                let Some(el) = c.elements.get(i) else {
                    continue;
                };
                if let Some(runtime_id) = c.id(i) {
                    let patterns = self.patterns_for(item, el, found.len());
                    found.push(named_by_id(element_of(item, runtime_id, patterns)));
                }
            }
        }
        found
    }

    /// Образцы элемента `el` отдельным запросом; не ответил — неизвестны, пробуются все.
    pub(super) fn patterns_of(&self, el: &IUIAutomationElement) -> Patterns {
        // SAFETY: элемент и запрос кэша живые; читаются свойства этого же запроса.
        let full = match unsafe { el.BuildUpdatedCache(&self.pattern_cache) } {
            Ok(full) => full,
            // Исчезнувший элемент — только его беда; молчащую программу дальше не спрашиваем.
            Err(e) => {
                if SILENT_CODES.contains(&e.code().0.cast_unsigned()) {
                    self.mute.set(true);
                }
                return Patterns::ALL;
            }
        };
        cached_patterns(&full)
    }

    /// Образцы найденного: из памяти снимка или спросить. Когда найдено уже очень много,
    /// остальные не спрашиваются: каждый вопрос — поход в программу.
    pub(super) fn patterns_for(
        &self,
        item: &Item,
        el: &IUIAutomationElement,
        found: usize,
    ) -> Patterns {
        if let Some(known) = item.patterns.get() {
            return known;
        }
        if found >= MAX_PATTERN_ASKS || self.mute.get() {
            return Patterns::ALL;
        }
        let patterns = self.patterns_of(el);
        // Неудачный вопрос не запоминается.
        if patterns != Patterns::ALL {
            item.patterns.set(Some(patterns));
        }
        patterns
    }

    /// Взять элемент напрямую по `AutomationId`, не строя весь снимок: один поиск на стороне
    /// программы. `None` — такого нет или их несколько (неоднозначно: пусть решает обход).
    pub(crate) fn find_by_id(&self, hwnd: u64, id: &str) -> Result<Option<UiElement>, UiaFail> {
        self.sync_events();
        // Под меню и диалогом «есть в дереве» ещё не значит «можно нажать»: решает снимок.
        if !cover_of(hwnd).0.is_empty() {
            self.ensure(hwnd)?;
        }
        if self.cache_fresh(hwnd) && !self.cut() {
            let cached = self.cached.borrow();
            let Some(c) = cached.as_ref() else {
                return Ok(None);
            };
            let mut hits = c
                .items
                .iter()
                .enumerate()
                .filter(|(_, it)| *it.automation_id == *id);
            let (Some((i, item)), None) = (hits.next(), hits.next()) else {
                return Ok(None);
            };
            let Some(el) = c.elements.get(i) else {
                return Ok(None);
            };
            return Ok(c
                .id(i)
                .map(|rid| element_of(item, rid, self.patterns_for(item, el, 0))));
        }
        if careful::allowed(hwnd) && !careful::whole(hwnd) {
            return Ok(None);
        }
        // SAFETY: `automation` и `cache` живы; условие и массив — новые объекты этого вызова.
        let all = self.guarded(hwnd, || unsafe {
            let root = self
                .automation
                .ElementFromHandle(to_hwnd(hwnd))
                .map_err(|_| UiaFail::WindowGone)?;
            let cond = self
                .automation
                .CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(id))
                .map_err(|_| UiaFail::Unavailable)?;
            root.FindAllBuildCache(TreeScope_Descendants, &cond, &self.cache)
                .map_err(|_| UiaFail::WindowGone)
        })?;
        // SAFETY: `all` — живой массив.
        if unsafe { all.Length() }.unwrap_or(0) != 1 {
            return Ok(None);
        }
        // SAFETY: длина равна единице, индекс 0 существует.
        let Ok(el) = (unsafe { all.GetElement(0) }) else {
            return Ok(None);
        };
        let item = read_item(&el);
        Ok(identity(&el, &item).map(|rid| element_of(&item, rid, self.patterns_of(&el))))
    }
}
