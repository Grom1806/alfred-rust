//! Изучение интерфейса программы: обход дерева с раскрытием меню и чтением вкладок.
//!
//! Что можно: раскрыть и свернуть пункт меню, выбрать вкладку и вернуть прежнюю, читать подписи.
//! Чего нельзя никогда: нажимать пункты (`Invoke`), печатать, читать значения полей, трогать
//! пароли и пункты с «опасными» именами ([`danger_name`]). Шаг, после которого что-то
//! раскрыто или выбрано, всегда заканчивается возвратом: свернуть, выбрать прежнюю вкладку.
//!
//! Алгоритм [`walk`] не знает про Windows: он работает над типажом [`Tree`] и проверяется
//! на любой ОС поддельным деревом. Настоящее дерево (UI Automation) даёт `alfred-windows`.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use alfred_domain::WindowRef;

use crate::{DesktopError, Patterns, RawNode, UiRole, normalize};

/// Как узел появился в карте.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Via {
    /// Виден в окне сразу.
    #[default]
    Direct,
    /// Появился после раскрытия родителя (меню, выпадающая кнопка).
    Expand,
    /// Появился после выбора вкладки-родителя.
    Select,
}

/// Пределы одного изучения.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExploreLimits {
    /// Больше узлов не набирать.
    pub max_nodes: usize,
    /// Глубже этого уровня узлы не нужны.
    pub max_depth: usize,
    /// Общий срок на изучение окна.
    pub budget: Duration,
    /// Можно ли переключать вкладки (браузерные вкладки не трогаем: это страницы хозяина).
    pub tabs: bool,
    /// Останавливаться ли, когда хозяин тронул клавиатуру или мышь. Фоновое изучение: да;
    /// ручное «изучи» из консоли: нет (хозяин только что нажимал клавиши).
    pub watch_input: bool,
}

/// Почему изучение закончилось раньше конца.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// Вышел срок.
    Budget,
    /// Хозяин тронул ввод или вызывающий велел остановиться.
    Aborted,
    /// Набрано предельное число узлов.
    NodeCap,
    /// Окно пропало во время обхода: раздел, на котором это случилось, дальше пропускается.
    Gone,
}

/// Итог изучения окна.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Explored {
    /// Узлы в порядке обхода «в глубину», родитель раньше потомков: все видимые сразу и
    /// раскрытые в изученных разделах.
    pub nodes: Vec<RawNode>,
    /// Разделы, изученные до конца или не менявшиеся: (ключ раздела, отпечаток структуры).
    pub done: Vec<(u32, u64)>,
    /// Сколько узлов добавило раскрытие и выбор вкладок.
    pub revealed: usize,
    /// Сколько разделов пропущено как не менявшиеся.
    pub skipped: usize,
    /// Чем оборвано; `None` — изучено всё.
    pub stop: Option<Stop>,
}

/// Изучает окно целиком; ничего не нажимает. Реализация сама решает, в каком потоке работать.
pub trait UiExplore: Send + Sync {
    /// Можно ли изучать окно `window`. Спрашивается до ответа хозяину: «изучаю» про окно, которое
    /// потом откажет, было бы неправдой.
    fn can_explore(&self, window: WindowRef) -> bool;

    /// Изучить окно `window`. Разделы из `known` (ключ и отпечаток) не раскрываются заново.
    /// `abort` спрашивается между шагами: `true` — остановиться, всё раскрытое свернуть.
    fn explore(
        &self,
        window: WindowRef,
        limits: ExploreLimits,
        known: &[(u32, u64)],
        abort: &(dyn Fn() -> bool + Sync),
    ) -> Result<Explored, DesktopError>;
}

impl<U: UiExplore + ?Sized> UiExplore for std::sync::Arc<U> {
    fn can_explore(&self, window: WindowRef) -> bool {
        (**self).can_explore(window)
    }

    fn explore(
        &self,
        window: WindowRef,
        limits: ExploreLimits,
        known: &[(u32, u64)],
        abort: &(dyn Fn() -> bool + Sync),
    ) -> Result<Explored, DesktopError> {
        (**self).explore(window, limits, known, abort)
    }
}

