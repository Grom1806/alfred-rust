//! Реализация [`Desktop`] для Windows.

use std::sync::{Arc, PoisonError, RwLock};

use alfred_desktop::{Desktop, DesktopError};
use alfred_domain::{AppId, LaunchRef, WindowCmd, WindowRef, WindowState};

use crate::apps::AppTable;
#[cfg(windows)]
use crate::apps::WindowProbe;

/// Рабочий стол Windows. О системе помнит таблицу программ из индекса и окна своих
/// запусков: каждый вызов смотрит на окна заново. Копии делят эту память.
///
/// На не-Windows все методы возвращают [`DesktopError::Unavailable`].
#[derive(Debug, Clone)]
pub struct WindowsDesktop {
    apps: Arc<RwLock<AppTable>>,
    /// Окна от наших запусков, которые по таблице не узнать.
    #[cfg_attr(not(windows), allow(dead_code))]
    raised: Arc<crate::raised::Raised>,
    /// Кого звать, когда хозяин просит перенести окно.
    #[cfg_attr(not(windows), allow(dead_code))]
    escort: Option<crate::Escort>,
}

impl Default for WindowsDesktop {
    fn default() -> Self {
        Self {
            apps: Arc::default(),
            raised: crate::raised::Raised::shared(),
            escort: None,
        }
    }
}

impl WindowsDesktop {
    /// Новый рабочий стол без программ из индекса (только встроенные).
    pub fn new() -> Self {
        Self::default()
    }

    /// Тот же стол, но окно, которое он переносит, провожает `escort`.
    #[must_use]
    pub fn with_escort(mut self, escort: crate::Escort) -> Self {
        self.escort = Some(escort);
        self
    }

    /// Подменить таблицу программ из индекса: после этого `find_app`/`open_app` понимают
    /// и их имена. Вызывается из любого потока.
    pub fn set_apps(&self, table: AppTable) {
        *self.apps.write().unwrap_or_else(PoisonError::into_inner) = table;
    }

    /// Имена и слова программ из индекса, см. [`AppTable::listings`].
    #[must_use]
    pub fn app_listings(&self) -> Vec<crate::apps::Listing> {
        let apps = self.apps.read().unwrap_or_else(PoisonError::into_inner);
        apps.listings()
    }

