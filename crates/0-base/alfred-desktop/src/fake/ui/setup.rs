//! Настройка поддельных рук и то, что тест потом у них спрашивает.

use super::{FakeUiHands, UiScript};
use crate::{ElementState, OpenText, UiElement, UiOp, WindowRef};

impl FakeUiHands {
    /// Пустые руки: ничего не найдётся.
    pub fn new() -> Self {
        Self::default()
    }

    /// Пункт, которого нет в окне, пока не раскрыт `parent` (меню): появляется после
    /// `UiOp::Expand(true)` над ним и исчезает после `Expand(false)`.
    pub fn reveal_on_expand(&self, parent: &[i32], el: UiElement, script: UiScript) -> &Self {
        self.lock().hidden.push((parent.into(), el, script));
        self
    }

    /// Кнопка с этим именем, нажатая через образец, забирает набор себе.
    pub fn steals_input(&self, name: &str, at: crate::InputAt) -> &Self {
        self.lock().thief = Some((name.into(), at));
        self
    }

    /// Где стоит ввод сейчас.
    pub fn set_input(&self, at: crate::InputAt) -> &Self {
        self.lock().input = at;
        self
    }

    /// Ввод возвращается по первой просьбе, без `Esc`.
    pub fn gives_input_back(&self) -> &Self {
        self.lock().gives_back = true;
        self
    }

    /// Разрешить нажимать сообщением окну; нажатые точки отдаёт [`Self::tapped`].
    pub fn allow_tap(&self) -> &Self {
        self.lock().tapped = Some(Vec::new());
        self
    }

    /// Точки, нажатые сообщением окну.
    pub fn tapped(&self) -> Vec<(i32, i32)> {
        self.lock().tapped.clone().unwrap_or_default()
    }

    /// Разрешить водить мышью; пройденный путь отдаёт [`Self::dragged`].
    pub fn allow_drag(&self) -> &Self {
        self.lock().dragged = Some(Vec::new());
        self
    }

    /// Точки, по которым провели мышью.
    pub fn dragged(&self) -> Vec<(i32, i32)> {
        self.lock().dragged.clone().unwrap_or_default()
    }

    /// Следующая работа свободной мыши оборвётся с этими словами.
    pub fn halt_mouse(&self, why: &'static str) -> &Self {
        self.lock().halted = Some(why);
        self
    }

    /// Что сделала свободная мышь, по порядку. Ездит она там же, где разрешено [`Self::allow_drag`].
    pub fn moused(&self) -> Vec<super::Moused> {
        self.lock().moused.clone()
    }

    /// Что отдаст `open_text` для окна.
    pub fn set_open_text(&self, window: WindowRef, text: OpenText) -> &Self {
        self.lock().opened = Some((window, text));
        self
    }

    /// Текст в окне можно менять: `field_text` отдаёт его, набор на столе `desk` и `delete` ложатся
    /// в выделенный кусок.
    pub fn set_field(&self, desk: crate::FakeDesktop, window: WindowRef, text: &str) -> &Self {
        self.lock().field = Some(crate::fake::field::FakeField::new(desk, window, text));
        self
    }

    /// Что программа делает по `Ctrl+N`. Без этого вызова даёт чистый лист в том же окне.
    pub fn on_new_sheet(&self, new: crate::fake::field::NewSheet) -> &Self {
        self.lock().new_sheet = new;
        self
    }

    /// Листы, оставленные позади: их текст никто не трогал.
    pub fn sheets_behind(&self) -> Vec<String> {
        let s = self.lock();
        s.field
            .as_ref()
            .map_or_else(Vec::new, crate::fake::field::FakeField::behind)
    }

    /// Прежний текст программа вернёт на пустой лист только после `reads` чтений.
    pub fn field_comes_after(&self, reads: usize, text: &str) -> &Self {
        if let Some(field) = self.lock().field.as_mut() {
            field.comes_after(reads, text);
        }
        self
    }

    /// Прежний текст в поле длиннее, чем рука читает целиком.
    pub fn field_too_long(&self) -> &Self {
        if let Some(field) = self.lock().field.as_mut() {
            field.too_long();
        }
        self
    }

    /// Хозяин сам поменял текст поля.
    pub fn rewrite_field(&self, text: &str) -> &Self {
        if let Some(field) = self.lock().field.as_mut() {
            field.rewrite(text);
        }
        self
    }

