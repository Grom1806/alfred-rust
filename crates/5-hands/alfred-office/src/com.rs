//! Вызовы объектной модели Office без привязки к COM: драйвер проверяется на любой ОС.

use crate::patient::{Hold, Patience};

/// Значение, которое уходит в объектную модель или приходит из неё.
#[derive(Debug, Clone, PartialEq)]
pub enum Val<O> {
    /// Ничего.
    Empty,
    /// Пропущенный необязательный аргумент.
    Missing,
    /// Да или нет.
    Bool(bool),
    /// Целое (и все константы Office).
    Int(i32),
    /// Дробное.
    Num(f64),
    /// Строка.
    Str(String),
    /// Объект.
    Obj(O),
    /// Массив (например, имена фигур для группы).
    List(Vec<Val<O>>),
    /// Значения диапазона одним обращением: строки по столбцам.
    Grid(Vec<Vec<Val<O>>>),
}

/// Почему вызов не удался. Текст без содержимого документов.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ComError {
    /// Программа не установлена.
    #[error("программа не установлена")]
    NotInstalled,
    /// Программа занята (открыт диалог, идёт ввод в ячейку) и вызов отвергла, не начав.
    #[error("программа занята: {}", .0.said())]
    Busy(Hold),
    /// Оборвалось посреди записи: могла и лечь. Повторять нельзя.
    #[error("итог неизвестен: {0}")]
    Unclear(String),
    /// Всё прочее: имя члена и код.
    #[error("{0}")]
    Failed(String),
}

/// Объектная модель. Все объекты живут в одном потоке (STA).
pub trait Com {
    /// Объект модели.
    type Obj: Clone;

    /// Занятость программы, если её здесь терпят ([`crate::patient::Patient`]).
    fn patience(&self) -> Option<&Patience> {
        None
    }

    /// Чем занят Excel, отвергающий вызовы. Сам Excel этого не говорит.
    fn hold(&self) -> Hold {
        Hold::Other
    }

    /// Убрать окно нового документа на второй экран, если он есть.
    fn aside(&self, _window: i32) {}

    /// То же, когда программа не отдала дескриптор: окно ищется по классу и началу заголовка
    /// (пустое `name` — любое окно класса), и переносится только если такое одно.
    fn aside_titled(&self, _class: &str, _name: &str) {}

    /// Уже запущенная программа по `ProgID`.
    fn attach(&self, prog_id: &str) -> Result<Self::Obj, ComError>;
    /// Запустить программу (окно показывает драйвер).
    fn create(&self, prog_id: &str) -> Result<Self::Obj, ComError>;
    /// Метод или чтение свойства (с аргументами).
    fn call(
        &self,
        obj: &Self::Obj,
        name: &str,
        args: &[Val<Self::Obj>],
    ) -> Result<Val<Self::Obj>, ComError>;
    /// Снять с документа новый файл `path`, оставив открытым прежний (`IPersistFile::Save`).
    fn save_file_copy(&self, _document: &Self::Obj, _path: &str) -> Result<(), ComError> {
        Err(ComError::Failed("копия файла не поддержана".to_owned()))
    }
    /// Запись свойства; `args` — индексы параметрического свойства.
    fn put(
        &self,
        obj: &Self::Obj,
        name: &str,
        args: &[Val<Self::Obj>],
        value: Val<Self::Obj>,
    ) -> Result<(), ComError>;
}
