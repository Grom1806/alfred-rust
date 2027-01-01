//! [`Desktop`] для поддельного стола.

use super::{BackgroundScript, CloseScript, FakeDesktop, Hand, LaunchScript, Pending};
use crate::{AdminHelp, BackgroundClose, Desktop, DesktopError, Standing};
use alfred_domain::{AppId, LaunchRef, WindowCmd, WindowRef, WindowState};

impl Desktop for FakeDesktop {
    fn watch_hand(&self, _on: bool) {
        if let Hand::Seen(hand) = &mut self.lock().hand {
            *hand = crate::OwnerHand::default();
        }
    }

    fn owner_hand(&self) -> Option<crate::OwnerHand> {
        match self.lock().hand {
            Hand::Seen(hand) => Some(hand),
            Hand::Hidden => None,
        }
    }

    fn version_hint(&self, _window: WindowRef) -> Box<str> {
        Box::default()
    }

    fn background_running(&self, app: &AppId) -> Result<bool, DesktopError> {
        Ok(self.lock().background.contains_key(app))
    }

    fn processes(&self, app: &AppId) -> Vec<u32> {
        let mut s = self.lock();
        match s.background_leaving.get_mut(app) {
            Some(0) => {
                s.background.remove(app);
            }
            Some(left) => *left -= 1,
            None => {}
        }
        // Номер вне тех, что стол раздаёт окнам.
        s.background
            .contains_key(app)
            .then_some(u32::MAX)
            .into_iter()
            .collect()
    }

    fn close_background(&self, app: &AppId) -> Result<BackgroundClose, DesktopError> {
        let mut s = self.lock();
        let Some(script) = s.background.get(app).copied() else {
            return Ok(BackgroundClose::NotRunning);
        };
        s.background_asks += 1;
        match script {
            BackgroundScript::ClosesGracefully => {
                s.background.remove(app);
                Ok(BackgroundClose::Closed)
            }
            BackgroundScript::NeedsTerminate => {
                s.terminations += 1;
                s.background.remove(app);
                Ok(BackgroundClose::Closed)
            }
            BackgroundScript::AsksToSave => Ok(BackgroundClose::Asks),
            BackgroundScript::Untouchable => Ok(BackgroundClose::Survived),
        }
    }

    fn window_exe(&self, window: WindowRef) -> Result<Option<Box<str>>, DesktopError> {
        // Как в Windows: у живого окна программа известна, даже если тест её не назвал.
        Ok(Some(
            self.lock()
                .exes
                .get(&window.handle)
                .cloned()
                .unwrap_or_else(|| "fake.exe".into()),
        ))
    }

    fn installed(&self, window: WindowRef) -> Result<bool, DesktopError> {
        Ok(!self.lock().strangers.contains(&window.handle))
    }

    fn window_class(&self, window: WindowRef) -> Result<Option<Box<str>>, DesktopError> {
        Ok(self.lock().classes.get(&window.handle).cloned())
    }

    fn stands_alone(&self, window: WindowRef) -> bool {
        self.lock().alone.contains(&window.handle)
    }

    fn window_title(&self, window: WindowRef) -> Result<Option<Box<str>>, DesktopError> {
        Ok(self.lock().titles.get(&window.handle).cloned())
    }

    fn open_apps(&self) -> Result<Vec<AppId>, DesktopError> {
        let s = self.lock();
        let mut apps: Vec<AppId> = Vec::new();
        for w in s.windows.iter().filter(|w| !w.minimized) {
            if !apps.contains(&w.app) {
                apps.push(w.app.clone());
            }
        }
        Ok(apps)
    }

    fn stacked(&self) -> Result<Vec<WindowRef>, DesktopError> {
        let s = self.lock();
        let mut all = s.refs(|w| !w.minimized);
        // Новые окна ложатся сверху, а окно впереди выше всех.
        all.reverse();
        all.sort_by_key(|w| s.foreground != Some(w.handle));
        Ok(all)
    }

    fn find_app(&self, app: &AppId) -> Result<Vec<WindowRef>, DesktopError> {
        let mut s = self.lock();
        s.tick();
        Ok(s.refs(|w| &w.app == app))
    }

    fn open_app(&self, app: &AppId) -> Result<LaunchRef, DesktopError> {
        let mut s = self.lock();
        let script = s
            .scripts
            .get(app)
            .cloned()
            .ok_or_else(|| DesktopError::NotInstalled(app.clone()))?;
        if let LaunchScript::Fails(e) = script {
            return Err(e);
        }
        let count = s.launches.entry(app.clone()).or_insert(0);
        *count += 1;
        let first = *count == 1;
        let keys = s.keys_at_launch;
        if let Hand::Seen(hand) = &mut s.hand {
            hand.keys += keys;
        }
        let pid = s.next();
        match script {
            LaunchScript::OpensWindowAfter { polls } => s.pending.push(Pending {
                pid,
                app: app.clone(),
                polls_left: polls,
            }),
            LaunchScript::OpensOther { app: other } => s.pending.push(Pending {
                pid,
                app: other,
                polls_left: 0,
            }),
            LaunchScript::OpensSecondTime if !first => s.pending.push(Pending {
                pid,
                app: app.clone(),
                polls_left: 0,
            }),
            LaunchScript::OpensSecondTime
            | LaunchScript::NothingAppears
            | LaunchScript::Fails(_) => {}
        }
        Ok(LaunchRef { pid })
    }