    /// Страница ещё собирается: следующие `reads` раз `open_text` отдаст только `chars` знаков.
    pub fn open_half(&self, reads: usize, chars: usize) -> &Self {
        let mut s = self.lock();
        s.half_open = (s.open_calls + reads, chars);
        self
    }

    /// Уже добавленный элемент лежит в рамке документа, но внутри документа его нет.
    pub fn set_over(&self, runtime_id: &[i32]) -> &Self {
        self.lock().over.push(runtime_id.into());
        self
    }

    /// Элемент всплывшего окна: приходит вместе с окном и лежит в рамке документа, но внутри
    /// документа его нет.
    pub fn add_over(&self, el: UiElement) -> &Self {
        let mut s = self.lock();
        s.over.push(el.runtime_id.clone());
        s.elements.push((el, UiScript::Done));
        self
    }

    /// Элемент страницы, до которого надо пролистать: его место за её краем, а в дереве он внутри неё.
    pub fn add_below(&self, el: UiElement) -> &Self {
        let mut s = self.lock();
        s.below.push(el.runtime_id.clone());
        s.elements.push((el, UiScript::Done));
        self
    }

    /// Программа не отвечает, что у неё внутри элемента и что вне страниц.
    pub fn go_deaf(&self) -> &Self {
        self.go_deaf_after(0)
    }

    /// То же, но сначала `times` раз ответит, что у неё вне страниц.
    pub fn go_deaf_after(&self, times: usize) -> &Self {
        self.lock().hears = Some(times);
        self
    }

    /// Из какого документа последний раз спросили открытый текст.
    pub fn open_from(&self) -> Option<Box<[i32]>> {
        self.lock().open_from.clone()
    }

    /// Сколько раз спрашивали открытый текст.
    pub fn open_calls(&self) -> usize {
        self.lock().open_calls
    }

    /// Задать содержимое окна для `content`.
    pub fn set_content(&self, content: crate::Content) -> &Self {
        self.lock().content = Some(content);
        self
    }

    /// Задать свойства для `properties`.
    pub fn set_properties(&self, properties: crate::Properties) -> &Self {
        self.lock().properties = Some(properties);
        self
    }

    /// Сколько раз спрашивали содержимое окна.
    pub fn content_calls(&self) -> usize {
        self.lock().content_calls
    }

    /// Поиск без имени отдаёт образцы неизвестными ([`Patterns::ALL`]).
    pub fn wide_find_without_patterns(&self) -> &Self {
        self.lock().wide_without_patterns = true;
        self
    }

    /// Элемент, которого нет, пока окно не спросят `finds` раз.
    pub fn add_late(&self, finds: usize, el: UiElement, script: UiScript) -> &Self {
        self.lock().late.push((finds, el, script));
        self
    }

    /// Добавить элемент с поведением нажатия.
    pub fn add(&self, el: UiElement, script: UiScript) -> &Self {
        self.lock().elements.push((el, script));
        self
    }

    /// Задать значение поля в фокусе: так «прочитанный» текст попадает в проверку набора.
    pub fn set_focused_value(&self, value: &str) -> &Self {
        self.lock().focused = Some(value.into());
        self
    }

    /// Поставить фокус на поле пароля.
    pub fn set_focused_password(&self, on: bool) -> &Self {
        self.lock().focused_password = on;
        self
    }

    /// Страница ушла: элементов в окне больше нет.
    pub fn clear(&self) -> &Self {
        self.lock().elements.clear();
        self
    }

    /// Задать вопрос внутри окна: его надписи и кнопки отдаёт `dialog_in_focus`.
    pub fn set_dialog_in_focus(&self, items: &[(&str, crate::UiRole)]) -> &Self {
        self.lock().dialog = Some(
            items
                .iter()
                .map(|&(name, role)| crate::Focused {
                    name: name.into(),
                    role,
                })
                .collect(),
        );
        self
    }

    /// Задать `runtime_id` элемента в фокусе для `focused_runtime_id`.
    pub fn set_focused_runtime_id(&self, rid: &[i32]) -> &Self {
        self.lock().focused_rid = Some(rid.into());
        self
    }

    /// Поставить фокус в ячейку таблицы.
    pub fn set_focused_cell(&self, on: bool) -> &Self {
        self.lock().focused_cell = on;
        self
    }

