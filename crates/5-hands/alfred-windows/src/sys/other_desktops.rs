//! Окна на других рабочих столах Windows (Win+Tab).

use ::windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use ::windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use ::windows::core::{GUID, IUnknown};
use alfred_domain::WindowRef;

use super::windows::u64_to_hwnd;

/// Оставить окна, которые лежат на другом рабочем столе. Спящая рамка приложения Магазина
/// скрыта так же, но другого стола у неё нет: её окном программы не считаем.
///
/// Разговор идёт в своём потоке: оболочке нужен однопоточный COM, а у потока хода он другой.
pub(crate) fn on_other_desktop(windows: Vec<WindowRef>) -> Vec<WindowRef> {
    if windows.is_empty() {
        return windows;
    }
    std::thread::spawn(move || {
        // SAFETY: поток новый, COM в нём поднимается один раз и до конца потока.
        if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_err() {
            return Vec::new();
        }
        let away = keep_away(windows);
        // SAFETY: парный к успешному CoInitializeEx; объект оболочки уже отпущен.
        unsafe { CoUninitialize() };
        away
    })
    .join()
    .unwrap_or_default()
}

fn keep_away(mut windows: Vec<WindowRef>) -> Vec<WindowRef> {
    // SAFETY: COM поднят; класс и интерфейс из описания Windows, внешнего агрегата нет.
    let desktops: ::windows::core::Result<IVirtualDesktopManager> = unsafe {
        CoCreateInstance(
            &VirtualDesktopManager,
            None::<&IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
    };
    let Ok(desktops) = desktops else {
        return Vec::new();
    };
    windows.retain(|w| {
        let hwnd = u64_to_hwnd(w.handle);
        // SAFETY: только чтение; для мёртвого или чужого окна оболочка вернёт ошибку.
        let (here, home) = unsafe {
            (
                desktops.IsWindowOnCurrentVirtualDesktop(hwnd),
                desktops.GetWindowDesktopId(hwnd),
            )
        };
        here.is_ok_and(|h| !h.as_bool()) && home.is_ok_and(|id| id != GUID::zeroed())
    });
    windows
}
