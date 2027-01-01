//! Белый список событий журнала. Событие считается свидетельством, только если совпали
//! поставщик (`ProviderName`), номер (`Id`) и уровень 1–3. Всё остальное игнорируется:
//! так не бывает ложных «ошибок диска» из безобидных записей (например, Kernel-General 11/15).

use crate::model::{Area, Remedy, Severity};

/// Вид события.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Kind {
    DiskIo,
    FsCorrupt,
    Hardware,
    UnexpectedShutdown,
    GpuReset,
    ServiceFail,
    AppCrash,
    AppHang,
    /// Только сторож: Защитник нашёл угрозу.
    ThreatFound,
    /// Только сторож: Защитник не смог обезвредить.
    ThreatFailed,
}

impl Kind {
    /// Область, к которой относится вид.
    pub(crate) const fn area(self) -> Area {
        match self {
            Kind::AppCrash | Kind::AppHang => Area::Crashes,
            Kind::ThreatFound | Kind::ThreatFailed => Area::Defender,
            _ => Area::Events,
        }
    }

    /// Устойчивый код.
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Kind::DiskIo => "events.disk_io",
            Kind::FsCorrupt => "events.fs_corrupt",
            Kind::Hardware => "events.hardware",
            Kind::UnexpectedShutdown => "events.unexpected_shutdown",
            Kind::GpuReset => "events.gpu_reset",
            Kind::ServiceFail => "events.service_fail",
            Kind::AppCrash => "crashes.crash",
            Kind::AppHang => "crashes.hang",
            Kind::ThreatFound => "defender.threat_found",
            Kind::ThreatFailed => "defender.threat_failed",
        }
    }

    /// Заголовок.
    pub(crate) const fn title(self) -> &'static str {
        match self {
            Kind::DiskIo => "Ошибки чтения или записи диска",
            Kind::FsCorrupt => "Повреждена файловая система",
            Kind::Hardware => "Аппаратные ошибки (WHEA)",
            Kind::UnexpectedShutdown => "Неожиданные выключения",
            Kind::GpuReset => "Видеодрайвер переставал отвечать",
            Kind::ServiceFail => "Служба Windows падает",
            Kind::AppCrash => "Программа вылетает",
            Kind::AppHang => "Программа зависает",
            Kind::ThreatFound => "Защитник обнаружил угрозу",
            Kind::ThreatFailed => "Защитник не смог убрать угрозу",
        }
    }

    /// Объяснение простыми словами.
    pub(crate) const fn plain(self) -> &'static str {
        match self {
            Kind::DiskIo => {
                "Windows записала сбои обращения к диску. Разовые бывают у флешек, повторы у системного диска опасны."
            }
            Kind::FsCorrupt => {
                "NTFS сообщила о повреждении структуры тома. Сделайте копию важного, затем проверьте том."
            }
            Kind::Hardware => {
                "Процессор, память или шина сообщили об аппаратной ошибке. Часто это перегрев, разгон или износ."
            }
            Kind::UnexpectedShutdown => {
                "ПК выключался без нормального завершения: питание, перегрев или сбой драйвера."
            }
            Kind::GpuReset => {
                "Видеодрайвер зависал и перезапускался. Помогает свежий драйвер и проверка температуры."
            }
            Kind::ServiceFail => {
                "Служба Windows аварийно останавливается или не запускается несколько раз."
            }
            Kind::AppCrash => {
                "Программа аварийно закрывается. Помогает обновление или переустановка."
            }
            Kind::AppHang => {
                "Программа переставала отвечать. Помогает обновление или переустановка."
            }
            Kind::ThreatFound => {
                "Защитник сообщил об обнаружении. Это ещё не заражение: смотрите, удалена ли угроза."
            }
            Kind::ThreatFailed => {
                "Защитник пытался обезвредить угрозу и не смог. Нужна ручная проверка."
            }
        }
    }

    /// С какого числа повторов за неделю это «внимание», а не «к сведению».
    pub(crate) const fn warn_at(self) -> usize {
        match self {
            Kind::FsCorrupt | Kind::Hardware | Kind::ThreatFound | Kind::ThreatFailed => 1,
            Kind::UnexpectedShutdown => 2,
            _ => 3,
        }
    }

    /// Считать отдельно по первому параметру события (служба, программа).
    pub(crate) const fn per_subject(self) -> bool {
        matches!(self, Kind::ServiceFail | Kind::AppCrash | Kind::AppHang)
    }

    /// Важность для сторожа: одно событие уже сигнал.
    pub(crate) const fn live_severity(self) -> Severity {
        match self {
            Kind::ThreatFailed => Severity::Crit,
            Kind::FsCorrupt | Kind::Hardware | Kind::ThreatFound => Severity::Warn,
            _ => Severity::Info,
        }
    }

    /// Что можно сделать без админа.
    pub(crate) const fn remedy(self) -> Option<Remedy> {
        match self {
            Kind::DiskIo | Kind::FsCorrupt => Some(Remedy::Guide(
                "Скопируйте важные файлы на другой диск. Проверку тома (chkdsk /scan) запускайте от администратора.",
            )),
            Kind::ServiceFail => Some(Remedy::Guide(
                "Откройте services.msc, найдите службу и посмотрите вкладку «Восстановление». Перезапуск службы требует администратора.",
            )),
            Kind::ThreatFound | Kind::ThreatFailed => {
                Some(Remedy::OpenSettings(crate::model::SettingsPage::Security))
            }
            Kind::UnexpectedShutdown | Kind::Hardware | Kind::GpuReset => Some(Remedy::Guide(
                "Проверьте температуру и питание, обновите драйвер видеокарты и чипсета.",
            )),
            Kind::AppCrash | Kind::AppHang => None,
        }
    }
}

