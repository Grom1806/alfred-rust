//! Универсальные действия над элементом любого окна: переключить, выбрать, раскрыть, записать
//! значение, прочитать, прокрутить, сфокусировать.
//!
//! Каждое действие возвращает не только «вызов прошёл», но и состояние элемента, прочитанное
//! заново сразу после действия: это доказательство. Прочитанное значение — чужой текст:
//! `Debug` показывает только его длину.

use std::fmt;

use alfred_domain::WebScroll;

use crate::InvokeOutcome;

/// Прямоугольник элемента на экране в пикселях.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiRect {
    /// Левый край.
    pub left: i32,
    /// Верхний край.
    pub top: i32,
    /// Правый край.
    pub right: i32,
    /// Нижний край.
    pub bottom: i32,
}

impl UiRect {
    /// Нулевой или перевёрнутый прямоугольник: элемент не виден.
    pub const fn is_empty(&self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }
}

/// Где и каким стояло окно: этого хватает, чтобы вернуть его обратно.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standing {
    /// Видимая часть окна на экране; у свёрнутого значения не имеет.
    pub place: UiRect,
    /// Было ли оно свёрнуто.
    pub minimized: bool,
    /// Было ли оно развёрнуто на весь экран.
    pub maximized: bool,
}

/// Набор образцов UI Automation, которые поддерживает элемент (битовая маска без зависимостей).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Patterns(u16);

impl Patterns {
    /// Ничего не поддерживает.
    pub const NONE: Self = Self(0);
    /// `InvokePattern`: нажатие.
    pub const INVOKE: Self = Self(1);
    /// `TogglePattern`: флажок, кнопка-выключатель.
    pub const TOGGLE: Self = Self(1 << 1);
    /// `SelectionItemPattern`: выбираемый элемент.
    pub const SELECT: Self = Self(1 << 2);
    /// `ExpandCollapsePattern`: раскрывается и сворачивается.
    pub const EXPAND: Self = Self(1 << 3);
    /// `ValuePattern`: значение поля.
    pub const VALUE: Self = Self(1 << 4);
    /// `ScrollPattern`: прокручивается сам.
    pub const SCROLL: Self = Self(1 << 5);
    /// `ScrollItemPattern`: можно прокрутить так, чтобы он стал виден.
    pub const SCROLL_ITEM: Self = Self(1 << 6);
    /// Все образцы: «неизвестно, пробуй».
    pub const ALL: Self = Self(0x7f);

    /// Объединение двух наборов.
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Есть ли в наборе все образцы из `other`.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Есть ли в наборе хотя бы один образец из `other`.
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// Маска как число (для журнала и тестов).
    pub const fn bits(self) -> u16 {
        self.0
    }
}

/// Состояние переключателя.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleState {
    /// Выключен.
    Off,
    /// Включён.
    On,
    /// Промежуточное (часть вложенных включена).
    Indeterminate,
}

impl ToggleState {
    /// Включён ли (промежуточное — нет).
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }
}

/// Состояние раскрываемого элемента.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpandState {
    /// Свёрнут.
    Collapsed,
    /// Раскрыт.
    Expanded,
    /// Раскрыт частично.
    Partial,
    /// Раскрывать нечего (лист).
    Leaf,
}

/// Состояние элемента, прочитанное после действия или по запросу.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct ElementState {
    /// Доступен ли.
    pub enabled: bool,
    /// Переключатель, если у элемента есть образец.
    pub toggle: Option<ToggleState>,
    /// Выбран ли, если элемент выбираемый.
    pub selected: Option<bool>,
    /// Раскрытость, если элемент раскрываемый.
    pub expanded: Option<ExpandState>,
    /// Значение поля. Чужой текст; `None` — нет образца или это поле пароля.
    pub value: Option<Box<str>>,
    /// Сколько пролистано сверху вниз, в миллионных долях: 0 это самый верх, [`Self::BOTTOM`] самый
    /// низ. `None`: вниз здесь не листается.
    pub scrolled: Option<u32>,
}

impl ElementState {
    /// [`Self::scrolled`] у нижнего края.
    pub const BOTTOM: u32 = 1_000_000;
}

