//! Системные настройки Windows для хода: тонкая склейка типажа исполнителя с `alfred-system`.
//! Вне Windows `alfred-system` честно отвечает «недоступно».

use alfred_system::{Applied, Kind, Setting, SettingValue, SystemError, Undo};
use alfred_turn::SystemSettings;

/// Настоящие настройки этого компьютера.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct OsSettings;

impl SystemSettings for OsSettings {
    fn read(&self, kind: Kind) -> Result<SettingValue, SystemError> {
        alfred_system::read(kind)
    }

    fn apply(&self, setting: &Setting) -> Result<Applied, SystemError> {
        alfred_system::apply(setting)
    }

    fn undo(&self, record: &Undo) -> Result<Applied, SystemError> {
        alfred_system::undo(record)
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn off_windows_every_call_is_unavailable() {
        let s = OsSettings;
        assert_eq!(s.read(Kind::Volume), Err(SystemError::Unavailable));
        assert_eq!(
            s.apply(&Setting::Volume(30)).map(|_| ()),
            Err(SystemError::Unavailable)
        );
        let record = Undo {
            kind: Kind::Volume,
            previous: SettingValue::Percent(50),
            set: SettingValue::Percent(30),
        };
        assert_eq!(s.undo(&record).map(|_| ()), Err(SystemError::Unavailable));
    }
}
