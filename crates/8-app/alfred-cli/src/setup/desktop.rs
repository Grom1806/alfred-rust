//! Стол для CLI: поддельный или настоящий, один тип для `TurnEngine` без `Box<dyn>`.

use alfred_desktop::{BackgroundClose, Desktop, DesktopError, FakeDesktop, LaunchScript};
use alfred_domain::{AppId, LaunchRef, WindowCmd, WindowRef, WindowState};

/// Программы, которые «стоят» на поддельном столе (ровно встроенный каталог намерений).
const APPS: [&str; 5] = ["notepad", "calculator", "telegram", "chrome", "explorer"];

/// Выбор стола: диспетчеризация `match`, без динамического вызова на горячем пути.
pub(crate) enum CliDesktop {
    /// Симуляция: ничего настоящего не запускается.
    Fake(FakeDesktop),
    /// Настоящий Windows (только на Windows).
    #[cfg(windows)]
    Real(alfred_windows::WindowsDesktop),
}

impl CliDesktop {
    /// Поддельный стол со всеми программами каталога.
    pub(crate) fn fake() -> Self {
        let d = FakeDesktop::new();
        for name in APPS {
            if let Some(app) = AppId::new(name) {
                d.install(app, LaunchScript::OpensWindowAfter { polls: 1 });
            }
        }
        Self::Fake(d)
    }

    /// Настоящий стол Windows.
    #[cfg(windows)]
    pub(crate) fn real() -> Self {
        Self::Real(alfred_windows::WindowsDesktop::new())
    }
}

impl CliDesktop {
    /// Есть ли у программы хоть одно окно (для проверок: чужое не трогаем). Ошибка стола - «есть».
    #[cfg(windows)]
    pub(crate) fn find_app_any(&self, app: &AppId) -> bool {
        !self.find_app(app).is_ok_and(|w| w.is_empty())
    }

    /// Что напечатано на поддельном столе (для самопроверки); у настоящего стола пусто.
    pub(crate) fn typed(&self) -> Vec<Box<str>> {
        match self {
            Self::Fake(d) => d.typed(),
            #[cfg(windows)]
            Self::Real(_) => Vec::new(),
        }
    }
}

#[cfg(windows)]
impl CliDesktop {
    /// Настоящий стол, если он выбран (чтобы подключить к нему программы из индекса).
    pub(crate) const fn windows(&self) -> Option<&alfred_windows::WindowsDesktop> {
        match self {
            Self::Real(d) => Some(d),
            Self::Fake(_) => None,
        }
    }
}

