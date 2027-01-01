//! Что система знает о программе без её запуска: чем ею управлять кроме кликов.

/// Объект автоматизации, зарегистрированный за файлом программы.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AutomationClass {
    /// Имя, под которым объект создаётся: `Xxx.Application`.
    pub prog_id: Box<str>,
}

/// Факты из реестра. Всё только прочитано: ничего не запускалось и не записывалось.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProgramFacts {
    /// Объекты автоматизации (COM) этой программы.
    pub automation: Vec<AutomationClass>,
    /// Команды запуска из реестра без пути к программе: `open "%1"`, `print /p "%1"`.
    pub switches: Vec<Box<str>>,
    /// Расширения файлов, которые программа открывает: `.txt`.
    pub file_types: Vec<Box<str>>,
}
