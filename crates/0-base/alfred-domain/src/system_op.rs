//! Системные места и питание: страницы настроек, Корзина, диспетчер задач, блокировка, сон,
//! выключение. Чистые данные: к системе домен не обращается.

use serde::{Deserialize, Serialize};

/// Страница настроек Windows, которую можно открыть (`ms-settings:`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsPage {
    /// Wi-Fi.
    Wifi,
    /// Сеть вообще.
    Network,
    /// Bluetooth.
    Bluetooth,
    /// Режим полёта.
    Airplane,
    /// Экран и яркость.
    Display,
    /// Ночной свет.
    NightLight,
    /// Звук.
    Sound,
    /// Экономия заряда.
    Battery,
    /// Уведомления и «не беспокоить».
    Notifications,
    /// Обои и оформление.
    Personalization,
    /// Обновление Windows.
    Update,
    /// Мышь и тачпад.
    Mouse,
    /// Хранилище и очистка диска.
    Storage,
    /// Сами «Параметры», без выбора страницы.
    Home,
}

impl SettingsPage {
    /// Адрес страницы для оболочки. Только эти строки: чужой текст в оболочку не уходит.
    #[must_use]
    pub const fn uri(self) -> &'static str {
        match self {
            Self::Wifi => "ms-settings:network-wifi",
            Self::Network => "ms-settings:network",
            Self::Bluetooth => "ms-settings:bluetooth",
            Self::Airplane => "ms-settings:network-airplanemode",
            Self::Display => "ms-settings:display",
            Self::NightLight => "ms-settings:nightlight",
            Self::Sound => "ms-settings:sound",
            Self::Battery => "ms-settings:batterysaver",
            Self::Notifications => "ms-settings:notifications",
            Self::Personalization => "ms-settings:personalization-background",
            Self::Update => "ms-settings:windowsupdate",
            Self::Mouse => "ms-settings:mousetouchpad",
            Self::Storage => "ms-settings:storagesense",
            Self::Home => "ms-settings:",
        }
    }
}

/// Что сделать с системой (см. `ActionKind::System`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemOp {
    /// Открыть страницу настроек. Переключатель на ней хозяин нажимает сам.
    Settings(SettingsPage),
    /// Открыть Корзину.
    RecycleBin,
    /// Открыть диск в Проводнике. Буква латинская заглавная, как в пути.
    Drive(char),
    /// Открыть диспетчер задач.
    TaskManager,
    /// Сказать, какие программы больше всего грузят процессор и память.
    Load,
    /// Очистить Корзину насовсем.
    EmptyRecycleBin,
    /// Свернуть все окна: показать рабочий стол.
    ShowDesktop,
    /// Свернуть все окна, кроме того, что впереди.
    OnlyFront,
    /// Вернуть окна, свёрнутые прошлой просьбой.
    RestoreWindows,
    /// Снимок экрана самой Windows: файл ложится в её папку «Снимки экрана».
    Screenshot,
    /// Заблокировать компьютер.
    Lock,
    /// Спящий режим.
    Sleep,
    /// Выйти из учётной записи.
    SignOut,
    /// Перезагрузить.
    Restart,
    /// Выключить.
    Shutdown,
    /// Отозвать выключение или перезагрузку, пока идёт отсрочка.
    AbortShutdown,
    /// Запускать ли самого Альфреда вместе с Windows.
    Autostart(bool),
}

impl SystemOp {
    /// Теряется ли что-то необратимо или обрывается работа хозяина: такое спрашивает «да».
    #[must_use]
    pub const fn destructive(self) -> bool {
        matches!(
            self,
            Self::EmptyRecycleBin | Self::SignOut | Self::Restart | Self::Shutdown
        )
    }
}
