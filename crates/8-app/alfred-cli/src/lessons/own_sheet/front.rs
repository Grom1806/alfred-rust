//! Кто впереди и как вывести вперёд только что открытое своё окно.

use std::path::Path;
use std::time::{Duration, Instant};

use alfred_desktop::Desktop;
use alfred_domain::{WindowCmd, WindowRef};
use alfred_windows::WindowsDesktop;

use super::{FRONT_WAIT, OwnSheet, POLL};

/// Столько ждём, что окно выйдет вперёд само.
const RISE_WAIT: Duration = Duration::from_secs(1);

/// Процесс и имя его файла: заголовка в отчёте не бывает, в нём может быть документ хозяина.
pub(crate) fn who(desktop: &WindowsDesktop, window: WindowRef) -> String {
    let exe = desktop.exe_path(window);
    let name = exe.as_deref().and_then(Path::file_name);
    let name = name.map_or_else(|| "имя не прочитано".into(), |n| n.to_string_lossy());
    format!("процесс {}, {name}", window.pid)
}

/// Строка отчёта: сколько окон у программы и кто впереди.
pub(super) fn scene(desktop: &WindowsDesktop, windows: &[WindowRef]) -> String {
    let front = desktop.foreground().ok().flatten();
    let front = front.map_or_else(|| "никого".to_owned(), |w| who(desktop, w));
    format!("окон программы {}, впереди {front}", windows.len())
}

impl OwnSheet {
    /// Дождаться, что окно только что открытой программы впереди. Windows не пускает вперёд окно,
    /// которое открыл фоновый процесс: тогда оно один раз выводится само. До запуска программы не
    /// было, поэтому единственное её окно своё; чужие окна не меняются. `behind` стояло впереди до
    /// запуска: вышло вперёд что-то третье, значит фокус у него не забирается.
    pub(super) fn rise(
        desktop: &WindowsDesktop,
        windows: &dyn Fn() -> Vec<WindowRef>,
        stop: &dyn Fn() -> bool,
        tell: &dyn Fn(&str),
        first: WindowRef,
        behind: Option<WindowRef>,
    ) {
        let began = Instant::now();
        let mut raised = false;
        let same = || {
            let front = desktop.foreground().ok().flatten();
            front.is_none() || front == behind
        };
        while Self::front(desktop, windows).is_none() && !stop() && began.elapsed() < FRONT_WAIT {
            if !raised && began.elapsed() >= RISE_WAIT && *windows() == [first] && same() {
                raised = true;
                let took = desktop.set_state(first, WindowCmd::Focus).is_ok();
                let took = if took { "принято" } else { "отказ" };
                tell(&format!("вывожу своё окно вперёд: {took}"));
            }
            std::thread::sleep(POLL);
        }
        tell(&scene(desktop, &windows()));
    }
}
