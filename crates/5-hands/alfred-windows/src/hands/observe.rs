//! Снимок дерева окна и изучение программы.

use std::time::Duration;

use alfred_desktop::DesktopError;
use alfred_domain::WindowRef;

use super::{FIND_MARGIN, POOL, pool_error, uia_error};
use crate::desktop::WindowsDesktop;

impl alfred_desktop::UiSnapshot for WindowsDesktop {
    fn snapshot(
        &self,
        window: WindowRef,
        limits: alfred_desktop::SnapshotLimits,
        deadline: Duration,
    ) -> Result<Vec<alfred_desktop::RawNode>, DesktopError> {
        let r = POOL.run(deadline + FIND_MARGIN, move |uia| {
            uia.snapshot(window.handle, limits.max_nodes, deadline)
                .map_err(uia_error)
        });
        r.map_err(pool_error)?
    }
}

impl alfred_desktop::UiExplore for WindowsDesktop {
    fn can_explore(&self, window: WindowRef) -> bool {
        window.pid != std::process::id()
            && !crate::sys::is_elevated(window.pid)
            && !crate::sys::is_private(window.handle)
    }

    /// Изучение идёт в своём потоке с низким приоритетом и своим UI Automation: рабочие потоки
    /// рук остаются свободными для хозяина. Окна самого Альфреда и окна с повышенными правами
    /// не изучаются никогда.
    fn explore(
        &self,
        window: WindowRef,
        limits: alfred_desktop::ExploreLimits,
        known: &[(u32, u64)],
        abort: &(dyn Fn() -> bool + Sync),
    ) -> Result<alfred_desktop::Explored, DesktopError> {
        if window.pid == std::process::id() {
            return Err(DesktopError::Refused("окно самого Альфреда"));
        }
        if crate::sys::is_elevated(window.pid) {
            return Err(DesktopError::Refused(alfred_desktop::ELEVATED));
        }
        std::thread::scope(|s| {
            s.spawn(|| {
                crate::sys::explore_window(window.handle, limits, known, &abort).map_err(uia_error)
            })
            .join()
            .unwrap_or(Err(DesktopError::Unavailable))
        })
    }
}
