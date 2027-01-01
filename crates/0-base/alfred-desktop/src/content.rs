//! Содержимое окна: не кнопки интерфейса, а то, что в нём лежит.
//!
//! Фигуры и картинки слайда, таблицы и ячейки, абзацы документа, слои и списки объектов,
//! что выделено. Механизм общий: он смотрит только на вид элемента UI Automation, а не на имя
//! программы. Только чтение: ничего не нажимается, значения полей и пароли не читаются.
//!
//! Имя элемента здесь может быть чужим текстом (абзац, ячейка), поэтому `Debug` показывает
//! только его длину, а в журнал идут одни числа.

use std::fmt;

use crate::UiRect;

/// Длиннее имя обрезается: абзац целиком мозгу не нужен, нужно понять, что это.
pub const NAME_CHARS: usize = 80;

/// Что за объект лежит в окне.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContentKind {
    /// Картинка или рисунок.
    Picture,
    /// Таблица или сетка.
    Table,
    /// Ячейка или строка данных.
    Cell,
    /// Подпись, абзац, надпись.
    Text,
    /// Документ или область страницы целиком.
    Document,
    /// Элемент списка или дерева (слой, файл, объект).
    Item,
    /// Поле ввода: видна подпись, значение не читается.
    Field,
    /// Именованная область, группа или фигура (на слайде фигура приходит так).
    Shape,
}

/// Один объект окна.
#[derive(Clone, PartialEq, Eq)]
pub struct ContentItem {
    /// Где на экране.
    pub rect: UiRect,
    /// Вид объекта.
    pub kind: ContentKind,
    /// Имя или текст, не длиннее [`NAME_CHARS`] символов. Чужой текст.
    pub name: Box<str>,
    /// Выделен ли объект.
    pub selected: bool,
    /// Стоит ли в нём фокус ввода.
    pub focused: bool,
}

impl fmt::Debug for ContentItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ContentItem")
            .field("rect", &self.rect)
            .field("kind", &self.kind)
            .field("name_len", &self.name.chars().count())
            .field("selected", &self.selected)
            .field("focused", &self.focused)
            .finish()
    }
}

/// Пределы одного чтения содержимого.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContentLimits {
    /// Больше объектов не набирать.
    pub max_items: usize,
}

/// Почему список обрезан.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentCut {
    /// Набрано предельное число объектов.
    Count,
    /// Вышел срок.
    Time,
}

/// Содержимое окна в порядке, в каком его отдала программа.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Content {
    /// Объекты окна.
    pub items: Vec<ContentItem>,
    /// Чем обрезано; `None` — прочитано всё.
    pub cut: Option<ContentCut>,
}

impl Content {
    /// Только выделенные объекты.
    pub fn selected(&self) -> impl Iterator<Item = &ContentItem> {
        self.items.iter().filter(|i| i.selected)
    }
}

/// Обрезать имя до [`NAME_CHARS`] символов и убрать пробелы по краям.
pub fn clip_name(name: &str) -> Box<str> {
    let name = name.trim();
    match name.char_indices().nth(NAME_CHARS) {
        Some((end, _)) => name[..end].into(),
        None => name.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, selected: bool) -> ContentItem {
        ContentItem {
            rect: UiRect {
                left: 0,
                top: 0,
                right: 10,
                bottom: 10,
            },
            kind: ContentKind::Shape,
            name: name.into(),
            selected,
            focused: false,
        }
    }

    #[test]
    fn debug_hides_the_text() {
        let shown = format!("{:?}", item("секретный абзац", false));
        assert!(!shown.contains("секретный"));
        assert!(shown.contains("name_len: 15"));
    }

    #[test]
    fn long_names_are_clipped_by_chars() {
        let long = "я".repeat(200);
        assert_eq!(clip_name(&long).chars().count(), NAME_CHARS);
        assert_eq!(&*clip_name("  короткое "), "короткое");
    }

    #[test]
    fn selected_filters() {
        let c = Content {
            items: vec![item("а", false), item("б", true)],
            cut: None,
        };
        assert_eq!(c.selected().count(), 1);
    }
}

/// Текст, открытый в окне: выделенный или весь документ. Чужой текст: только данные.
#[derive(Clone, PartialEq, Eq)]
pub struct OpenText {
    /// Сам текст, не длиннее запрошенного.
    pub text: Box<str>,
    /// Это выделенный кусок, а не весь документ.
    pub selected: bool,
    /// Взято не всё: текст длиннее запрошенного.
    pub cut: bool,
}

/// В отладочный вывод идёт только длина: текст может быть личным.
impl std::fmt::Debug for OpenText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "OpenText(<{} байт>, selected: {}, cut: {})",
            self.text.len(),
            self.selected,
            self.cut
        )
    }
}
