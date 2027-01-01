//! Снимок поддерева окна одним чтением: сырьё для карт программ (`alfred-app-maps`).
//!
//! Только чтение: ничего не нажимается и меню не раскрываются. Значения полей и
//! содержимое документов в снимок попадать не должны; поле [`RawNode::value`] есть лишь
//! затем, чтобы ленивый поставщик не мог «случайно» протащить его дальше: потребитель его выбрасывает.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use alfred_domain::WindowRef;

use crate::{DesktopError, UiRole, Via};

/// Пределы одного снимка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotLimits {
    /// Больше узлов не читать.
    pub max_nodes: usize,
    /// Глубже этого уровня узлы не нужны.
    pub max_depth: usize,
}

/// Узел снимка. Список идёт в порядке обхода «в глубину»: родитель всегда раньше потомков.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawNode {
    /// Имя элемента как отдала программа.
    pub name: Box<str>,
    /// Вид элемента.
    pub role: UiRole,
    /// Горячая клавиша (`AcceleratorKey`), например `Ctrl+Shift+S`.
    pub accelerator: Option<Box<str>>,
    /// Клавиша доступа (`AccessKey`), например `Alt+F`.
    pub access_key: Option<Box<str>>,
    /// `AutomationId` элемента: по нему карта потом берёт элемент напрямую.
    pub automation_id: Option<Box<str>>,
    /// Индекс родителя в этом же списке; `None` — прямой потомок корня окна.
    pub parent: Option<u32>,
    /// Значение поля. Настоящие поставщики его не читают; потребитель выбрасывает.
    pub value: Option<Box<str>>,
    /// Подсказка элемента (`HelpText`): по ней находится пункт, названный иначе.
    pub help: Option<Box<str>>,
    /// Как узел показался: виден сразу или появился после раскрытия меню, выбора вкладки.
    pub via: Via,
}

/// Читает поддерево окна один раз и только на чтение.
pub trait UiSnapshot: Send + Sync {
    /// Снимок окна не дольше `deadline` и не больше пределов `limits`.
    fn snapshot(
        &self,
        window: WindowRef,
        limits: SnapshotLimits,
        deadline: Duration,
    ) -> Result<Vec<RawNode>, DesktopError>;
}

impl<U: UiSnapshot + ?Sized> UiSnapshot for &U {
    fn snapshot(
        &self,
        window: WindowRef,
        limits: SnapshotLimits,
        deadline: Duration,
    ) -> Result<Vec<RawNode>, DesktopError> {
        (**self).snapshot(window, limits, deadline)
    }
}

/// Поддельный снимок для тестов: отдаёт заданное дерево и считает вызовы.
#[derive(Debug)]
pub struct FakeSnapshot {
    state: Mutex<(Result<Vec<RawNode>, DesktopError>, usize)>,
}

impl FakeSnapshot {
    /// Дерево, которое будет отдано на каждый вызов.
    pub fn new(nodes: Vec<RawNode>) -> Self {
        Self {
            state: Mutex::new((Ok(nodes), 0)),
        }
    }

    /// Каждый вызов кончается этой ошибкой.
    pub fn failing(err: DesktopError) -> Self {
        Self {
            state: Mutex::new((Err(err), 0)),
        }
    }

    /// Заменить отдаваемое дерево (окно «перерисовалось», открылось меню).
    pub fn set(&self, nodes: Vec<RawNode>) {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).0 = Ok(nodes);
    }

    /// Сколько раз спрашивали снимок.
    pub fn calls(&self) -> usize {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).1
    }
}

impl UiSnapshot for FakeSnapshot {
    fn snapshot(
        &self,
        _window: WindowRef,
        limits: SnapshotLimits,
        _deadline: Duration,
    ) -> Result<Vec<RawNode>, DesktopError> {
        let mut g = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        g.1 += 1;
        g.0.clone().map(|mut v| {
            v.truncate(limits.max_nodes);
            v
        })
    }
}
