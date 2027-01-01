//! Что лежит внутри одного элемента: страница внутри окна браузера, вся или только видимое.

use core::sync::atomic::Ordering;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

use ::windows::Win32::System::Variant::VARIANT;
use ::windows::Win32::UI::Accessibility::{
    IUIAutomationCondition, IUIAutomationElement, TreeScope_Descendants, UIA_CONTROLTYPE_ID,
    UIA_ComboBoxControlTypeId, UIA_ControlTypePropertyId, UIA_EditControlTypeId,
    UIA_IsOffscreenPropertyId,
};
use alfred_desktop::{Patterns, UiElement, UiRect, UiRole};

use super::element::{element_of, identity, listed, read_items, runtime_id};
use super::outside::part_of;
use super::{APART, MAX_ANCESTORS, Uia, UiaFail, cover_of, fail};

/// Старше этого снимок окна о странице не спрашивают, а вне хода и не держат.
pub(super) const RECENT: Duration = Duration::from_secs(2);

type Id = Box<[i32]>;

fn described(all: &[IUIAutomationElement]) -> Vec<UiElement> {
    let items = read_items(all);
    items
        .iter()
        .zip(all)
        .filter_map(|(item, el)| Some(element_of(item, identity(el, item)?, Patterns::ALL)))
        .collect()
}

impl Uia {
    /// Что лежит внутри `el` по дереву программы, а не по рамке: всплывшее поверх страницы окно
    /// лежит в её рамке, но не внутри неё.
    pub(crate) fn inside(&self, hwnd: u64, el: &UiElement) -> Result<Vec<UiElement>, UiaFail> {
        let root = self.locate_known(hwnd, el)?;
        self.guarded_by_nodes(hwnd, |skips| {
            if !skips.is_empty() {
                return self
                    .walked(root.clone(), skips)
                    .map(|(all, _)| described(&all));
            }
            if let Some(ready) = self.inside_snapshot(hwnd, &root) {
                return Ok(ready);
            }
            self.descendants_of(&root)
                .map(|all| described(&listed(&all)))
        })
    }

    /// Что внутри `el` видно сейчас, и все его поля ввода: отбирает сама программа, и лишнее к нам не
    /// едет. Статья на 4800 мест так отдаётся за 0,3 с вместо двух (24.12, Chrome).
    pub(crate) fn in_view(&self, hwnd: u64, el: &UiElement) -> Result<Vec<UiElement>, UiaFail> {
        let root = self.locate_known(hwnd, el)?;
        let cover = cover_of(hwnd);
        let elements = self.guarded_by_nodes(hwnd, |skips| {
            // Отбор обходит всё дерево: вредный узел ему не миновать.
            if !skips.is_empty() {
                return Err(UiaFail::Unsupported);
            }
            let wanted = self.seen_or_typed().map_err(|e| fail(&e))?;
            // SAFETY: `root`, условие и `cache` живы.
            let all =
                unsafe { root.FindAllBuildCache(TreeScope_Descendants, &wanted, &self.cache) };
            all.map(|all| listed(&all)).map_err(|e| fail(&e))
        })?;
        let part = part_of(hwnd, elements, cover)?;
        let found = part.everything();
        *self.in_view.borrow_mut() = Some(part);
        APART.store(hwnd, Ordering::Release);
        Ok(found)
    }

    /// Условие «на экране или поле ввода» среди тех же узлов, что и у чтения целиком.
    fn seen_or_typed(&self) -> ::windows::core::Result<IUIAutomationCondition> {
        // SAFETY: `automation` жив; условия принадлежат этому вызову.
        unsafe {
            let is = |id, value: &VARIANT| self.automation.CreatePropertyCondition(id, value);
            let kind = |t: UIA_CONTROLTYPE_ID| is(UIA_ControlTypePropertyId, &VARIANT::from(t.0));
            let either = |a: &_, b: &_| self.automation.CreateOrCondition(a, b);
            let typed = either(
                &kind(UIA_EditControlTypeId)?,
                &kind(UIA_ComboBoxControlTypeId)?,
            )?;
            let on_screen = is(UIA_IsOffscreenPropertyId, &VARIANT::from(false))?;
            self.automation.CreateAndCondition(
                &self.automation.ControlViewCondition()?,
                &either(&on_screen, &typed)?,
            )
        }
    }

