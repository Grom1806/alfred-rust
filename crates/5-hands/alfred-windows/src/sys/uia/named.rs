//! Нужное по имени на большой странице: ищет сама программа, всё окно ради этого не читается.
//!
//! Перед нажатием ссылки в статье снимок окна занимал 0,78 с из 1,39 на весь шаг (24.12, Chrome).

use core::sync::atomic::Ordering;
use std::time::Instant;

use ::windows::Win32::System::Variant::VARIANT;
use ::windows::Win32::UI::Accessibility::{
    IUIAutomationCondition, PropertyConditionFlags, PropertyConditionFlags_IgnoreCase,
    PropertyConditionFlags_MatchSubstring, TreeScope_Descendants, UIA_HelpTextPropertyId,
    UIA_NamePropertyId,
};
use alfred_desktop::{UiElement, UiQuery};

use super::element::{cached_patterns, listed, to_hwnd};
use super::outside::part_of;
use super::{APART, Uia, UiaFail, cover_of, fail};
use crate::fields::key_word;

impl Uia {
    /// Элементы под запрос, если их можно взять без снимка: в окне, чью страницу уже читали отдельно
    /// (см. [`Self::in_view`]). `None`: решает снимок.
    pub(super) fn find_apart(&self, hwnd: u64, query: &UiQuery) -> Option<Vec<UiElement>> {
        self.sync_events();
        if APART.load(Ordering::Acquire) != hwnd || self.cache_fresh(hwnd) {
            return None;
        }
        self.ask_named(hwnd, query)
    }

    /// То же, что нашлось бы по имени в снимке, но отбирает сама программа. `None`: не нашлось, решает
    /// снимок: у безымянного значка он смотрит ещё и на `AutomationId`.
    fn ask_named(&self, hwnd: u64, query: &UiQuery) -> Option<Vec<UiElement>> {
        let word = key_word(&query.name)?;
        let cover = cover_of(hwnd);
        // Под меню и диалогом «есть в дереве» ещё не значит «можно нажать».
        if !cover.0.is_empty() || cover.1 {
            return None;
        }
        let elements = self.guarded_by_nodes(hwnd, |skips| {
            // Отбор обходит всё дерево: вредный узел ему не миновать.
            if !skips.is_empty() {
                return Err(UiaFail::Unsupported);
            }
            let wanted = self.with_word(word).map_err(|e| fail(&e))?;
            // SAFETY: `automation`, условие и `named_cache` живы; мёртвый HWND даёт ошибку.
            let all = unsafe {
                self.automation
                    .ElementFromHandle(to_hwnd(hwnd))
                    .and_then(|root| {
                        root.FindAllBuildCache(TreeScope_Descendants, &wanted, &self.named_cache)
                    })
            };
            all.map(|all| listed(&all)).map_err(|e| fail(&e))
        });
        let part = part_of(hwnd, elements.ok()?, cover).ok()?;
        for (item, el) in part.items.iter().zip(&part.elements) {
            item.patterns.set(Some(cached_patterns(el)));
        }
        let found = self.find_in(&part, query);
        *self.named.borrow_mut() = Some(part);
        (!found.is_empty()).then_some(found)
    }

    /// Условие «в имени или подсказке есть это слово» среди тех же узлов, что и у чтения целиком.
    /// Имена с `&` берутся все: снимок его пропускает, а программа сравнивает буквы как есть.
    fn with_word(&self, word: &str) -> ::windows::core::Result<IUIAutomationCondition> {
        let flags = PropertyConditionFlags(
            PropertyConditionFlags_IgnoreCase.0 | PropertyConditionFlags_MatchSubstring.0,
        );
        // SAFETY: `automation` жив; условия принадлежат этому вызову.
        unsafe {
            let or = |a: &_, b: &_| self.automation.CreateOrCondition(a, b);
            let has = |id, text: &str| {
                self.automation
                    .CreatePropertyConditionEx(id, &VARIANT::from(text), flags)
            };
            let hit = |id| or(&has(id, word)?, &has(id, "&")?);
            let either = or(&hit(UIA_NamePropertyId)?, &hit(UIA_HelpTextPropertyId)?)?;
            self.automation
                .CreateAndCondition(&self.automation.ControlViewCondition()?, &either)
        }
    }

    /// Для замера `--bench-ui`: одно ли и то же видно при чтении целиком и при чтении куска, и сколько
    /// стоит то и другое. Только числа: ни имён, ни текста окна.
    pub(crate) fn compared(&self, hwnd: u64) -> String {
        format!(
            "сверка чтений: {}{}",
            self.compare_inside(hwnd),
            self.compare_named(hwnd)
        )
    }

    /// То же ли находит программа по имени сама, что и снимок. Берутся имена кнопок и полей окна.
    fn compare_named(&self, hwnd: u64) -> String {
        /// Столько имён, ровно по всему окну.
        const NAMES: usize = 40;
        let started = Instant::now();
        if self.rebuild(hwnd).is_err() {
            return "; по имени: сравнить нечего".to_owned();
        }
        let whole = started.elapsed().as_millis();
        let queries: Vec<UiQuery> = self.cached.borrow().as_ref().map_or_default(|c| {
            let named = c.items.iter().filter(|i| i.role.is_control());
            named
                .map(|i| UiQuery::new(&i.name, None))
                .filter(|q| key_word(&q.name).is_some())
                .collect()
        });
        let ids =
            |all: &[UiElement]| -> Vec<_> { all.iter().map(|e| e.runtime_id.clone()).collect() };
        let (mut same, mut missed, mut took) = (0, 0, Vec::new());
        for query in queries.iter().step_by(queries.len().div_ceil(NAMES).max(1)) {
            let ready = self.find_cached(query);
            let started = Instant::now();
            let found = self.ask_named(hwnd, query);
            took.push(started.elapsed().as_millis());
            missed += usize::from(found.is_none());
            same += usize::from(found.is_some_and(|found| ids(&found) == ids(&ready)));
        }
        took.sort_unstable();
        let middle = took.get(took.len() / 2).copied().unwrap_or_default();
        let most = took.last().copied().unwrap_or_default();
        format!(
            "; по имени: из {} то же, что в снимке, {same}, не нашлось {missed}; середина {middle} мс, \
             дольше всего {most} мс, снимок {whole} мс",
            took.len()
        )
    }
}
