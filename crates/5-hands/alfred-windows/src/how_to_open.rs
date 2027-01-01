//! Каким путём открыть файл хозяина.
//!
//! Оболочка отвечает «принято» и тогда, когда вместо файла показывает своё окно «Чем открыть этот
//! файл?»: так бывает, если хозяин программу для этого вида сам не выбирал, а рядом появилась ещё одна.
//! Проба 25.12: таблица не открылась, а Альфред сказал «готово» и записал число в новую пустую книгу.
//! Поэтому документы Office без выбора хозяина открывает сам Office, а у прочих смотрим, не встал ли
//! вопрос.

/// Программа, которая показывает этот вопрос.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const ASKS: &str = "openwith.exe";

/// Путь к окну файла.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Way {
    /// Программу выбрал сам хозяин: оболочка её и запустит.
    Shell,
    /// Выбора нет, и оболочка может спросить.
    MayAsk,
    /// Прямо этой программой: вид файла её собственный.
    Program(String),
}

/// Как открывать. `chosen`: выбирал ли хозяин программу сам; `program`: полный путь той, которую для
/// этого вида называет Windows.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn way(chosen: bool, program: Option<String>) -> Way {
    /// Свои документы они открывают по одному имени файла в строке запуска.
    const OPEN_THEIRS: [&str; 3] = ["excel.exe", "winword.exe", "powerpnt.exe"];
    if chosen {
        return Way::Shell;
    }
    match program {
        Some(path) => {
            let file = path.rsplit(['\\', '/']).next().unwrap_or_default();
            if OPEN_THEIRS.contains(&file.to_lowercase().as_str()) {
                Way::Program(path)
            } else {
                Way::MayAsk
            }
        }
        None => Way::MayAsk,
    }
}

#[cfg(windows)]
pub use on_windows::{Question, open_with, way_for};

#[cfg(windows)]
mod on_windows {
    use std::path::Path;

    use super::Way;

    /// Путь для этого файла.
    #[must_use]
    pub fn way_for(path: &Path) -> Way {
        crate::sys::how_to_open::way_for(path)
    }

    /// Открыть файл этой программой. `false`: она не запустилась.
    #[must_use]
    pub fn open_with(program: &str, path: &Path) -> bool {
        crate::sys::how_to_open::start_with(program, path)
    }

    /// Вопрос «чем открыть» вместо файла. Заводится до открытия.
    #[derive(Debug)]
    pub struct Question(crate::sys::how_to_open::Question);

    impl Question {
        /// Запомнить, что стоит впереди.
        #[must_use]
        pub fn before() -> Self {
            Self(crate::sys::how_to_open::Question::before())
        }

        /// Встал ли вопрос. Ждёт, пока впереди что-то не сменится, но меньше секунды.
        #[must_use]
        pub fn came(&self) -> bool {
            self.0.came()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn office_opens_its_own_files_when_the_owner_has_not_chosen() {
        let excel = "C:\\Program Files\\Microsoft Office\\root\\Office16\\EXCEL.EXE";
        let named = || Some(excel.to_owned());
        assert_eq!(way(false, named()), Way::Program(excel.to_owned()));
        assert_eq!(way(true, named()), Way::Shell);
        assert_eq!(way(false, Some("C:\\a\\code.exe".to_owned())), Way::MayAsk);
        assert_eq!(way(false, None), Way::MayAsk);
    }
}