    fn launch_alive(&self, _launch: LaunchRef) -> Option<bool> {
        Some(self.lock().launch_alive)
    }

    fn passed_to(&self, _launch: LaunchRef) -> Vec<u32> {
        self.lock().passed.clone()
    }

    fn windows_of(&self, launch: LaunchRef) -> Result<Vec<WindowRef>, DesktopError> {
        let mut s = self.lock();
        s.tick();
        Ok(s.refs(|w| w.pid == launch.pid))
    }

    fn observe(&self, window: WindowRef) -> Result<WindowState, DesktopError> {
        let mut s = self.lock();
        match s.leaving.get_mut(&window.handle) {
            Some(0) => s.windows.retain(|w| w.handle != window.handle),
            Some(looks) => *looks -= 1,
            None => {}
        }
        let shown = s.windows.len();
        let all = s.windows.iter().chain(&s.tray).enumerate();
        all.into_iter()
            .find(|(_, w)| w.handle == window.handle)
            .map(|(at, w)| WindowState {
                app: w.app.clone(),
                visible: at < shown,
                minimized: w.minimized,
                maximized: w.maximized,
                second_screen: (!w.minimized).then_some(w.second),
            })
            .ok_or(DesktopError::WindowGone)
    }

    fn close(&self, window: WindowRef) -> Result<(), DesktopError> {
        let mut s = self.lock();
        let idx = s
            .windows
            .iter()
            .position(|w| w.handle == window.handle)
            .ok_or(DesktopError::WindowGone)?;
        let app = s.windows[idx].app.clone();
        *s.closes.entry(app.clone()).or_insert(0) += 1;
        match s.close_scripts.get(&app).copied().unwrap_or_default() {
            CloseScript::Closes => {
                s.windows.remove(idx);
                s.step_back(window.handle);
            }
            script @ (CloseScript::ToTray | CloseScript::HidesAndAsks) => {
                if script == CloseScript::HidesAndAsks {
                    let dialog = u64::from(s.next());
                    s.dialogs.push((dialog, window.pid));
                }
                let hidden = s.windows.remove(idx);
                s.tray.push(hidden);
                s.background.insert(app, BackgroundScript::ClosesGracefully);
            }
            CloseScript::ClosesAfter(looks) => {
                s.leaving.insert(window.handle, looks);
            }
            CloseScript::AsksToSave => {
                let dialog = u64::from(s.next());
                if !s.dialogs.iter().any(|(_, pid)| *pid == window.pid) {
                    s.dialogs.push((dialog, window.pid));
                }
            }
            CloseScript::Ignores => {}
            CloseScript::Admin | CloseScript::AdminHelped | CloseScript::AdminHung => {
                return Err(DesktopError::Refused(crate::ELEVATED));
            }
        }
        Ok(())
    }

    fn close_as_admin(&self, window: WindowRef) -> AdminHelp {
        self.admin_help(window, CloseScript::AdminHelped, AdminHelp::Asked)
    }

    fn stop_hung_as_admin(&self, window: WindowRef) -> AdminHelp {
        self.admin_help(window, CloseScript::AdminHung, AdminHelp::Stopped)
    }

    fn set_state(&self, window: WindowRef, cmd: WindowCmd) -> Result<(), DesktopError> {
        let mut s = self.lock();
        let refuse = s.refuse_focus;
        if s.deaf > 0 {
            s.deaf -= 1;
            s.commands += 1;
            return Ok(());
        }
        let w = s
            .windows
            .iter_mut()
            .find(|w| w.handle == window.handle)
            .ok_or(DesktopError::WindowGone)?;
        let handle = w.handle;
        match cmd {
            WindowCmd::SnapLeft => w.left = 0,
            WindowCmd::SnapRight => w.left = 1280,
            _ => {}
        }
        match cmd {
            WindowCmd::Minimize => w.minimized = true,
            WindowCmd::Maximize => {
                w.minimized = false;
                w.maximized = true;
            }
            WindowCmd::Focus => w.minimized = false,
            WindowCmd::OtherScreen => w.second = !w.second,
            WindowCmd::MainScreen => w.second = false,
            WindowCmd::SecondScreen => w.second = true,
            WindowCmd::Restore
            | WindowCmd::SnapLeft
            | WindowCmd::SnapRight
            | WindowCmd::Shrink
            | WindowCmd::Grow => {
                w.minimized = false;
                w.maximized = false;
            }
        }
        s.commands += 1;
        match cmd {
            WindowCmd::Focus if !refuse => s.raise(handle),
            WindowCmd::Minimize => s.step_back(handle),
            _ => {}
        }
        Ok(())
    }