impl Desktop for CliDesktop {
    fn watch_hand(&self, on: bool) {
        match self {
            Self::Fake(d) => d.watch_hand(on),
            #[cfg(windows)]
            Self::Real(d) => d.watch_hand(on),
        }
    }
    fn owner_hand(&self) -> Option<alfred_desktop::OwnerHand> {
        match self {
            Self::Fake(d) => d.owner_hand(),
            #[cfg(windows)]
            Self::Real(d) => d.owner_hand(),
        }
    }
    fn find_app(&self, app: &AppId) -> Result<Vec<WindowRef>, DesktopError> {
        match self {
            Self::Fake(d) => d.find_app(app),
            #[cfg(windows)]
            Self::Real(d) => d.find_app(app),
        }
    }
    fn open_app(&self, app: &AppId) -> Result<LaunchRef, DesktopError> {
        match self {
            Self::Fake(d) => d.open_app(app),
            #[cfg(windows)]
            Self::Real(d) => d.open_app(app),
        }
    }
    fn windows_of(&self, launch: LaunchRef) -> Result<Vec<WindowRef>, DesktopError> {
        match self {
            Self::Fake(d) => d.windows_of(launch),
            #[cfg(windows)]
            Self::Real(d) => d.windows_of(launch),
        }
    }
    fn launch_alive(&self, launch: LaunchRef) -> Option<bool> {
        match self {
            Self::Fake(d) => d.launch_alive(launch),
            #[cfg(windows)]
            Self::Real(d) => d.launch_alive(launch),
        }
    }
    fn passed_to(&self, launch: LaunchRef) -> Vec<u32> {
        match self {
            Self::Fake(d) => d.passed_to(launch),
            #[cfg(windows)]
            Self::Real(d) => d.passed_to(launch),
        }
    }
    fn window_class(&self, window: WindowRef) -> Result<Option<Box<str>>, DesktopError> {
        match self {
            Self::Fake(d) => d.window_class(window),
            #[cfg(windows)]
            Self::Real(d) => d.window_class(window),
        }
    }
    fn stands_alone(&self, window: WindowRef) -> bool {
        match self {
            Self::Fake(d) => d.stands_alone(window),
            #[cfg(windows)]
            Self::Real(d) => d.stands_alone(window),
        }
    }
    fn observe(&self, window: WindowRef) -> Result<WindowState, DesktopError> {
        match self {
            Self::Fake(d) => d.observe(window),
            #[cfg(windows)]
            Self::Real(d) => d.observe(window),
        }
    }
    fn close(&self, window: WindowRef) -> Result<(), DesktopError> {
        match self {
            Self::Fake(d) => d.close(window),
            #[cfg(windows)]
            Self::Real(d) => d.close(window),
        }
    }
    fn close_as_admin(&self, window: WindowRef) -> alfred_desktop::AdminHelp {
        match self {
            Self::Fake(d) => d.close_as_admin(window),
            #[cfg(windows)]
            Self::Real(d) => d.close_as_admin(window),
        }
    }
    fn stop_hung_as_admin(&self, window: WindowRef) -> alfred_desktop::AdminHelp {
        match self {
            Self::Fake(d) => d.stop_hung_as_admin(window),
            #[cfg(windows)]
            Self::Real(d) => d.stop_hung_as_admin(window),
        }
    }
    fn set_state(&self, window: WindowRef, cmd: WindowCmd) -> Result<(), DesktopError> {
        match self {
            Self::Fake(d) => d.set_state(window, cmd),
            #[cfg(windows)]
            Self::Real(d) => d.set_state(window, cmd),
        }
    }
    fn standing(&self, window: WindowRef) -> Option<alfred_desktop::Standing> {
        match self {
            Self::Fake(d) => d.standing(window),
            #[cfg(windows)]
            Self::Real(d) => d.standing(window),
        }
    }
    fn stand_back(
        &self,
        window: WindowRef,
        was: &alfred_desktop::Standing,
    ) -> Result<(), DesktopError> {
        match self {
            Self::Fake(d) => d.stand_back(window, was),
            #[cfg(windows)]
            Self::Real(d) => d.stand_back(window, was),
        }
    }
    fn foreground(&self) -> Result<Option<WindowRef>, DesktopError> {
        match self {
            Self::Fake(d) => d.foreground(),
            #[cfg(windows)]
            Self::Real(d) => d.foreground(),
        }
    }
    fn type_text(&self, text: &str) -> Result<(), DesktopError> {
        match self {
            Self::Fake(d) => d.type_text(text),
            #[cfg(windows)]
            Self::Real(d) => d.type_text(text),
        }
    }
    fn type_unsent(&self, text: &str) -> Result<(), DesktopError> {
        match self {
            Self::Fake(d) => d.type_unsent(text),
            #[cfg(windows)]
            Self::Real(d) => d.type_unsent(text),
        }
    }
    fn fills_screen(&self, window: WindowRef) -> Result<bool, DesktopError> {
        match self {
            Self::Fake(d) => d.fills_screen(window),
            #[cfg(windows)]
            Self::Real(d) => d.fills_screen(window),
        }
    }
    fn responsiveness(
        &self,
        window: WindowRef,
    ) -> Result<alfred_desktop::Responsiveness, DesktopError> {
        match self {
            Self::Fake(d) => d.responsiveness(window),
            #[cfg(windows)]
            Self::Real(d) => d.responsiveness(window),
        }
    }
    fn process_windows(&self, pid: u32) -> Result<Vec<WindowRef>, DesktopError> {
        match self {
            Self::Fake(d) => d.process_windows(pid),
            #[cfg(windows)]
            Self::Real(d) => d.process_windows(pid),
        }
    }
    fn process_memory(&self, pid: u32) -> Result<Option<u64>, DesktopError> {
        match self {
            Self::Fake(d) => d.process_memory(pid),
            #[cfg(windows)]
            Self::Real(d) => d.process_memory(pid),
        }
    }
    fn installed(&self, window: WindowRef) -> Result<bool, DesktopError> {
        match self {
            Self::Fake(d) => d.installed(window),
            #[cfg(windows)]
            Self::Real(d) => d.installed(window),
        }
    }
    fn front_dialog(&self) -> Result<Option<WindowRef>, DesktopError> {
        match self {
            Self::Fake(d) => d.front_dialog(),
            #[cfg(windows)]
            Self::Real(d) => d.front_dialog(),
        }
    }
    fn dialogs_of(&self, pid: u32) -> Result<Vec<WindowRef>, DesktopError> {
        match self {
            Self::Fake(d) => d.dialogs_of(pid),
            #[cfg(windows)]
            Self::Real(d) => d.dialogs_of(pid),
        }
    }
    fn system_dialogs(&self) -> Result<Vec<WindowRef>, DesktopError> {
        match self {
            Self::Fake(d) => d.system_dialogs(),
            #[cfg(windows)]
            Self::Real(d) => d.system_dialogs(),
        }
    }
    fn window_title(&self, window: WindowRef) -> Result<Option<Box<str>>, DesktopError> {
        match self {
            Self::Fake(d) => d.window_title(window),
            #[cfg(windows)]
            Self::Real(d) => d.window_title(window),
        }
    }
    fn stacked(&self) -> Result<Vec<WindowRef>, DesktopError> {
        match self {
            Self::Fake(d) => d.stacked(),
            #[cfg(windows)]
            Self::Real(d) => d.stacked(),
        }
    }

    fn open_apps(&self) -> Result<Vec<AppId>, DesktopError> {
        match self {
            Self::Fake(d) => d.open_apps(),
            #[cfg(windows)]
            Self::Real(d) => d.open_apps(),
        }
    }
    fn window_exe(&self, window: WindowRef) -> Result<Option<Box<str>>, DesktopError> {
        match self {
            Self::Fake(d) => d.window_exe(window),
            #[cfg(windows)]
            Self::Real(d) => Desktop::window_exe(d, window),
        }
    }
    fn version_hint(&self, window: WindowRef) -> Box<str> {
        match self {
            Self::Fake(d) => d.version_hint(window),
            #[cfg(windows)]
            Self::Real(d) => Desktop::version_hint(d, window),
        }
    }
    fn background_running(&self, app: &AppId) -> Result<bool, DesktopError> {
        match self {
            Self::Fake(d) => d.background_running(app),
            #[cfg(windows)]
            Self::Real(d) => Desktop::background_running(d, app),
        }
    }
    fn processes(&self, app: &AppId) -> Vec<u32> {
        match self {
            Self::Fake(d) => d.processes(app),
            #[cfg(windows)]
            Self::Real(d) => Desktop::processes(d, app),
        }
    }
    fn close_background(&self, app: &AppId) -> Result<BackgroundClose, DesktopError> {
        match self {
            Self::Fake(d) => d.close_background(app),
            #[cfg(windows)]
            Self::Real(d) => Desktop::close_background(d, app),
        }
    }
}
