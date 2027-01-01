use serde::{Deserialize, Serialize};

use crate::AppId;

/// Ссылка на окно рабочего стола. Живёт, пока живо окно.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WindowRef {
    /// Дескриптор окна (HWND в Windows).
    pub handle: u64,
    /// Процесс, которому принадлежит окно.
    pub pid: u32,
}

impl WindowRef {
    /// «Окна нет»: ставится в доказательство, когда у программы нет ни одного окна.
    /// Настоящий дескриптор окна никогда не нулевой.
    pub const NONE: Self = Self { handle: 0, pid: 0 };
}

/// Ссылка на запущенный процесс.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LaunchRef {
    /// Номер процесса, который вернул запуск.
    pub pid: u32,
}

/// Что видно в окне при наблюдении. Без содержимого: только то, что нужно для проверки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowState {
    /// Чьё это окно на самом деле (по исполняемому файлу процесса).
    pub app: AppId,
    /// Видимо ли окно.
    pub visible: bool,
    /// Свёрнуто ли окно.
    pub minimized: bool,
    /// Развёрнуто ли окно на весь экран.
    pub maximized: bool,
    /// На дополнительном ли экране окно; `None`: не прочитано или окно свёрнуто.
    #[serde(default)]
    pub second_screen: Option<bool>,
}

impl WindowState {
    /// Состояние для доказательства «окна нет»: невидимо, не свёрнуто, не развёрнуто.
    pub const fn gone(app: AppId) -> Self {
        Self {
            app,
            visible: false,
            minimized: false,
            maximized: false,
            second_screen: None,
        }
    }
}

/// Команда окну (см. `Desktop::set_state` в крейте рабочего стола).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowCmd {
    /// Свернуть.
    Minimize,
    /// Развернуть на весь экран.
    Maximize,
    /// Вернуть из свёрнутого, вывести вперёд и отдать ввод.
    Focus,
    /// Вернуть обычный размер (из свёрнутого и развёрнутого).
    Restore,
    /// Занять левую половину рабочей области своего экрана.
    SnapLeft,
    /// Занять правую половину рабочей области своего экрана.
    SnapRight,
    /// Перенести на другой экран, не меняя окна впереди.
    OtherScreen,
    /// Поставить на основной экран; уже там - не трогать.
    MainScreen,
    /// Поставить на дополнительный экран; уже там - не трогать.
    SecondScreen,
    /// Уменьшить; развёрнутое получает свой обычный размер.
    Shrink,
    /// Увеличить в пределах своего экрана.
    Grow,
}
