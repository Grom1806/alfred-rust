//! Просьбы о системных настройках. Чистые данные: к самой системе домен не обращается.
//!
//! Исполнитель переводит команду в настройку `alfred-system` (см. `SystemSettings` в `alfred-exec`).
//! Относительные команды («громче», «курсор побольше») читают текущее значение и сдвигают его
//! на число в родных единицах настройки (проценты, размер, скорость); значение ограничивается
//! допустимым диапазоном. Размер шага для «громче», «побольше» и т. п. задан константами ниже.

use serde::{Deserialize, Serialize};

use crate::Target;

/// На сколько процентов «громче» и «тише» двигают громкость.
pub const VOLUME_STEP: i8 = 10;
/// На сколько единиц «побольше» и «поменьше» двигают размер курсора (1..=15).
pub const CURSOR_STEP: i8 = 2;
/// На сколько процентов «крупнее» и «мельче» двигают масштаб текста (100..=225).
pub const TEXT_STEP: i8 = 25;
/// На сколько процентов «ярче» и «темнее» двигают яркость внешнего монитора.
pub const BRIGHTNESS_STEP: i8 = 10;
/// На сколько единиц «быстрее» и «медленнее» двигают скорость мыши (1..=20).
pub const MOUSE_STEP: i8 = 2;

/// Устройство вывода, как его называет хозяин.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundOut {
    /// Наушники или гарнитура.
    Headphones,
    /// Колонки.
    Speakers,
}

/// Куда перемотать то, что играет.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Seek {
    /// На столько секунд: больше нуля вперёд, меньше нуля назад.
    By(i32),
    /// На эту секунду от начала.
    To(u32),
    /// На столько сотых всей длины: «на середину» это 50.
    Share(u8),
}

/// Что изменить в настройках компьютера.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingCmd {
    /// Тёмная тема (`true`) или светлая (`false`).
    DarkMode(bool),
    /// Размер курсора, 1..=15.
    CursorSize(u8),
    /// Размер курсора на столько единиц: `+CURSOR_STEP` — побольше, `-CURSOR_STEP` — поменьше.
    CursorStep(i8),
    /// Масштаб текста в процентах, 100..=225.
    TextScale(u16),
    /// Масштаб текста на столько процентов: `+TEXT_STEP` — крупнее, `-TEXT_STEP` — мельче.
    TextStep(i8),
    /// Скорость мыши, 1..=20.
    MouseSpeed(u8),
    /// Скорость мыши на столько единиц: `+MOUSE_STEP` — быстрее, `-MOUSE_STEP` — медленнее.
    MouseStep(i8),
    /// Громкость, 0..=100.
    Volume(u8),
    /// Громкость на столько процентов: «громче» — `+VOLUME_STEP`, «тише» — `-VOLUME_STEP`.
    VolumeStep(i8),
    /// Выключить (`true`) или включить (`false`) звук.
    Mute(bool),
    /// Продолжить (`true`) или остановить (`false`) то, что играет у хозяина.
    Playing(bool),
    /// Следующее (`true`) или предыдущее (`false`) в плеере хозяина.
    Track(bool),
    /// Перемотать то, что играет у хозяина.
    Seek(Seek),
    /// Куда выводить звук.
    Output(SoundOut),
    /// Включить (`true`) или выключить (`false`) микрофон другим программам. Самого Альфреда это
    /// не касается: иначе он не услышал бы «включи микрофон».
    Mic(bool),
    /// Включить (`true`) или выключить (`false`) Wi-Fi.
    Wifi(bool),
    /// Включить (`true`) или выключить (`false`) Bluetooth.
    Bluetooth(bool),
    /// Яркость внешнего монитора, 0..=100.
    Brightness(u8),
    /// Яркость на столько процентов: «ярче» — `+BRIGHTNESS_STEP`, «темнее» — `-BRIGHTNESS_STEP`.
    BrightnessStep(i8),
    /// Обои: путь к картинке. Текст хозяина, поэтому в журнал не пишется.
    Wallpaper(Target),
}

impl SettingCmd {
    /// Относится ли команда к звуку: только её разрешено начинать по неоконченной фразе.
    pub const fn is_volume(&self) -> bool {
        matches!(self, Self::Volume(_) | Self::VolumeStep(_) | Self::Mute(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sound_commands_are_volume() {
        assert!(SettingCmd::Volume(30).is_volume());
        assert!(SettingCmd::VolumeStep(-10).is_volume());
        assert!(SettingCmd::Mute(true).is_volume());
        assert!(!SettingCmd::DarkMode(true).is_volume());
        assert!(!SettingCmd::CursorStep(1).is_volume());
    }

    #[test]
    fn wallpaper_path_never_reaches_json() {
        let c = SettingCmd::Wallpaper(Target::new(r"C:\Users\ivan\secret.png"));
        let j = serde_json::to_string(&c).unwrap_or_default();
        assert!(!j.contains("ivan") && !j.contains("secret"), "{j}");
        assert!(!format!("{c:?}").contains("ivan"));
    }
}