    /// Сколько программ из индекса известно столу.
    pub fn apps_len(&self) -> usize {
        self.apps
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// Известна ли программа столу: встроенная или из уже загруженной таблицы. Для неизвестной
    /// пустой ответ `find_app` не значит, что её окон нет.
    #[must_use]
    pub fn knows_app(&self, app: &AppId) -> bool {
        crate::catalog::launch_command(app.as_str()).is_some()
            || self
                .apps
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(app)
                .is_some()
    }

    /// Название программы из таблицы, как в меню «Пуск». `None`: её там нет.
    #[must_use]
    pub fn app_name(&self, app: &AppId) -> Option<Box<str>> {
        let apps = self.apps.read().unwrap_or_else(PoisonError::into_inner);
        apps.entry(app).map(|entry| entry.name.clone())
    }

    /// Где лежит значок программы, каким его видно в Windows ([`AppTable::icon_of`]). Это путь на
    /// диске хозяина: ни на экран, ни в журнал он не идёт.
    #[must_use]
    pub fn app_icon(&self, app: &AppId) -> Option<Box<str>> {
        let windows = std::env::var_os("SystemRoot").map(std::path::PathBuf::from);
        let apps = self.apps.read().unwrap_or_else(PoisonError::into_inner);
        apps.icon_of(app, windows.as_deref())
    }

    /// Закрывает ли окно весь монитор без обычного «развёрнуто» (игра, полноэкранное видео).
    /// Вне Windows всегда `false`.
    pub fn is_fullscreen(&self, window: WindowRef) -> bool {
        #[cfg(windows)]
        {
            crate::sys::is_fullscreen(window.handle)
        }
        #[cfg(not(windows))]
        {
            let _ = window;
            false
        }
    }

    /// Работает ли программа окна с повышенными правами: её дерево интерфейса читать нельзя.
    /// Вне Windows всегда `false`.
    pub fn is_elevated(&self, window: WindowRef) -> bool {
        #[cfg(windows)]
        {
            crate::sys::is_elevated(window.pid)
        }
        #[cfg(not(windows))]
        {
            let _ = window;
            false
        }
    }

    /// Есть ли второй экран: уроки без слова хозяина идут только там.
    #[cfg(windows)]
    #[must_use]
    pub fn second_screen(&self) -> bool {
        crate::sys::has_second()
    }

    /// Стоит ли окно на втором экране.
    #[cfg(windows)]
    #[must_use]
    pub fn on_second_screen(&self, window: WindowRef) -> bool {
        crate::sys::on_second(window.handle)
    }

    /// Убрать окно урока с основного экрана на второй. `true`: оно не на основном.
    #[cfg(windows)]
    #[must_use]
    pub fn move_aside(&self, window: WindowRef) -> bool {
        crate::sys::aside(window.handle)
    }

    /// Полный путь файла программы окна; `None`: к процессу нет доступа.
    #[cfg(windows)]
    #[must_use]
    pub fn exe_path(&self, window: WindowRef) -> Option<std::path::PathBuf> {
        crate::sys::exe_path(window.pid).map(Into::into)
    }

    /// Подсказка версии программы окна (размер и время exe-файла); пустая, если не прочиталась.
    /// По ней фоновое обучение карт понимает, что программа обновилась.
    pub fn version_hint(&self, window: WindowRef) -> Box<str> {
        #[cfg(windows)]
        {
            crate::sys::exe_version_hint(window.pid)
                .unwrap_or_default()
                .into()
        }
        #[cfg(not(windows))]
        {
            let _ = window;
            Box::default()
        }
    }

    /// Работа с таблицей под блокировкой чтения.
    #[cfg(windows)]
    fn with_apps<R>(&self, f: impl FnOnce(&AppTable) -> R) -> R {
        f(&self.apps.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Exe процессов программы, которые можно закрыть без окна (см. `background::exes_of`).
    #[cfg(windows)]
    fn background_exes(&self, app: &AppId) -> (Vec<String>, Option<String>) {
        let entry = self.with_apps(|t| t.entry(app).cloned());
        let exes = crate::background::exes_of(app, entry.as_ref());
        let Some(entry) = entry else {
            return (exes, None);
        };
        // Программа из индекса без пути цели не определяется: вслепую не закрываем.
        match crate::app_index::target_of(&entry) {
            Some(target) => (exes, Some(target)),
            None => (Vec::new(), None),
        }
    }

    /// Окна программы среди `all`, порядок прежний. `here`: это все окна текущего рабочего стола,
    /// и память о своих запусках сверяется с ними (по окнам другого стола она бы всё забыла).
    #[cfg(windows)]
    fn only_of(&self, app: &AppId, mut all: Vec<WindowRef>, here: bool) -> Vec<WindowRef> {
        if crate::catalog::launch_command(app.as_str()).is_none() {
            // Программа из индекса: окна узнаём по таблице (имя процесса, рамка UWP, заголовок).
            let Some(entry) = self.with_apps(|t| t.entry(app).cloned()) else {
                // Программа без ярлыка: своё имя она получила от процесса.
                all.retain(|w| self.by_exe(*w).as_ref() == Some(app));
                return all;
            };
            // Программе без ярлыка имя даёт процесс, а описания в файле может не быть: окно
            // нашего запуска запоминаем, даже когда оно и так подходит.
            let raised = if here && entry.is_tool() {
                self.raised.windows(app, &all, self)
            } else {
                Vec::new()
            };
            let (own, rest): (Vec<_>, Vec<_>) = all.into_iter().partition(|w| {
                raised.contains(w) || probe(*w, |p| crate::apps::window_matches(&entry, p))
            });
            if !own.is_empty() {
                return own;
            }
            if here {
                let raised = self.raised.windows(app, &rest, self);
                if !raised.is_empty() {
                    return raised;
                }
            }
            return rest
                .into_iter()
                .filter(|w| {
                    crate::apps::titled_as(&crate::sys::window_title(w.handle), &entry.name)
                        && self.by_launcher(*w).as_ref() == Some(app)
                })
                .collect();
        }
        all.retain(|w| catalog_app(*w) == Some(app.as_str()));
        // Рабочий стол и панель задач — окна `explorer.exe`, но не окна программы «Проводник».
        all.retain(|w| {
            !crate::sys::window_class(w.handle)
                .is_some_and(|c| alfred_desktop::is_shell_surface(&c))
        });
        all
    }

    /// Чьё окно, по таблице программ из индекса.
    #[cfg(windows)]
    fn identify(&self, window: WindowRef) -> Option<AppId> {
        self.with_apps(|t| {
            if t.is_empty() {
                return None;
            }
            probe(window, |p| t.identify(p).cloned())
        })
    }

    /// То же, но среди ярлыков на файл с одним именем (32 и 64 бита, две версии программы) выбор по
    /// полному пути процесса: иначе «открой вторую» всегда кончалось словами «запустилось не то».
    /// Путь ни с одним не сошёлся (пускатель): первая по таблице, как раньше.
    #[cfg(windows)]
    fn named(&self, window: WindowRef) -> Option<AppId> {
        let first = self.identify(window)?;
        let twins = self.with_apps(|t| t.twins(&first));
        if twins.is_empty() {
            return Some(first);
        }
        let asked = self.raised.claimed(window);
        if let Some(app) = asked.filter(|a| twins.iter().any(|(id, _)| id == a)) {
            return Some(app);
        }
        let mine = crate::sys::exe_path(window.pid).and_then(|exe| {
            twins.into_iter().find(|(_, entry)| {
                crate::app_index::target_of(entry).is_some_and(|t| t.eq_ignore_ascii_case(&exe))
            })
        });
        let app = mine.map_or(first, |(id, _)| id);
        self.raised.claim(&app, window);
        Some(app)
    }

    /// Программа, чей ярлык ведёт на пускатель, а окно рисует сосед по папке (`soffice.exe` и
    /// `soffice.bin`), кто бы её ни открыл: название стоит в заголовке, окно не личное и не
    /// другой известной программы.
    #[cfg(windows)]
    fn by_launcher(&self, window: WindowRef) -> Option<AppId> {
        use crate::raised::Kin as _;
        let title = crate::sys::window_title(window.handle);
        let called = self.with_apps(|t| {
            t.titled(&title)
                .into_iter()
                .map(|(id, entry)| (id.clone(), entry.clone()))
                .collect::<Vec<_>>()
        });
        if called.is_empty() || self.foreign(window) {
            return None;
        }
        called.into_iter().find_map(|(id, entry)| {
            let target = crate::app_index::target_of(&entry)?;
            self.beside(window, &target).then(|| {
                self.raised.claim(&id, window);
                id
            })
        })
    }

    /// Имя программы, которой нет ни в каталоге, ни в «Пуске» (переносная, игра, инструмент), по
    /// её процессу. Общее имя на всех смешало бы их карты и выученные команды.
    ///
    /// Файл переносной программы зовут как угодно (`tg.exe`), поэтому с личными списками
    /// сверяется и описание внутри него. Описание личное или его нет — имени тоже нет, и программа
    /// остаётся закрытой для снимков и обучения.
    #[cfg(windows)]
    fn by_exe(&self, window: WindowRef) -> Option<AppId> {
        let exe = crate::sys::exe_file(window.pid)?;
        // Рамка приложений Магазина одна на всех: имени программы в ней нет.
        if exe == "applicationframehost.exe" {
            return None;
        }
        let stem = exe.strip_suffix(".exe").unwrap_or(&exe);
        let known = crate::sys::exe_description(window.pid)
            .is_some_and(|about| !about.iter().any(|a| alfred_app_maps::private_about(a)));
        // Имя файла само в списке личных: оно и закрывает программу.
        if !known && alfred_app_maps::may_capture(stem) {
            return None;
        }
        Some(self.with_apps(|t| {
            AppId::from_name(stem, |id| {
                AppId::new(id).is_some_and(|id| t.entry(&id).is_some_and(|e| !e.is_tool()))
            })
        }))
    }
}

/// Окно личной программы, по имени файла или по описанию в нём. Чужого имени оно не получает, кто
/// бы его ни запустил. Без описания это неизвестно, и окно личным не считается.
#[cfg(windows)]
fn personal(window: WindowRef) -> bool {
    crate::sys::exe_file(window.pid).is_some_and(|exe| !alfred_app_maps::may_capture(&exe))
        || crate::sys::exe_description(window.pid)
            .is_some_and(|about| about.iter().any(|a| alfred_app_maps::private_about(a)))
}

/// Встроенная программа окна по процессу. Рамка приложений Магазина одна на всех, поэтому у неё
/// спрашиваем процесс внутри: окно Калькулятора принадлежит рамке, а не `CalculatorApp.exe`.
#[cfg(windows)]
fn catalog_app(window: WindowRef) -> Option<&'static str> {
    crate::sys::exe_app(window.pid).or_else(|| {
        crate::sys::exe_file(window.pid)
            .filter(|exe| exe == "applicationframehost.exe")
            .and_then(|_| crate::sys::frame_child_pid(window.handle, window.pid))
            .and_then(crate::sys::exe_app)
    })
}

/// Собрать сведения об окне и отдать их `f`: процесс, процесс за рамкой UWP, заголовок.
#[cfg(windows)]
fn probe<R>(window: WindowRef, f: impl FnOnce(&WindowProbe<'_>) -> R) -> R {
    let exe = crate::sys::exe_file(window.pid);
    let child = exe
        .as_deref()
        .filter(|e| *e == "applicationframehost.exe")
        .and_then(|_| crate::sys::frame_child_pid(window.handle, window.pid));
    let frame_child = child.and_then(crate::sys::exe_file);
    let aumid = crate::sys::process_aumid(child.unwrap_or(window.pid));
    let title = crate::sys::window_title(window.handle);
    f(&WindowProbe {
        exe: exe.as_deref(),
        frame_child_exe: frame_child.as_deref(),
        aumid: aumid.as_deref(),
        title: &title,
    })
}

/// Имя для окон, у которых и процесс не узнать (например, запущенных от администратора). Оно
/// закрыто для снимков и обучения.
#[cfg(windows)]
const UNKNOWN_APP: &str = "unknown";

#[cfg(windows)]
impl crate::raised::Kin for WindowsDesktop {
    fn descends(&self, pid: u32, launched: u32) -> bool {
        crate::sys::descends(pid, launched)
    }

    fn beside(&self, window: WindowRef, target: &str) -> bool {
        !crate::background::shared_folder(target)
            && crate::sys::exe_path(window.pid)
                .is_some_and(|exe| crate::background::same_folder(&exe, target))
    }

    fn foreign(&self, window: WindowRef) -> bool {
        crate::sys::window_title(window.handle).trim().is_empty()
            || catalog_app(window).is_some()
            || self.identify(window).is_some()
            || personal(window)
    }

    fn another(&self, window: WindowRef, app: &AppId) -> bool {
        let title = crate::sys::window_title(window.handle);
        self.with_apps(|t| t.names_another(&title, app))
    }
}

#[cfg(windows)]
impl Desktop for WindowsDesktop {
    fn watch_hand(&self, on: bool) {
        crate::sys::watch_hand(on);
    }

    fn owner_hand(&self) -> Option<alfred_desktop::OwnerHand> {
        crate::sys::owner_hand()
    }

    fn find_app(&self, app: &AppId) -> Result<Vec<WindowRef>, DesktopError> {
        let mut here = Vec::new();
        crate::sys::top_level_windows(&mut here);
        let here = self.only_of(app, here, true);
        if !here.is_empty() {
            return Ok(here);
        }
        // На этом рабочем столе окон нет: программа может быть открыта на другом.
        let mut hidden = Vec::new();
        crate::sys::cloaked_windows(&mut hidden);
        Ok(crate::sys::on_other_desktop(
            self.only_of(app, hidden, false),
        ))
    }

    fn open_app(&self, app: &AppId) -> Result<LaunchRef, DesktopError> {
        let Some(cmd) = crate::catalog::launch_command(app.as_str()) else {
            // Программа из индекса: запуск ярлыка или AUMID. Процесс 0 — оболочка передала запуск
            // чужому процессу; окно тогда ищется через `find_app`.
            let entry = self
                .with_apps(|t| t.entry(app).cloned())
                .ok_or_else(|| DesktopError::NotInstalled(app.clone()))?;
            let mut known = Vec::new();
            crate::sys::top_level_windows(&mut known);
            let pid = crate::app_index::launch(&entry)?;
            let target = crate::app_index::target_of(&entry);
            self.raised.begin(app, pid, target, known);
            return Ok(LaunchRef { pid });
        };
        match crate::sys::launch(cmd) {
            Ok(pid) => Ok(LaunchRef { pid }),
            Err(crate::sys::LaunchFail::NotFound) => Err(DesktopError::NotInstalled(app.clone())),
            Err(crate::sys::LaunchFail::Other(why)) => Err(DesktopError::LaunchFailed(why)),
        }
    }

    fn windows_of(&self, launch: LaunchRef) -> Result<Vec<WindowRef>, DesktopError> {
        let mut all = Vec::new();
        crate::sys::top_level_windows(&mut all);
        all.retain(|w| w.pid == launch.pid);
        Ok(all)
    }

    fn launch_alive(&self, launch: LaunchRef) -> Option<bool> {
        // 0: запуск передала оболочка, чей это процесс, неизвестно. Сам запускающий файл часто
        // уходит сразу, а окно готовит поднятый им процесс (LibreOffice, игры, Java): пока жив он,
        // программа ещё открывается.
        (launch.pid != 0)
            .then(|| crate::sys::is_alive(launch.pid) || crate::sys::left_behind(launch.pid))
    }

    fn passed_to(&self, launch: LaunchRef) -> Vec<u32> {
        if launch.pid == 0 {
            return Vec::new();
        }
        crate::sys::passed_to(launch.pid)
    }

    fn observe(&self, window: WindowRef) -> Result<WindowState, DesktopError> {
        if !crate::sys::is_window(window.handle) {
            return Err(DesktopError::WindowGone);
        }
        let app = match catalog_app(window) {
            // Личное окно самого Альфреда: неизвестная программа закрыта от мозга целиком, даже при
            // полном доступе.
            _ if crate::sys::is_private(window.handle) => AppId::new(UNKNOWN_APP),
            Some(name) => AppId::new(name),
            None => self
                .named(window)
                .or_else(|| self.raised.owner(window, self))
                .or_else(|| self.by_launcher(window))
                .or_else(|| self.by_exe(window))
                .or_else(|| AppId::new(UNKNOWN_APP)),
        }
        .ok_or(DesktopError::Unavailable)?;
        Ok(WindowState {
            app,
            visible: crate::sys::is_visible(window.handle),
            minimized: crate::sys::is_iconic(window.handle),
            maximized: crate::sys::is_zoomed(window.handle),
            second_screen: (!crate::sys::is_iconic(window.handle))
                .then(|| crate::sys::on_second(window.handle)),
        })
    }

    fn close(&self, window: WindowRef) -> Result<(), DesktopError> {
        if !crate::sys::is_window(window.handle) {
            return Err(DesktopError::WindowGone);
        }
        if crate::sys::post_close(window.handle) {
            Ok(())
        } else if self.is_elevated(window) {
            // Диспетчер задач: Windows не пропускает просьбу к программе выше правами.
            Err(DesktopError::Refused(alfred_desktop::ELEVATED))
        } else {
            Err(DesktopError::Refused("окно не приняло просьбу закрыться"))
        }
    }

    fn close_as_admin(&self, window: WindowRef) -> alfred_desktop::AdminHelp {
        crate::admin::help(
            window,
            alfred_admin_close::protocol::Ask::Close {
                hwnd: window.handle,
            },
        )
    }

    fn stop_hung_as_admin(&self, window: WindowRef) -> alfred_desktop::AdminHelp {
        crate::admin::help(
            window,
            alfred_admin_close::protocol::Ask::Stop {
                hwnd: window.handle,
                pid: window.pid,
            },
        )
    }

    fn set_state(&self, window: WindowRef, cmd: WindowCmd) -> Result<(), DesktopError> {
        use crate::sys::Show;
        let h = window.handle;
        let escort = self.escort.as_ref();
        if !crate::sys::is_window(h) {
            return Err(DesktopError::WindowGone);
        }
        let accepted = match cmd {
            WindowCmd::Minimize => crate::sys::show(h, Show::Minimize),
            WindowCmd::Maximize => crate::sys::show(h, Show::Maximize),
            WindowCmd::Restore => crate::sys::show(h, Show::Restore),
            WindowCmd::SnapLeft => crate::sys::snap(h, true, escort),
            WindowCmd::SnapRight => crate::sys::snap(h, false, escort),
            WindowCmd::OtherScreen => crate::sys::to_other(h, escort),
            WindowCmd::MainScreen => crate::sys::to_named(h, true, escort),
            WindowCmd::SecondScreen => crate::sys::to_named(h, false, escort),
            WindowCmd::Shrink => crate::sys::resize(h, false),
            WindowCmd::Grow => crate::sys::resize(h, true),
            WindowCmd::Focus => {
                // Свёрнутое окно сперва возвращаем, потом выводим вперёд.
                if crate::sys::is_iconic(h) {
                    crate::sys::show(h, Show::Restore);
                }
                crate::sys::bring_to_front(h, true)
            }
        };
        if accepted {
            Ok(())
        } else if matches!(
            cmd,
            WindowCmd::Minimize
                | WindowCmd::Maximize
                | WindowCmd::Restore
                | WindowCmd::SnapLeft
                | WindowCmd::SnapRight
        ) && self.is_elevated(window)
        {
            // У остальных команд бывает и другая причина: нет второго экрана.
            Err(DesktopError::Refused(alfred_desktop::ELEVATED))
        } else {
            Err(DesktopError::Refused("окно не приняло команду"))
        }
    }

    fn standing(&self, window: WindowRef) -> Option<alfred_desktop::Standing> {
        crate::sys::standing(window.handle)
    }

    fn stand_back(
        &self,
        window: WindowRef,
        was: &alfred_desktop::Standing,
    ) -> Result<(), DesktopError> {
        if !crate::sys::is_window(window.handle) {
            Err(DesktopError::WindowGone)
        } else if crate::sys::stand_back(window.handle, was, self.escort.as_ref()) {
            Ok(())
        } else if self.is_elevated(window) {
            Err(DesktopError::Refused(alfred_desktop::ELEVATED))
        } else {
            Err(DesktopError::Refused("окно не встало на прежнее место"))
        }
    }

    fn foreground(&self) -> Result<Option<WindowRef>, DesktopError> {
        Ok(crate::sys::foreground_root())
    }

    fn dialogs_of(&self, pid: u32) -> Result<Vec<WindowRef>, DesktopError> {
        Ok(crate::sys::dialogs_of(pid))
    }

    fn system_dialogs(&self) -> Result<Vec<WindowRef>, DesktopError> {
        Ok(crate::sys::system_dialogs())
    }

    fn front_dialog(&self) -> Result<Option<WindowRef>, DesktopError> {
        Ok(crate::sys::front_dialog())
    }

    fn process_windows(&self, pid: u32) -> Result<Vec<WindowRef>, DesktopError> {
        let mut all = Vec::new();
        crate::sys::top_level_windows(&mut all);
        all.retain(|w| w.pid == pid);
        all.extend(crate::sys::dialogs_of(pid));
        Ok(all)
    }

    fn process_memory(&self, pid: u32) -> Result<Option<u64>, DesktopError> {
        Ok(crate::sys::process_memory(pid))
    }

    fn type_text(&self, text: &str) -> Result<(), DesktopError> {
        crate::sys::type_text(text, false).map_err(DesktopError::Refused)
    }

    fn type_unsent(&self, text: &str) -> Result<(), DesktopError> {
        crate::sys::type_text(text, true).map_err(DesktopError::Refused)
    }

    fn fills_screen(&self, window: WindowRef) -> Result<bool, DesktopError> {
        if !crate::sys::is_window(window.handle) {
            return Err(DesktopError::WindowGone);
        }
        Ok(crate::machine::fills_screen(window.handle))
    }

    fn responsiveness(
        &self,
        window: WindowRef,
    ) -> Result<alfred_desktop::Responsiveness, DesktopError> {
        Ok(crate::responsive::responds(
            window.handle,
            crate::responsive::PROBE_MS,
        ))
    }

    fn window_title(&self, window: WindowRef) -> Result<Option<Box<str>>, DesktopError> {
        if !crate::sys::is_window(window.handle) {
            return Err(DesktopError::WindowGone);
        }
        // Отказ, а не «заголовка нет»: по нему исполнитель узнаёт причину и называет её.
        if crate::sys::is_private(window.handle) {
            return Err(DesktopError::Refused(alfred_desktop::OWN_PRIVATE));
        }
        let title = crate::sys::window_title(window.handle);
        Ok((!title.is_empty()).then(|| title.into_boxed_str()))
    }

    fn window_exe(&self, window: WindowRef) -> Result<Option<Box<str>>, DesktopError> {
        if !crate::sys::is_window(window.handle) {
            return Err(DesktopError::WindowGone);
        }
        Ok(crate::sys::exe_file(window.pid).map(String::into_boxed_str))
    }

    fn installed(&self, window: WindowRef) -> Result<bool, DesktopError> {
        if !crate::sys::is_window(window.handle) {
            return Err(DesktopError::WindowGone);
        }
        // У пакета программ ярлык ведёт на один файл, а окно рисует его сосед (`soffice.bin`).
        let named = || {
            crate::sys::exe_file(window.pid).is_some_and(|f| self.with_apps(|t| t.lists_file(&f)))
        };
        Ok(catalog_app(window).is_some()
            || self.identify(window).is_some()
            || self.raised.owner(window, self).is_some()
            || named())
    }

    fn window_class(&self, window: WindowRef) -> Result<Option<Box<str>>, DesktopError> {
        if !crate::sys::is_window(window.handle) {
            return Err(DesktopError::WindowGone);
        }
        Ok(crate::sys::window_class(window.handle).map(String::into_boxed_str))
    }

    fn stands_alone(&self, window: WindowRef) -> bool {
        crate::sys::stands_alone(window.handle)
    }

    fn version_hint(&self, window: WindowRef) -> Box<str> {
        WindowsDesktop::version_hint(self, window)
    }

    fn background_running(&self, app: &AppId) -> Result<bool, DesktopError> {
        Ok(!self.processes(app).is_empty())
    }

    fn processes(&self, app: &AppId) -> Vec<u32> {
        let (exes, target) = self.background_exes(app);
        crate::sys::pids_of(&exes, target.as_deref())
    }

    fn close_background(
        &self,
        app: &AppId,
    ) -> Result<alfred_desktop::BackgroundClose, DesktopError> {
        let (exes, target) = self.background_exes(app);
        Ok(crate::sys::close_background(&exes, target.as_deref()))
    }

    fn stacked(&self) -> Result<Vec<WindowRef>, DesktopError> {
        let mut all = Vec::new();
        crate::sys::top_level_windows(&mut all);
        all.retain(|w| {
            !crate::sys::is_iconic(w.handle)
                && !crate::sys::window_class(w.handle)
                    .is_some_and(|c| alfred_desktop::is_shell_surface(&c))
        });
        Ok(all)
    }

    fn open_apps(&self) -> Result<Vec<AppId>, DesktopError> {
        let mut all = Vec::new();
        crate::sys::top_level_windows(&mut all);
        let mut apps: Vec<AppId> = Vec::new();
        for w in all {
            if crate::sys::window_class(w.handle)
                .is_some_and(|c| alfred_desktop::is_shell_surface(&c))
            {
                continue;
            }
            let app = catalog_app(w)
                .and_then(AppId::new)
                .or_else(|| self.named(w))
                .or_else(|| self.raised.owner(w, self))
                .or_else(|| self.by_launcher(w));
            if let Some(app) = app
                && !apps.contains(&app)
            {
                apps.push(app);
            }
        }
        Ok(apps)
    }
}

#[cfg(not(windows))]
impl Desktop for WindowsDesktop {
    fn watch_hand(&self, _on: bool) {}
    fn owner_hand(&self) -> Option<alfred_desktop::OwnerHand> {
        None
    }
    fn find_app(&self, _app: &AppId) -> Result<Vec<WindowRef>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn open_app(&self, _app: &AppId) -> Result<LaunchRef, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn windows_of(&self, _launch: LaunchRef) -> Result<Vec<WindowRef>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn observe(&self, _window: WindowRef) -> Result<WindowState, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn close(&self, _window: WindowRef) -> Result<(), DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn close_as_admin(&self, _window: WindowRef) -> alfred_desktop::AdminHelp {
        alfred_desktop::AdminHelp::None
    }
    fn stop_hung_as_admin(&self, _window: WindowRef) -> alfred_desktop::AdminHelp {
        alfred_desktop::AdminHelp::None
    }
    fn set_state(&self, _window: WindowRef, _cmd: WindowCmd) -> Result<(), DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn standing(&self, _window: WindowRef) -> Option<alfred_desktop::Standing> {
        None
    }
    fn stand_back(
        &self,
        _window: WindowRef,
        _was: &alfred_desktop::Standing,
    ) -> Result<(), DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn foreground(&self) -> Result<Option<WindowRef>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn dialogs_of(&self, _pid: u32) -> Result<Vec<WindowRef>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn system_dialogs(&self) -> Result<Vec<WindowRef>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn front_dialog(&self) -> Result<Option<WindowRef>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn process_windows(&self, _pid: u32) -> Result<Vec<WindowRef>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn process_memory(&self, _pid: u32) -> Result<Option<u64>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn type_text(&self, _text: &str) -> Result<(), DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn type_unsent(&self, _text: &str) -> Result<(), DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn launch_alive(&self, _launch: LaunchRef) -> Option<bool> {
        None
    }
    fn passed_to(&self, _launch: LaunchRef) -> Vec<u32> {
        Vec::new()
    }
    fn window_title(&self, _window: WindowRef) -> Result<Option<Box<str>>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn stacked(&self) -> Result<Vec<WindowRef>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn open_apps(&self) -> Result<Vec<AppId>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn window_exe(&self, _window: WindowRef) -> Result<Option<Box<str>>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn installed(&self, _window: WindowRef) -> Result<bool, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn window_class(&self, _window: WindowRef) -> Result<Option<Box<str>>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn stands_alone(&self, _window: WindowRef) -> bool {
        false
    }
    fn version_hint(&self, _window: WindowRef) -> Box<str> {
        Box::default()
    }
    fn fills_screen(&self, _window: WindowRef) -> Result<bool, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn responsiveness(
        &self,
        _window: WindowRef,
    ) -> Result<alfred_desktop::Responsiveness, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn background_running(&self, _app: &AppId) -> Result<bool, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn processes(&self, _app: &AppId) -> Vec<u32> {
        Vec::new()
    }
    fn close_background(
        &self,
        _app: &AppId,
    ) -> Result<alfred_desktop::BackgroundClose, DesktopError> {
        Err(DesktopError::Unavailable)
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn stub_is_unavailable() {
        let d = WindowsDesktop::new();
        let app = AppId::new("notepad").unwrap_or_else(|| unreachable!());
        assert_eq!(d.find_app(&app), Err(DesktopError::Unavailable));
        assert_eq!(d.open_app(&app), Err(DesktopError::Unavailable));
        let w = WindowRef { handle: 1, pid: 1 };
        assert_eq!(d.close(w), Err(DesktopError::Unavailable));
        assert_eq!(
            d.set_state(w, WindowCmd::Focus),
            Err(DesktopError::Unavailable)
        );
        assert_eq!(d.foreground(), Err(DesktopError::Unavailable));
        assert_eq!(d.type_text("привет"), Err(DesktopError::Unavailable));
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn enumerating_windows_is_ok() {
        let app = AppId::new("notepad").unwrap_or_else(|| unreachable!());
        assert!(WindowsDesktop::new().find_app(&app).is_ok());
    }

    #[test]
    fn dead_window_is_gone() {
        let d = WindowsDesktop::new();
        let r = d.observe(WindowRef { handle: 1, pid: 0 });
        assert_eq!(r, Err(DesktopError::WindowGone));
    }

    #[test]
    #[ignore = "открывает настоящее окно Блокнота"]
    fn open_notepad_returns_pid() {
        let app = AppId::new("notepad").unwrap_or_else(|| unreachable!());
        assert!(WindowsDesktop::new().open_app(&app).is_ok());
    }
}

#[cfg(test)]
mod one_memory {
    use alfred_domain::{AppId, WindowRef};

    use super::WindowsDesktop;

    /// 24.12: исполнитель открыл Draw, а руки рисования со своей ручкой стола его окна не нашли, и
    /// рисунок открылся в «Фотографиях».
    #[test]
    fn a_window_known_to_one_handle_is_known_to_all() {
        struct Kin;
        impl crate::raised::Kin for Kin {
            fn descends(&self, _pid: u32, _launched: u32) -> bool {
                false
            }
            fn beside(&self, _window: WindowRef, _target: &str) -> bool {
                false
            }
            fn foreign(&self, _window: WindowRef) -> bool {
                false
            }
            fn another(&self, _window: WindowRef, _app: &AppId) -> bool {
                false
            }
        }
        let window = WindowRef { handle: 7, pid: 7 };
        let Some(app) = AppId::new("sketch") else {
            unreachable!("имя верное")
        };
        WindowsDesktop::new().raised.claim(&app, window);
        assert_eq!(WindowsDesktop::new().raised.owner(window, &Kin), Some(app));
    }
}
