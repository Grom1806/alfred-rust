//! Поддельные руки внутри окон: дерево элементов и сценарий ответов.

use super::{
    DesktopError, Duration, InvokeOutcome, Mutex, MutexGuard, PoisonError, UiElement, UiOp,
    WindowRef,
};
use crate::{ElementState, OpenText};

mod hands;
mod setup;

/// Одна работа свободной мыши: что, с какими клавишами и по каким точкам экрана.
pub type Moused = (alfred_domain::MouseDo, alfred_domain::Held, Vec<(i32, i32)>);

/// Что случится с поддельным элементом при нажатии.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiScript {
    /// Нажатие проходит сразу.
    Done,
    /// Нажатие виснет (как «Сохранить изменения?»): вернётся `TimedOut` ровно через срок.
    Blocks,
    /// Нажатие проходит, но открывается диалог с заголовком такой длины.
    OpensDialog {
        /// Длина заголовка диалога.
        title_len: usize,
    },
    /// Нажатие проходит, и элемент с этим последним числом идентификатора исчезает (вкладка).
    Removes(i32),
}

#[derive(Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // независимые настройки подделки
pub(super) struct UiState {
    /// Путь мыши; `None`: мышью здесь не водят (см. `allow_drag`).
    dragged: Option<Vec<(i32, i32)>>,
    /// Что делала свободная мышь.
    moused: Vec<Moused>,
    /// Чем кончится следующая работа свободной мыши, если не удачей.
    halted: Option<&'static str>,
    /// Нажатия сообщением; `None`: окно их не берёт (см. `allow_tap`).
    tapped: Option<Vec<(i32, i32)>>,
    elements: Vec<(UiElement, UiScript)>,
    invoked: Vec<Box<[i32]>>,
    texts: Vec<(Box<[i32]>, Box<str>)>,
    /// Что отдаёт поле в фокусе (`None` — прочитать нельзя).
    focused: Option<Box<str>>,
    /// Элемент в фокусе для `focused_element`.
    focused_el: Option<crate::Focused>,
    /// В фокусе поле пароля.
    focused_password: bool,
    /// Вопрос внутри окна вокруг фокуса для `dialog_in_focus`.
    dialog: Option<Vec<crate::Focused>>,
    /// `runtime_id` элемента в фокусе для `focused_runtime_id`.
    focused_rid: Option<Box<[i32]>>,
    /// Фокус в ячейке таблицы.
    focused_cell: bool,
    /// Набранное на этом столе открывает ячейку для правки, пока её не закрепит `Enter`.
    edits_in: Option<&'static super::FakeDesktop>,
    /// Стол, набор на котором попадает в поле с курсором, и сколько на нём уже было набрано, когда
    /// курсор туда встал (см. `FakeUiHands::types_from`).
    types: Option<(&'static super::FakeDesktop, usize)>,
    /// Куда идёт набор, и какая кнопка, нажатая через образец, забирает его себе.
    input: crate::InputAt,
    thief: Option<(Box<str>, crate::InputAt)>,
    /// Ввод возвращается по первой просьбе, без `Esc`.
    gives_back: bool,
    /// Чем окно отказывает в чтении (`FakeUiHands::refuse`).
    refuses: Option<&'static str>,
    /// Горячие клавиши включены (`FakeUiHands::allow_keys`).
    keys_on: bool,
    /// Отправленные сочетания по порядку.
    keys: Vec<Box<str>>,
    /// Что появится по одному после каждого сочетания (закрытые вкладки).
    by_key: Vec<(UiElement, UiScript)>,
    /// Состояние элементов (переключатель, выбор, значение): меняется универсальными действиями.
    props: Vec<(Box<[i32]>, ElementState)>,
    /// Универсальные действия по порядку.
    ops: Vec<(Box<[i32]>, UiOp)>,
    /// Состояние не меняется, хотя вызов «прошёл» (программа проигнорировала).
    ignore_ops: bool,
    /// Поля не принимают значение напрямую, только с клавиатуры.
    keyboard_only: bool,
    /// Фокус через образец не ставится: только щелчком.
    click_only: bool,
    /// Широкий поиск (без имени) не знает образцов, как настоящий.
    wide_without_patterns: bool,
    /// Сколько раз спрашивали поиск, поиск по `AutomationId`, окно без его страниц и часть окна.
    find_calls: usize,
    id_calls: usize,
    outside_calls: usize,
    inside_calls: usize,
    /// События хода включались и выключались по порядку.
    turn_log: Vec<bool>,
    /// Что отдаёт `content` (`None` — окно ничего не отдаёт).
    content: Option<crate::Content>,
    /// Что отдаёт `properties` (`None` — не умеет).
    properties: Option<crate::Properties>,
    /// Сколько раз спрашивали содержимое.
    content_calls: usize,
    /// Что отдаёт `open_text` и сколько раз спрашивали.
    opened: Option<(WindowRef, OpenText)>,
    open_calls: usize,
    /// До какого вопроса страница отдаёт только первые знаки и сколько их.
    half_open: (usize, usize),
    /// Из какого документа спросили последний открытый текст.
    open_from: Option<Box<[i32]>>,
    /// Поле, которое меняют по кусочкам (`FakeUiHands::set_field`).
    field: Option<super::field::FakeField>,
    /// Что программа делает по `Ctrl+N`.
    new_sheet: super::field::NewSheet,
    /// Лежат поверх документа, но ему не принадлежат (см. `add_over`).
    over: Vec<Box<[i32]>>,
    /// Лежат внутри страницы, хотя место у них за её краем (см. `add_below`).
    below: Vec<Box<[i32]>>,
    /// Сколько раз программа ещё скажет, что у неё вне страниц. Дальше не отвечает ни на это, ни на
    /// «что внутри».
    hears: Option<usize>,
    /// Скрытые пункты: (кто раскрывает, пункт). Появляются при раскрытии, исчезают при сворачивании.
    hidden: Vec<(Box<[i32]>, UiElement, UiScript)>,
    /// Элементы, которые появятся после стольких поисков (диалог и вкладка открываются не сразу).
    late: Vec<(usize, UiElement, UiScript)>,
}

impl UiState {
    fn deaf(&self) -> bool {
        self.hears.is_some_and(|times| self.outside_calls >= times)
    }

