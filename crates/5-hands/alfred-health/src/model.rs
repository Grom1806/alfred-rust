//! Данные отчёта: что проверили, что нашли и чем это доказано.

use serde::Serialize;

/// Область осмотра.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    /// Журнал событий Windows: система.
    Events,
    /// Падения и зависания программ.
    Crashes,
    /// Защитник Windows.
    Defender,
    /// Диски: место и состояние.
    Disk,
    /// Ожидание перезагрузки.
    Reboot,
    /// Автозагрузка.
    Startup,
    /// Звуковые устройства.
    Audio,
}

impl Area {
    /// Все области в порядке показа.
    pub const ALL: [Area; 7] = [
        Area::Events,
        Area::Crashes,
        Area::Defender,
        Area::Disk,
        Area::Reboot,
        Area::Startup,
        Area::Audio,
    ];

    /// Название для хозяина.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Area::Events => "Журнал событий",
            Area::Crashes => "Падения программ",
            Area::Defender => "Защитник",
            Area::Disk => "Диски",
            Area::Reboot => "Перезагрузка",
            Area::Startup => "Автозагрузка",
            Area::Audio => "Звук",
        }
    }
}

/// Важность находки. Порядок: `Info < Warn < Crit`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// К сведению или «не уверен».
    Info,
    /// Стоит заняться.
    Warn,
    /// Подтверждённая беда.
    Crit,
}

impl Severity {
    /// Короткая метка для строки отчёта.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Severity::Info => "инфо",
            Severity::Warn => "внимание",
            Severity::Crit => "беда",
        }
    }
}

/// Одно доказательство: откуда взято и что именно увидели.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Evidence {
    /// Источник (журнал, класс WMI, ключ реестра).
    pub source: &'static str,
    /// Что прочитано.
    pub detail: Box<str>,
}

impl Evidence {
    /// Новое доказательство.
    #[must_use]
    pub fn new(source: &'static str, detail: impl Into<Box<str>>) -> Self {
        Self {
            source,
            detail: detail.into(),
        }
    }
}

/// Страницы «Параметров» Windows, которые Альфред может открыть сам. Список закрытый.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsPage {
    /// Звук.
    Sound,
    /// Центр обновления.
    WindowsUpdate,
    /// Автозагрузка приложений.
    StartupApps,
    /// Память и очистка.
    Storage,
    /// Безопасность Windows.
    Security,
}

impl SettingsPage {
    /// Адрес для открытия; только из этого списка.
    #[must_use]
    pub const fn uri(self) -> &'static str {
        match self {
            SettingsPage::Sound => "ms-settings:sound",
            SettingsPage::WindowsUpdate => "ms-settings:windowsupdate",
            SettingsPage::StartupApps => "ms-settings:startupapps",
            SettingsPage::Storage => "ms-settings:storagesense",
            SettingsPage::Security => "windowsdefender:",
        }
    }
}

/// Починка без прав администратора. Защиту Windows она не меняет никогда.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Remedy {
    /// Открыть страницу «Параметров», где хозяин решает сам.
    OpenSettings(SettingsPage),
    /// Шаг, который делает хозяин (в том числе тот, что требует администратора).
    Guide(&'static str),
}

/// Находка осмотра.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// Область.
    pub area: Area,
    /// Важность.
    pub severity: Severity,
    /// Устойчивый код находки.
    pub id: &'static str,
    /// Заголовок в одну строку.
    pub title: Box<str>,
    /// Объяснение простыми словами.
    pub plain: Box<str>,
    /// Чем подтверждено; у находки всегда хотя бы одно.
    pub evidence: Vec<Evidence>,
    /// Что можно сделать без админа.
    pub remedy: Option<Remedy>,
}

impl Finding {
    /// Находка без починки.
    #[must_use]
    pub fn new(
        area: Area,
        severity: Severity,
        id: &'static str,
        title: impl Into<Box<str>>,
        plain: impl Into<Box<str>>,
        evidence: Vec<Evidence>,
    ) -> Self {
        Self {
            area,
            severity,
            id,
            title: title.into(),
            plain: plain.into(),
            evidence,
            remedy: None,
        }
    }

    /// Добавляет починку.
    #[must_use]
    pub fn with_remedy(mut self, remedy: Remedy) -> Self {
        self.remedy = Some(remedy);
        self
    }
}

/// Область, которую не удалось осмотреть.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Skipped {
    /// Область.
    pub area: Area,
    /// Почему (без вывода пробы).
    pub reason: Box<str>,
}

/// Итог осмотра.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    /// Находки: сначала самые важные.
    pub findings: Vec<Finding>,
    /// Области, которые осмотрены (по ним нет находок — значит там чисто).
    pub checked: Vec<Area>,
    /// Области, которые осмотреть не вышло.
    pub skipped: Vec<Skipped>,
}

impl Report {
    /// Самая высокая важность среди находок.
    #[must_use]
    pub fn worst(&self) -> Option<Severity> {
        self.findings.iter().map(|f| f.severity).max()
    }
}
