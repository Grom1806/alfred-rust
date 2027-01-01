//! Поручение с ожиданием: «скажи, когда скачается», «закроется Excel, открой Телеграм».

use serde::{Deserialize, Serialize};

use crate::{AppId, RemindDay, Target};

/// Чего ждать.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitUntil {
    /// В «Загрузках» докачался файл.
    Downloaded {
        /// Докачались все начатые, а не первый из них.
        all: bool,
    },
    /// Закончилась установка программы.
    Installed {
        /// Какой, словами хозяина; пусто - любой новой.
        name: Target,
    },
    /// У программы не осталось окон.
    Closed {
        /// Какая программа.
        app: AppId,
        /// Как её назвал хозяин.
        name: Target,
    },
    /// У программы появилось окно.
    Opened {
        /// Какая программа.
        app: AppId,
        /// Как её назвал хозяин.
        name: Target,
    },
    /// Прошло время.
    After {
        /// Секунд.
        secs: u32,
    },
    /// Наступило местное время (поля как у `ActionKind::RemindAt`).
    At {
        /// Минута суток 0..1440.
        minute: u16,
        /// Час сказан без «утра/вечера»: берётся ближайший из двух.
        either_half: bool,
        /// Сказано «завтра».
        tomorrow: bool,
    },
    /// Наступит названный день: «в пятницу в 9», «каждый день в 8». Повтор ждёт снова и снова.
    Day {
        /// Минута суток 0..1440.
        minute: u16,
        /// Какой день.
        day: RemindDay,
    },
}

/// Что сделать, дождавшись. Только названное хозяином.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitThen {
    /// Просьба словами хозяина: разбирается и проходит защиту в свой срок, как обычная.
    Ask(Target),
    /// Рассказать, что написали хозяину в названных им мессенджерах. Только прочитать: ничего не
    /// открывается, не нажимается и не отправляется. Пусто: программ он не назвал, и дело не ставится.
    ChatReport(Target),
    /// Открыть то, что установилось (название станет известно только тогда).
    OpenInstalled,
    /// Выключить или перезагрузить компьютер. «Да» спрашивают, когда ставят, а не в срок.
    Power {
        /// Перезагрузить, а не выключить.
        restart: bool,
    },
}

/// Поручение целиком.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WaitPlan {
    /// Чего ждать.
    pub until: WaitUntil,
    /// Сказать хозяину; пустой текст - своими словами, что дождался.
    pub say: Option<Target>,
    /// Сделать.
    pub then: Option<WaitThen>,
}

/// Какие ожидания снять.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitPick {
    /// Последнее поставленное: «не жди».
    Last,
    /// Все: «не жди ничего».
    All,
    /// Загрузку.
    Download,
    /// Установку.
    Install,
    /// Эту программу.
    App(AppId),
    /// Поставленное напоминание, о чём оно или на какое время; пусто: единственное.
    Reminder(Target),
    /// Дело или напоминание из расписания: «убери телеграм из расписания», «больше не открывай
    /// телеграм по утрам».
    Planned {
        /// О чём оно или на какое время; пусто: единственное.
        about: Target,
        /// Снять всё, что подходит.
        all: bool,
    },
    /// Назначенное выключение и перезагрузку.
    Power,
    /// Только то выключение, о котором Альфред уже предупредил и отсчитывает последнюю минуту.
    PowerNow,
}

/// Просьба об ожиданиях (см. `ActionKind::Wait`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitOp {
    /// Поставить.
    Start(WaitPlan),
    /// «Чего ты ждёшь?»
    List,
    /// «Что у меня по расписанию?»: дела и напоминания на время.
    Agenda,
    /// «Не жди», «отмени ожидание».
    Cancel(WaitPick),
}

impl WaitOp {
    /// Назначают ли выключение или перезагрузку.
    #[must_use]
    pub fn powers_off(&self) -> bool {
        matches!(
            self,
            Self::Start(WaitPlan {
                then: Some(WaitThen::Power { .. }),
                ..
            })
        )
    }
}

impl WaitUntil {
    /// Чего ждём, продолжение слов «жду, когда …».
    #[must_use]
    pub fn title(&self) -> String {
        match self {
            Self::Downloaded { all: false } => "скачается файл".to_owned(),
            Self::Downloaded { all: true } => "скачается всё".to_owned(),
            Self::Installed { name } if name.is_empty() => "закончится установка".to_owned(),
            Self::Installed { name } => format!("установится «{}»", name.as_str()),
            Self::Closed { name, .. } => format!("закроется «{}»", name.as_str()),
            Self::Opened { name, .. } => format!("откроется «{}»", name.as_str()),
            Self::After { .. } | Self::At { .. } | Self::Day { .. } => "наступит время".to_owned(),
        }
    }

    /// Что сказать, дождавшись, если хозяин слов не назвал.
    #[must_use]
    pub fn news(&self) -> String {
        match self {
            Self::Downloaded { all: false } => "Скачалось.".to_owned(),
            Self::Downloaded { all: true } => "Всё скачалось.".to_owned(),
            Self::Installed { name } if name.is_empty() => "Установка закончилась.".to_owned(),
            Self::Installed { name } => format!("«{}»: установка закончилась.", name.as_str()),
            Self::Closed { name, .. } => format!("«{}»: программа закрылась.", name.as_str()),
            Self::Opened { name, .. } => format!("«{}»: программа открылась.", name.as_str()),
            Self::After { .. } | Self::At { .. } | Self::Day { .. } => "Время пришло.".to_owned(),
        }
    }
}
