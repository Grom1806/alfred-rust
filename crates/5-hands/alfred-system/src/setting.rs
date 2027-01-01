//! Какие настройки умеем менять, их значения и запись отката. Чистые типы, без обращений к системе.

use std::path::PathBuf;

use alfred_domain::{Reversibility, Seek, SoundOut};
use serde::{Deserialize, Serialize};

use crate::error::SystemError;

/// Вид курсорной схемы.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorKind {
    /// Обычные курсоры Windows.
    Default,
    /// Крупные.
    Large,
    /// Очень крупные.
    ExtraLarge,
    /// Инвертированные.
    Inverted,
}

/// Настройка, которую просит хозяин.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Setting {
    /// Тёмная тема: и приложения, и система.
    DarkMode(bool),
    /// Схема курсоров.
    CursorScheme(CursorKind),
    /// Размер курсора, 1..=15.
    CursorSize(u32),
    /// Масштаб текста в процентах, 100..=225.
    TextScale(u32),
    /// Скорость мыши, 1..=20.
    MouseSpeed(u32),
    /// Обои рабочего стола (путь к картинке).
    Wallpaper(PathBuf),
    /// Громкость по умолчанию устройства вывода, 0..=100.
    Volume(u8),
    /// Выключить звук.
    Mute(bool),
    /// Играет ли плеер хозяина: видео во вкладке, проигрыватель.
    Playing(bool),
    /// Следующее (`true`) или предыдущее в плеере. Обратно не возвращается.
    Track(bool),
    /// Перемотка в плеере хозяина.
    Seek(Seek),
    /// Устройство вывода звука.
    Output(SoundOut),
    /// Слышат ли микрофон другие программы.
    Mic(bool),
    /// Wi-Fi: включён ли радиомодуль (`Windows.Devices.Radios`).
    Wifi(bool),
    /// Bluetooth: включён ли радиомодуль (`Windows.Devices.Radios`).
    Bluetooth(bool),
    /// Яркость внешнего монитора по DDC/CI, 0..=100. Экран ноутбука этим путём не меняется.
    Brightness(u8),
}

// Ночной свет и «не беспокоить» не имеют документированного API: только страница настроек.

/// Радиомодуль, которым управляет `Windows.Devices.Radios`.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RadioKind {
    /// Wi-Fi.
    Wifi,
    /// Bluetooth.
    Bluetooth,
}

/// Какая именно настройка: ключ для чтения и отката.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Тема.
    DarkMode,
    /// Схема курсоров.
    Cursors,
    /// Размер курсора.
    CursorSize,
    /// Масштаб текста.
    TextScale,
    /// Скорость мыши.
    MouseSpeed,
    /// Обои.
    Wallpaper,
    /// Громкость.
    Volume,
    /// Звук выключен.
    Mute,
    /// Играет ли плеер.
    Playing,
    /// Что играет.
    Track,
    /// На какой секунде плеер.
    Place,
    /// Устройство вывода.
    Output,
    /// Слышат ли микрофон другие программы.
    Mic,
    /// Wi-Fi включён.
    Wifi,
    /// Bluetooth включён.
    Bluetooth,
    /// Яркость внешнего монитора.
    Brightness,
}

/// Значение настройки, как оно лежит в системе.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingValue {
    /// Тема: тёмная ли у приложений и у системы (бывает по-разному).
    Dark {
        /// Приложения.
        apps: bool,
        /// Система.
        system: bool,
    },
    /// Все роли курсоров как есть (имя роли, значение), в порядке `ROLES`.
    Cursors(Vec<(String, String)>),
    /// Число (размер курсора, масштаб, скорость мыши, секунда плеера).
    Number(u32),
    /// Путь к обоям; пустой — обоев нет.
    Path(PathBuf),
    /// Громкость в процентах.
    Percent(u8),
    /// Да/нет.
    Bool(bool),
    /// Имя, которое понимает сама система: устройство вывода, название в плеере.
    Id(String),
}