/// Правило: поставщик, его номера событий и вид.
pub(crate) struct Rule {
    pub(crate) kind: Kind,
    pub(crate) provider: &'static str,
    pub(crate) ids: &'static [u32],
}

/// Все правила. Имена поставщиков без кавычек: они вставляются в скрипт.
pub(crate) const RULES: &[Rule] = &[
    Rule {
        kind: Kind::DiskIo,
        provider: "disk",
        ids: &[7, 11, 15, 51, 153],
    },
    Rule {
        kind: Kind::FsCorrupt,
        provider: "Ntfs",
        ids: &[55],
    },
    Rule {
        kind: Kind::Hardware,
        provider: "Microsoft-Windows-WHEA-Logger",
        ids: &[1, 18, 19, 20, 46, 47],
    },
    Rule {
        kind: Kind::UnexpectedShutdown,
        provider: "Microsoft-Windows-Kernel-Power",
        ids: &[41],
    },
    Rule {
        kind: Kind::UnexpectedShutdown,
        provider: "EventLog",
        ids: &[6008],
    },
    Rule {
        kind: Kind::GpuReset,
        provider: "Display",
        ids: &[4101],
    },
    Rule {
        kind: Kind::ServiceFail,
        provider: "Service Control Manager",
        ids: &[7000, 7001, 7022, 7023, 7024, 7031, 7034],
    },
    Rule {
        kind: Kind::AppCrash,
        provider: "Application Error",
        ids: &[1000],
    },
    Rule {
        kind: Kind::AppHang,
        provider: "Application Hang",
        ids: &[1002],
    },
    Rule {
        kind: Kind::ThreatFound,
        provider: "Microsoft-Windows-Windows Defender",
        ids: &[1116],
    },
    Rule {
        kind: Kind::ThreatFailed,
        provider: "Microsoft-Windows-Windows Defender",
        ids: &[1118, 1119],
    },
];

/// Вид события, если поставщик, номер и уровень (1–3) совпали с правилом.
pub(crate) fn classify(provider: &str, id: u32, level: u8) -> Option<Kind> {
    if !(1..=3).contains(&level) {
        return None;
    }
    RULES
        .iter()
        .find(|r| r.provider == provider && r.ids.contains(&id))
        .map(|r| r.kind)
}