    fn standing(&self, window: WindowRef) -> Option<Standing> {
        let s = self.lock();
        let w = s.windows.iter().find(|w| w.handle == window.handle)?;
        let left = w.left + if w.second { 2560 } else { 0 };
        Some(Standing {
            place: crate::UiRect {
                left,
                top: 0,
                right: left + 1280,
                bottom: 1400,
            },
            minimized: w.minimized,
            maximized: w.maximized,
        })
    }

    fn stand_back(&self, window: WindowRef, was: &Standing) -> Result<(), DesktopError> {
        let mut s = self.lock();
        let w = s
            .windows
            .iter_mut()
            .find(|w| w.handle == window.handle)
            .ok_or(DesktopError::WindowGone)?;
        w.second = was.place.left >= 2560;
        w.left = was.place.left % 2560;
        (w.minimized, w.maximized) = (was.minimized, was.maximized);
        let handle = w.handle;
        s.commands += 1;
        if was.minimized {
            s.step_back(handle);
        } else {
            s.raise(handle);
        }
        Ok(())
    }

    fn foreground(&self) -> Result<Option<WindowRef>, DesktopError> {
        let s = self.lock();
        Ok(s.foreground.and_then(|h| {
            s.windows.iter().find(|w| w.handle == h).map(|w| WindowRef {
                handle: w.handle,
                pid: w.pid,
            })
        }))
    }

    fn process_windows(&self, pid: u32) -> Result<Vec<WindowRef>, DesktopError> {
        let s = self.lock();
        let mut all: Vec<WindowRef> = s
            .windows
            .iter()
            .filter(|w| w.pid == pid)
            .map(|w| WindowRef {
                handle: w.handle,
                pid,
            })
            .collect();
        all.extend(
            s.dialogs
                .iter()
                .filter(|(_, p)| *p == pid)
                .map(|&(handle, pid)| WindowRef { handle, pid }),
        );
        Ok(all)
    }

    fn process_memory(&self, _pid: u32) -> Result<Option<u64>, DesktopError> {
        Ok(None)
    }

    fn front_dialog(&self) -> Result<Option<WindowRef>, DesktopError> {
        let front = self.foreground()?;
        let s = self.lock();
        Ok(front.filter(|w| s.classes.get(&w.handle).is_some_and(|c| &**c == "#32770")))
    }

    fn dialogs_of(&self, pid: u32) -> Result<Vec<WindowRef>, DesktopError> {
        let s = self.lock();
        Ok(s.dialogs
            .iter()
            .filter(|(_, p)| *p == pid)
            .map(|&(handle, pid)| WindowRef { handle, pid })
            .collect())
    }

    fn system_dialogs(&self) -> Result<Vec<WindowRef>, DesktopError> {
        let s = self.lock();
        let mut all = s.refs(|_| true);
        all.retain(|w| {
            s.classes
                .get(&w.handle)
                .is_some_and(|c| &**c == crate::DIALOG)
        });
        all.truncate(crate::SYSTEM_DIALOGS);
        Ok(all)
    }

    fn fills_screen(&self, window: WindowRef) -> Result<bool, DesktopError> {
        Ok(self.lock().full.contains(&window.handle))
    }

    fn responsiveness(&self, window: WindowRef) -> Result<crate::Responsiveness, DesktopError> {
        let s = self.lock();
        if s.leaving.contains_key(&window.handle) {
            return Ok(crate::Responsiveness {
                latency_ms: 100,
                hung: false,
            });
        }
        Ok(s.responsive
            .get(&window.handle)
            .copied()
            .unwrap_or_default())
    }

    fn type_text(&self, text: &str) -> Result<(), DesktopError> {
        let mut s = self.lock();
        if s.type_fails {
            return Err(DesktopError::Refused("ввод отклонён"));
        }
        let front = s.foreground;
        s.typed_into.push(front);
        s.typed.push(text.into());
        Ok(())
    }

    /// Shift+Enter виден в набранном как `⇧` перед переводом строки.
    fn type_unsent(&self, text: &str) -> Result<(), DesktopError> {
        self.type_text(&text.replace('\n', "⇧\n"))
    }
}

impl FakeDesktop {
    /// Помощник: окно со сценарием `goes` от этой просьбы уходит, другое остаётся.
    fn admin_help(&self, window: WindowRef, goes: CloseScript, told: AdminHelp) -> AdminHelp {
        let mut s = self.lock();
        let Some(idx) = s.windows.iter().position(|w| w.handle == window.handle) else {
            return AdminHelp::None;
        };
        let script = s.close_scripts.get(&s.windows[idx].app).copied();
        if !matches!(
            script,
            Some(CloseScript::AdminHelped | CloseScript::AdminHung)
        ) {
            return AdminHelp::None;
        }
        if script == Some(goes) {
            s.windows.remove(idx);
        }
        told
    }
}