/// Роли курсоров в `HKCU\Control Panel\Cursors`: (значение реестра, база имени файла по видам).
/// Имена файлов — из `%SystemRoot%\Cursors`; соглашение `_l`/`_xl`/`_i` сообщества, не официальное.
pub(crate) const ROLES: &[(&str, &str)] = &[
    ("Arrow", "aero_arrow"),
    ("Help", "aero_helpsel"),
    ("AppStarting", "aero_working"),
    ("Wait", "aero_busy"),
    ("NWPen", "aero_pen"),
    ("No", "aero_unavail"),
    ("SizeNS", "aero_ns"),
    ("SizeWE", "aero_ew"),
    ("SizeNWSE", "aero_nwse"),
    ("SizeNESW", "aero_nesw"),
    ("SizeAll", "aero_move"),
    ("UpArrow", "aero_up"),
    ("Hand", "aero_link"),
];

/// Роли, у которых вид «ani».
const ANIMATED: &[&str] = &["AppStarting", "Wait"];

impl CursorKind {
    /// Значения всех ролей для схемы.
    pub(crate) fn entries(self) -> Vec<(String, String)> {
        let suffix = match self {
            Self::Default => "",
            Self::Large => "_l",
            Self::ExtraLarge => "_xl",
            Self::Inverted => "_i",
        };
        ROLES
            .iter()
            .map(|(role, base)| {
                let ext = if ANIMATED.contains(role) {
                    "ani"
                } else {
                    "cur"
                };
                let v = format!(r"%SystemRoot%\cursors\{base}{suffix}.{ext}");
                ((*role).to_owned(), v)
            })
            .collect()
    }

    /// Какая схема лежит в системе; `None` — своя.
    pub fn of_entries(entries: &[(String, String)]) -> Option<Self> {
        [Self::Default, Self::Large, Self::ExtraLarge, Self::Inverted]
            .into_iter()
            .find(|k| {
                let want = k.entries();
                want.len() == entries.len()
                    && want
                        .iter()
                        .zip(entries)
                        .all(|(a, b)| a.0 == b.0 && a.1.eq_ignore_ascii_case(&b.1))
            })
    }
}

impl SettingValue {
    /// Для значения-схемы курсоров: какая это схема (`None` — своя или не курсоры).
    pub fn cursor_kind(&self) -> Option<CursorKind> {
        match self {
            Self::Cursors(e) => CursorKind::of_entries(e),
            _ => None,
        }
    }
}

impl Setting {
    /// Ключ настройки.
    pub const fn kind(&self) -> Kind {
        match self {
            Self::DarkMode(_) => Kind::DarkMode,
            Self::CursorScheme(_) => Kind::Cursors,
            Self::CursorSize(_) => Kind::CursorSize,
            Self::TextScale(_) => Kind::TextScale,
            Self::MouseSpeed(_) => Kind::MouseSpeed,
            Self::Wallpaper(_) => Kind::Wallpaper,
            Self::Volume(_) => Kind::Volume,
            Self::Mute(_) => Kind::Mute,
            Self::Playing(_) => Kind::Playing,
            Self::Track(_) => Kind::Track,
            Self::Seek(_) => Kind::Place,
            Self::Output(_) => Kind::Output,
            Self::Mic(_) => Kind::Mic,
            Self::Wifi(_) => Kind::Wifi,
            Self::Bluetooth(_) => Kind::Bluetooth,
            Self::Brightness(_) => Kind::Brightness,
        }
    }

    /// Всё меняется обратно (мы помним прежнее значение).
    pub const fn reversibility(&self) -> Reversibility {
        Reversibility::Reversible
    }

    /// Данные хозяина не трогаются.
    pub const fn changes_data(&self) -> bool {
        false
    }