    /// Набор на столе `desk` открывает ячейку для правки: фокус уходит из неё в строку набора.
    pub fn opens_cell_in(&self, desk: &'static crate::FakeDesktop) -> &Self {
        self.lock().edits_in = Some(desk);
        self
    }

    /// Поля берут набор со стола `desk`: он ложится туда, где курсор, а курсор ставит `UiOp::Focus`.
    pub fn types_from(&self, desk: &'static crate::FakeDesktop) -> &Self {
        self.lock().types = Some((desk, desk.typed().len()));
        self
    }

    /// Задать элемент в фокусе для `focused_element`.
    pub fn set_focused_element(&self, name: &str, role: crate::UiRole) -> &Self {
        self.lock().focused_el = Some(crate::Focused {
            name: name.into(),
            role,
        });
        self
    }

    /// Элементы окна не читаются, и настоящие руки назвали бы причиной `why`: оно работает от
    /// администратора или это личное окно самого Альфреда.
    pub fn refuse(&self, why: &'static str) -> &Self {
        self.lock().refuses = Some(why);
        self
    }

    /// Разрешить отправку горячих клавиш (по умолчанию руки их не умеют, как и настоящие без Windows).
    pub fn allow_keys(&self) -> &Self {
        self.lock().keys_on = true;
        self
    }

    /// Элементы, которые появляются по одному на каждое сочетание клавиш: последний добавленный
    /// первым, как закрытые вкладки. Появившаяся вкладка сразу открыта,
    /// а поле ввода забирает курсор.
    pub fn bring_on_key(&self, el: UiElement, script: UiScript) -> &Self {
        self.lock().by_key.push((el, script));
        self
    }

    /// Отправленные сочетания клавиш по порядку.
    pub fn sent_keys(&self) -> Vec<Box<str>> {
        self.lock().keys.clone()
    }

    /// Задать состояние элемента (например, флажок уже включён).
    pub fn set_state(&self, runtime_id: &[i32], state: ElementState) -> &Self {
        let mut s = self.lock();
        s.props.retain(|(id, _)| **id != *runtime_id);
        s.props.push((runtime_id.into(), state));
        self
    }

    /// Состояние элемента сейчас.
    pub fn state_of(&self, runtime_id: &[i32]) -> Option<ElementState> {
        let mut s = self.lock();
        s.settle();
        s.props
            .iter()
            .find(|(id, _)| **id == *runtime_id)
            .map(|(_, st)| st.clone())
    }

    /// Поля слушают только клавиатуру: `UiOp::SetValue` отказывает.
    pub fn keyboard_only(&self) -> &Self {
        self.lock().keyboard_only = true;
        self
    }

    /// Фокус полям не ставится (`UiOp::Focus` отказывает): его даёт только щелчок.
    pub fn click_only(&self) -> &Self {
        self.lock().click_only = true;
        self
    }

    /// Программа игнорирует действия: вызов проходит, состояние не меняется.
    pub fn ignore_ops(&self) -> &Self {
        self.lock().ignore_ops = true;
        self
    }

    /// Универсальные действия по порядку.
    pub fn ops(&self) -> Vec<(Box<[i32]>, UiOp)> {
        self.lock().ops.clone()
    }

    /// Сколько раз вызывали обычный поиск.
    pub fn find_calls(&self) -> usize {
        self.lock().find_calls
    }

    /// Сколько раз спрашивали окно без его страниц.
    pub fn outside_calls(&self) -> usize {
        self.lock().outside_calls
    }

    /// Сколько раз обходили часть окна целиком: на большой странице это сотни миллисекунд.
    pub fn inside_calls(&self) -> usize {
        self.lock().inside_calls
    }

    /// Сколько раз брали элемент напрямую по `AutomationId`.
    pub fn id_calls(&self) -> usize {
        self.lock().id_calls
    }

    /// События хода: `true` — включены, `false` — выключены, по порядку.
    pub fn turn_log(&self) -> Vec<bool> {
        self.lock().turn_log.clone()
    }

    /// Идентификаторы нажатых элементов по порядку.
    pub fn invoked(&self) -> Vec<Box<[i32]>> {
        self.lock().invoked.clone()
    }

    /// Последний записанный в элемент текст.
    pub fn text_of(&self, runtime_id: &[i32]) -> Option<Box<str>> {
        let s = self.lock();
        s.texts
            .iter()
            .rev()
            .find(|(id, _)| **id == *runtime_id)
            .map(|(_, t)| t.clone())
    }
}
