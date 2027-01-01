//! Полка кармана: данные хозяина в Диспетчере учётных данных Windows, по записи на каждое.
//!
//! Их видно в «Панель управления, Диспетчер учётных данных» под именами `alfred-pocket/…`. Прочитать
//! их может любая программа, запущенная от имени хозяина, как и сохранённые там пароли.

use alfred_pocket::{Part, Secret, Shelf, ShelfError};

use crate::sys::cred::{CredFail, delete_generic, read_generic, write_generic};

/// Имя, под которым лежат данные. Не менять: под ним сохранённое.
const PLACE: &str = "alfred-pocket";
/// Запись не разобралась как текст: её писал не Альфред.
const NOT_TEXT: ShelfError = ShelfError(-1);

/// Полка в хранилище Windows.
#[derive(Debug)]
pub struct WindowsShelf(&'static str);

impl WindowsShelf {
    /// Полка хозяина.
    #[must_use]
    pub const fn owner() -> Self {
        Self(PLACE)
    }

    fn target(&self, part: Part) -> String {
        format!("{}/{}", self.0, part.key())
    }
}

fn fail(CredFail::Os(code): CredFail) -> ShelfError {
    ShelfError(code)
}

impl Shelf for WindowsShelf {
    fn read(&self, part: Part) -> Result<Option<Secret>, ShelfError> {
        let Some(record) = read_generic(&self.target(part)).map_err(fail)? else {
            return Ok(None);
        };
        match String::from_utf8(record.blob) {
            Ok(text) => Ok(Some(Secret::new(text))),
            Err(e) => {
                e.into_bytes().fill(0);
                Err(NOT_TEXT)
            }
        }
    }

    fn write(&mut self, part: Part, value: &str) -> Result<(), ShelfError> {
        let mut copy = value.as_bytes().to_vec();
        let res = write_generic(&self.target(part), PLACE, &mut copy);
        copy.fill(0);
        res.map_err(fail)
    }

    fn erase(&mut self, part: Part) -> Result<(), ShelfError> {
        delete_generic(&self.target(part)).map_err(fail)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use alfred_pocket::{Part, Pocket};

    use super::WindowsShelf;

    /// Своё имя записи: данные хозяина проверка не трогает.
    #[test]
    fn the_value_survives_a_restart_and_goes_away_when_forgotten() {
        let open = || Pocket::open(Box::new(WindowsShelf("alfred-pocket-test"))).unwrap();
        open().remember(Part::City, "Нигдеград").unwrap();
        let mut seen = String::new();
        open().show_owner(Part::City, |v| seen.push_str(v));
        assert_eq!(seen, "Нигдеград");
        open().forget(Part::City).unwrap();
        assert_eq!(open().known().count(), 0);
        open().forget(Part::City).unwrap();
    }
}