    /// Всё, что лежит внутри `el`.
    fn within(&self, el: &UiElement) -> Result<Vec<UiElement>, DesktopError> {
        let (Some(area), false) = (el.rect, self.deaf()) else {
            return Err(DesktopError::ElementGone);
        };
        let holds = |r: crate::UiRect| {
            r.left >= area.left
                && r.top >= area.top
                && r.right <= area.right
                && r.bottom <= area.bottom
        };
        let all = self.elements.iter().map(|(e, _)| e);
        Ok(all
            .filter(|e| e.runtime_id != el.runtime_id && !self.over.contains(&e.runtime_id))
            .filter(|e| e.rect.is_some_and(holds))
            .cloned()
            .collect())
    }

    /// Набранное с тех пор, как курсор встал в поле, уже стоит в нём.
    fn settle(&mut self) {
        let (Some((desk, from)), Some(id)) = (self.types, self.focused_rid.clone()) else {
            return;
        };
        let text = desk.typed().get(from..).unwrap_or_default().concat();
        if let Some((_, state)) = self.props.iter_mut().find(|(p, _)| *p == id)
            && !text.is_empty()
        {
            state.value = Some(text.into());
        }
    }

    /// Окно спросили ещё раз: приходит то, что появляется не сразу.
    fn looked(&mut self) {
        let asked = self.find_calls + self.outside_calls;
        let (due, late): (Vec<_>, Vec<_>) = self.late.drain(..).partition(|(n, ..)| *n < asked);
        self.late = late;
        self.elements
            .extend(due.into_iter().map(|(_, e, s)| (e, s)));
    }

    /// Лежит ли элемент с этим номером внутри страницы: в рамке документа, но не всплыл поверх неё.
    fn in_document(&self, i: usize) -> bool {
        let (e, _) = &self.elements[i];
        if self.below.contains(&e.runtime_id) {
            return true;
        }
        let Some(r) = e.rect.filter(|_| !self.over.contains(&e.runtime_id)) else {
            return false;
        };
        self.elements.iter().enumerate().any(|(j, (d, _))| {
            // Из двух документов в одной рамке внешний тот, что стоит в дереве раньше.
            let outer =
                d.role == crate::UiRole::Document && (e.role != crate::UiRole::Document || j < i);
            outer
                && d.rect.is_some_and(|a| {
                    r.left >= a.left && r.top >= a.top && r.right <= a.right && r.bottom <= a.bottom
                })
        })
    }
}

/// Поддельные руки: элементы и их поведение задаются заранее, окно не проверяется.
#[derive(Debug, Default)]
pub struct FakeUiHands {
    state: Mutex<UiState>,
}

impl FakeUiHands {
    fn lock(&self) -> MutexGuard<'_, UiState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Общая часть нажатия и записи: найти сценарий, отработать его. Мьютекс на время
    /// «зависания» не держим, чтобы другие вызовы шли (как с настоящим фоновым потоком).
    fn run_script(
        &self,
        el: &UiElement,
        deadline: Duration,
        record: impl FnOnce(&mut UiState),
    ) -> Result<InvokeOutcome, DesktopError> {
        let script = {
            let mut s = self.lock();
            let script = s
                .elements
                .iter()
                .find(|(e, _)| e.runtime_id == el.runtime_id)
                .map(|(_, sc)| *sc)
                .ok_or(DesktopError::ElementGone)?;
            record(&mut s);
            script
        };
        match script {
            UiScript::Done => Ok(InvokeOutcome::Done),
            UiScript::Removes(id) => {
                self.lock()
                    .elements
                    .retain(|(e, _)| e.runtime_id.last() != Some(&id));
                Ok(InvokeOutcome::Done)
            }
            UiScript::OpensDialog { title_len } => Ok(InvokeOutcome::DialogOpened { title_len }),
            UiScript::Blocks => {
                std::thread::sleep(deadline);
                Ok(InvokeOutcome::TimedOut)
            }
        }
    }
}