    /// То же из снимка окна, построенного только что: статью на пять тысяч элементов программа
    /// второй раз читала бы почти секунду. Потомки стоят в снимке подряд сразу за самим элементом,
    /// поэтому живьём спрашиваются только первый и последний из них. `None`: снимок с окном не
    /// сошёлся, и страницу надо спросить заново.
    fn inside_snapshot(&self, hwnd: u64, root: &IUIAutomationElement) -> Option<Vec<UiElement>> {
        let (first, lasts) = self.edges(root).ok()?;
        let cached = self.cached.borrow();
        let c = cached
            .as_ref()
            .filter(|c| c.hwnd == hwnd && !c.stale && !c.truncated && c.at.elapsed() < RECENT)?;
        let own = runtime_id(root)?;
        let at = (0..c.drawn_from).find(|&i| c.id(i).as_ref() == Some(&own))?;
        let Some(first) = first else {
            return Some(Vec::new());
        };
        let ids: Vec<Option<Id>> = (at + 1..c.drawn_from).map(|i| c.id(i)).collect();
        if ids.first()?.as_ref() != Some(&first) {
            return None;
        }
        // Самого глубокого в снимке могло не быть: тогда граница по тому, кто над ним.
        let end = lasts
            .iter()
            .rev()
            .find_map(|last| ids.iter().rposition(|id| id.as_ref() == Some(last)))?;
        let found = ids.into_iter().take(end + 1).zip(&c.items[at + 1..]);
        Some(
            found
                .filter_map(|(id, item)| Some(element_of(item, id?, Patterns::ALL)))
                .collect(),
        )
    }

    /// Первый потомок элемента и цепочка последних до самого глубокого, спрошенные сейчас.
    fn edges(&self, root: &IUIAutomationElement) -> Result<(Option<Id>, Vec<Id>), UiaFail> {
        // Пустой ответ при успешном коде значит «никого нет».
        let found = |r: ::windows::core::Result<IUIAutomationElement>| match r {
            Ok(el) => Ok(Some(el)),
            Err(e) if e.code().is_ok() => Ok(None),
            Err(e) => Err(fail(&e)),
        };
        // SAFETY: `automation` и `root` живы, обходчик и элементы на нашем владении.
        unsafe {
            let walker = self.automation.ControlViewWalker().map_err(|e| fail(&e))?;
            let Some(first) = found(walker.GetFirstChildElement(root))? else {
                return Ok((None, Vec::new()));
            };
            let first = runtime_id(&first).ok_or(UiaFail::Unsupported)?;
            let (mut lasts, mut el) = (Vec::new(), root.clone());
            for _ in 0..MAX_ANCESTORS {
                let Some(last) = found(walker.GetLastChildElement(&el))? else {
                    return Ok((Some(first), lasts));
                };
                lasts.extend(runtime_id(&last));
                el = last;
            }
        }
        // Глубже не бывает: дерево сейчас меняется.
        Err(UiaFail::Unsupported)
    }

    /// Для замера `--bench-ui`: одно ли и то же внутри самого большого документа окна из снимка и
    /// при новом чтении, и сколько это занимает. Имён в строке нет.
    pub(super) fn compare_inside(&self, hwnd: u64) -> String {
        let nothing = "внутри документа: сравнить нечего".to_owned();
        if self.rebuild(hwnd).is_err() {
            return nothing;
        }
        let area = |r: UiRect| {
            i64::from(r.right.saturating_sub(r.left)) * i64::from(r.bottom.saturating_sub(r.top))
        };
        let root = self.cached.borrow().as_ref().and_then(|c| {
            let documents = (0..c.drawn_from).filter(|&i| c.items[i].role == UiRole::Document);
            let largest = documents.max_by_key(|&i| c.items[i].rect.map_or(0, area))?;
            Some(c.elements[largest].clone())
        });
        let Some(root) = root else {
            return nothing;
        };
        let started = Instant::now();
        let ready = self.inside_snapshot(hwnd, &root);
        let fast = started.elapsed().as_millis();
        let started = Instant::now();
        let asked = self
            .descendants_of(&root)
            .map(|all| described(&listed(&all)));
        let slow = started.elapsed().as_millis();
        let mut line = "внутри документа: из снимка ".to_owned();
        let (Some(ready), Ok(asked)) = (ready, asked) else {
            line.push_str("не вышло");
            return line;
        };
        let same = ready.iter().zip(&asked);
        let differ = same.filter(|(a, b)| a.runtime_id != b.runtime_id).count();
        let _ = write!(
            line,
            "{} за {fast} мс, заново {} за {slow} мс, не на своём месте {differ}",
            ready.len(),
            asked.len()
        );
        line
    }
}