    /// Размер курсора, зажатый в 1..=15.
    pub fn cursor_size_clamped(v: u32) -> Self {
        Self::CursorSize(v.clamp(1, 15))
    }
    /// Масштаб текста, зажатый в 100..=225.
    pub fn text_scale_clamped(v: u32) -> Self {
        Self::TextScale(v.clamp(100, 225))
    }
    /// Скорость мыши, зажатая в 1..=20.
    pub fn mouse_speed_clamped(v: u32) -> Self {
        Self::MouseSpeed(v.clamp(1, 20))
    }
    /// Громкость, зажатая в 0..=100.
    pub fn volume_clamped(v: u32) -> Self {
        Self::Volume(u8::try_from(v.min(100)).unwrap_or(100))
    }

    /// Проверка диапазонов до обращения к системе.
    pub fn validate(&self) -> Result<(), SystemError> {
        match self {
            Self::CursorSize(v) if !(1..=15).contains(v) => {
                Err(SystemError::Invalid("размер курсора 1..=15"))
            }
            Self::TextScale(v) if !(100..=225).contains(v) => {
                Err(SystemError::Invalid("масштаб текста 100..=225"))
            }
            Self::MouseSpeed(v) if !(1..=20).contains(v) => {
                Err(SystemError::Invalid("скорость мыши 1..=20"))
            }
            Self::Volume(v) if *v > 100 => Err(SystemError::Invalid("громкость 0..=100")),
            Self::Brightness(v) if *v > 100 => Err(SystemError::Invalid("яркость 0..=100")),
            Self::Wallpaper(p) => validate_wallpaper(p),
            _ => Ok(()),
        }
    }

    /// Значение, которое надо записать. `None`: его знает только система.
    #[cfg(any(windows, test))]
    pub(crate) fn value(&self) -> Option<SettingValue> {
        Some(match self {
            Self::DarkMode(d) => SettingValue::Dark {
                apps: *d,
                system: *d,
            },
            Self::CursorScheme(k) => SettingValue::Cursors(k.entries()),
            Self::CursorSize(v) | Self::TextScale(v) | Self::MouseSpeed(v) => {
                SettingValue::Number(*v)
            }
            Self::Wallpaper(p) => SettingValue::Path(p.clone()),
            Self::Volume(v) | Self::Brightness(v) => SettingValue::Percent(*v),
            Self::Mute(m)
            | Self::Wifi(m)
            | Self::Bluetooth(m)
            | Self::Playing(m)
            | Self::Mic(m) => SettingValue::Bool(*m),
            Self::Track(_) | Self::Seek(_) | Self::Output(_) => return None,
        })
    }
}

fn validate_wallpaper(p: &std::path::Path) -> Result<(), SystemError> {
    let ext_ok = p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["bmp", "jpg", "jpeg", "png"]
            .iter()
            .any(|x| e.eq_ignore_ascii_case(x))
    });
    if !p.is_absolute() && !is_windows_abs(p) {
        return Err(SystemError::Invalid("путь к обоям должен быть полным"));
    }
    if !ext_ok {
        return Err(SystemError::Invalid("обои: bmp, jpg или png"));
    }
    Ok(())
}

/// `C:\...` или `\\server\...` — полный путь Windows (на Linux `is_absolute` его не узнаёт).
fn is_windows_abs(p: &std::path::Path) -> bool {
    let s = p.to_string_lossy();
    let b = s.as_bytes();
    (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'))
        || s.starts_with(r"\\")
}

/// Запись отката: что вернуть. Сохраняется как JSON и переживает перезапуск.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Undo {
    /// Какая настройка.
    pub kind: Kind,
    /// Значение до изменения.
    pub previous: SettingValue,
    /// Что поставили мы: откат идёт, только пока стоит оно.
    pub set: SettingValue,
}

/// Итог применения.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Applied {
    /// Что стояло раньше.
    pub previous: SettingValue,
    /// Что прочитано после записи (доказательство).
    pub now: SettingValue,
    /// Как вернуть.
    pub undo: Undo,
}