impl<U: UiExplore + ?Sized> UiExplore for &U {
    fn can_explore(&self, window: WindowRef) -> bool {
        (**self).can_explore(window)
    }

    fn explore(
        &self,
        window: WindowRef,
        limits: ExploreLimits,
        known: &[(u32, u64)],
        abort: &(dyn Fn() -> bool + Sync),
    ) -> Result<Explored, DesktopError> {
        (**self).explore(window, limits, known, abort)
    }
}

/// Сведения об одном элементе дерева.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    /// Имя как отдала программа.
    pub name: Box<str>,
    /// Вид элемента.
    pub role: UiRole,
    /// `AcceleratorKey`.
    pub accelerator: Option<Box<str>>,
    /// `AccessKey`.
    pub access_key: Option<Box<str>>,
    /// `AutomationId`.
    pub automation_id: Option<Box<str>>,
    /// `HelpText`.
    pub help: Option<Box<str>>,
    /// Образцы, о которых знает обход: раскрывается ли (`EXPAND`), выбирается ли (`SELECT`).
    pub patterns: Patterns,
    /// Выбран сейчас (для вкладок).
    pub selected: bool,
    /// Доступен.
    pub enabled: bool,
    /// Вне экрана.
    pub offscreen: bool,
    /// Обычный элемент, пароль или содержимое.
    pub kind: Kind,
}

/// Что за элемент с точки зрения приватности.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    /// Подпись интерфейса.
    #[default]
    Plain,
    /// Поле пароля: не читается и не раскрывается никогда.
    Password,
    /// Содержимое (текст, документ, картинка): имя не читаем.
    Content,
}

impl Info {
    /// Пустой элемент заданного вида: доступен, ничего не умеет.
    pub fn new(name: &str, role: UiRole) -> Self {
        Self {
            name: name.into(),
            role,
            accelerator: None,
            access_key: None,
            automation_id: None,
            help: None,
            patterns: Patterns::NONE,
            selected: false,
            enabled: true,
            offscreen: false,
            kind: Kind::Plain,
        }
    }

    /// Раскрывается ли элемент.
    pub const fn expandable(&self) -> bool {
        self.patterns.contains(Patterns::EXPAND)
    }

    /// Выбирается ли элемент (вкладка).
    pub const fn selectable(&self) -> bool {
        self.patterns.contains(Patterns::SELECT)
    }
}

/// Элемент поддерева: сам элемент, его сведения и родитель (индекс в том же списке).
#[derive(Debug, Clone)]
pub struct Sub<E> {
    /// Живой элемент для действий.
    pub el: E,
    /// Сведения, прочитанные заранее.
    pub info: Info,
    /// Индекс родителя среди этого списка; `None` — прямой потомок корня запроса.
    pub parent: Option<usize>,
}

/// Дерево окна, как его видит обход.
pub trait Tree {
    /// Живой элемент (для UI Automation — COM-указатель).
    type El: Clone;

    /// Потомки `root` (`None` — окно целиком) в порядке «в глубину», не больше `max` штук.
    /// Одним запросом: обход не должен ходить в программу за каждым элементом.
    fn subtree(&mut self, root: Option<&Self::El>, max: usize) -> Vec<Sub<Self::El>>;
    /// Родитель элемента; `None` — это прямой потомок окна.
    fn parent(&mut self, el: &Self::El) -> Option<Self::El>;
    /// Раскрыть. `false` — не вышло, ничего не раскрыто.
    fn expand(&mut self, el: &Self::El) -> bool;
    /// Свернуть.
    fn collapse(&mut self, el: &Self::El);
    /// Выбрать вкладку. `false` — не вышло.
    fn select(&mut self, el: &Self::El) -> bool;
    /// Хозяин тронул клавиатуру или мышь с начала обхода.
    fn input_changed(&mut self) -> bool;
    /// Изучаемое окно ещё на месте.
    fn alive(&mut self) -> bool;
}

use self::rules::{FNV_START, in_system_menu, leaves, mix, structural};

mod fake;
mod rules;
#[cfg(test)]
mod tests;
mod walk;

pub use self::fake::FakeExplore;
pub use self::rules::*;
pub use self::walk::walk;