impl fmt::Debug for ElementState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ElementState")
            .field("enabled", &self.enabled)
            .field("toggle", &self.toggle)
            .field("selected", &self.selected)
            .field("expanded", &self.expanded)
            .field("value_len", &self.value.as_ref().map(|v| v.chars().count()))
            .field("scrolled", &self.scrolled)
            .finish()
    }
}

/// Что сделать с элементом.
#[derive(Clone, PartialEq, Eq)]
pub enum UiOp {
    /// Нажать (`Invoke`, затем переключатель, выбор, действие по умолчанию).
    Invoke,
    /// Переключить: `Some(x)` — привести к `x` (уже так — ничего не делать), `None` — перевернуть.
    Toggle(Option<bool>),
    /// Выбрать элемент.
    Select,
    /// Раскрыть (`true`) или свернуть (`false`).
    Expand(bool),
    /// Записать значение (`ValuePattern`).
    SetValue(Box<str>),
    /// Поставить фокус на элемент. Единственное действие, меняющее фокус; зовётся только явно.
    Focus,
    /// Прокрутить так, чтобы элемент стал виден.
    ScrollIntoView,
    /// Прокрутить сам элемент.
    Scroll(WebScroll),
    /// Показать в документе первое место с этими словами: выделить и пролистать к нему. Большие буквы
    /// не различаются. Нашлось и видно: `selected` в [`UiActed::state`]. Клавиш и набора здесь нет.
    ShowText(Box<str>),
}

impl UiOp {
    /// Какой образец нужен для действия; `NONE` — любой (нажатие выбирает сам).
    pub const fn needs(&self) -> Patterns {
        match self {
            Self::Toggle(_) => Patterns::TOGGLE,
            Self::Select => Patterns::SELECT,
            Self::Expand(_) => Patterns::EXPAND,
            Self::SetValue(_) => Patterns::VALUE,
            Self::ScrollIntoView => Patterns::SCROLL_ITEM,
            Self::Scroll(_) => Patterns::SCROLL,
            Self::Invoke | Self::Focus | Self::ShowText(_) => Patterns::NONE,
        }
    }
}

impl fmt::Debug for UiOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SetValue(v) => write!(f, "SetValue(len={})", v.chars().count()),
            Self::ShowText(v) => write!(f, "ShowText(len={})", v.chars().count()),
            Self::Invoke => f.write_str("Invoke"),
            Self::Toggle(w) => write!(f, "Toggle({w:?})"),
            Self::Select => f.write_str("Select"),
            Self::Expand(o) => write!(f, "Expand({o})"),
            Self::Focus => f.write_str("Focus"),
            Self::ScrollIntoView => f.write_str("ScrollIntoView"),
            Self::Scroll(d) => write!(f, "Scroll({d:?})"),
        }
    }
}

/// Результат действия: как закончился вызов и что элемент показал сразу после.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiActed {
    /// Как закончился вызов.
    pub outcome: InvokeOutcome,
    /// Состояние, прочитанное тут же после вызова (при `TimedOut` — пустое).
    pub state: ElementState,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_are_a_set() {
        let p = Patterns::INVOKE.with(Patterns::VALUE);
        assert!(p.contains(Patterns::VALUE));
        assert!(!p.contains(Patterns::TOGGLE));
        assert!(Patterns::ALL.contains(p));
        assert!(Patterns::NONE.contains(Patterns::NONE));
        assert_eq!(Patterns::default(), Patterns::NONE);
    }

    #[test]
    fn debug_hides_values() {
        let st = ElementState {
            value: Some("секрет".into()),
            ..ElementState::default()
        };
        assert!(!format!("{st:?}").contains("секрет"));
        assert!(!format!("{:?}", UiOp::SetValue("секрет".into())).contains("секрет"));
    }

    #[test]
    fn rect_emptiness() {
        let r = UiRect {
            left: 0,
            top: 0,
            right: 10,
            bottom: 5,
        };
        assert!(!r.is_empty());
        assert!(UiRect { right: 0, ..r }.is_empty());
    }
}
