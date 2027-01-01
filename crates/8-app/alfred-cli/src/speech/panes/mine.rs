//! «Мои данные» и карман, где они лежат.
//!
//! Вписанное идёт из окна прямо в карман, и ответ окну тоже отсюда: ни голос, ни мозг, ни очередь
//! событий значений не видят.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use alfred_pocket::{BadValue, Part, Pocket};

use super::known::{Answer, Known};
use super::secret::Secret;

/// Карман хозяина. `None`: хранилище Windows при запуске не ответило.
#[derive(Clone, Default)]
pub(super) struct Mine(Option<Arc<Mutex<Pocket>>>);

impl Mine {
    pub(super) const fn new(pocket: Option<Arc<Mutex<Pocket>>>) -> Self {
        Self(pocket)
    }

    fn pocket(&self) -> Option<MutexGuard<'_, Pocket>> {
        let pocket = self.0.as_ref()?;
        Some(pocket.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// С чем открыть окно. `None`: показывать нечего и писать некуда.
    pub(super) fn known(&self) -> Option<Known> {
        let pocket = self.pocket()?;
        let mut kept = Vec::new();
        for part in pocket.known() {
            pocket.show_owner(part, |text| {
                kept.push((part.key().to_owned(), Secret::new(text)));
            });
        }
        let unread = pocket.unread().iter().map(|part| part.key().to_owned());
        Some(Known::new(kept, unread.collect()))
    }

    /// Хозяин вписал данное.
    pub(super) fn keep(&self, part: String, text: &Secret) -> Answer {
        match self.change(&part, |pocket, part| pocket.remember(part, text.text())) {
            Ok(()) => Answer::Kept(part),
            Err(why) => Answer::Refused(part, why),
        }
    }

    /// Хозяин стёр данное.
    pub(super) fn forget(&self, part: String) -> Answer {
        match self.change(&part, |pocket, part| Ok(pocket.forget(part)?)) {
            Ok(()) => Answer::Gone(part),
            Err(why) => Answer::Refused(part, why),
        }
    }

    /// Отказ словами для хозяина: он читает его прямо под полем.
    fn change(
        &self,
        key: &str,
        with: impl FnOnce(&mut Pocket, Part) -> Result<(), BadValue>,
    ) -> Result<(), String> {
        let part = Part::ALL.into_iter().find(|part| part.key() == key);
        let (Some(mut pocket), Some(part)) = (self.pocket(), part) else {
            return Err("хранилище Windows не отвечает".to_owned());
        };
        with(&mut pocket, part).map_err(|why| match why {
            BadValue::Shape | BadValue::Card => why.to_string(),
            BadValue::Shelf(_) => "хранилище Windows не ответило, попробуйте ещё раз".to_owned(),
        })
    }
}
