//! Замер живого зеркала окна: `ALFRED_LIVE=1 alfred --bench-ui ПРОГРАММА`.
//!
//! Десять секунд опрашивает зеркало каждые 100 мс. Меняйте окно руками (печатайте, открывайте
//! меню и диалоги): на каждую перемену печатается, сколько узлов прочитано и за сколько миллисекунд,
//! рядом цена полного чтения. Тишина тоже печатается раз в секунду (цена пустого обновления).

use std::time::{Duration, Instant};

use alfred_domain::WindowRef;

/// Сколько времени идёт замер.
const SPAN: Duration = Duration::from_secs(10);
/// Как часто опрашиваем.
const STEP: Duration = Duration::from_millis(100);

/// Выполнить замер на окне `window`. Только числа: имён и текста из окна не печатается.
pub(crate) fn run(desktop: &alfred_windows::WindowsDesktop, window: WindowRef) {
    use alfred_desktop::UiHands;

    let say = |s: &str| {
        let _ = crate::setup::out::print_line(s);
    };
    desktop.turn_events(true);
    say("живое зеркало: ждём подписку на окно, затем 10 с замера; меняйте окно");
    let deadline = Duration::from_secs(5);
    let started = Instant::now();
    let mut quiet_printed = Instant::now();
    let mut full_ms = None;
    while started.elapsed() < SPAN + Duration::from_secs(3) {
        let t = Instant::now();
        match desktop.live_refresh(window, deadline) {
            Ok(d) => {
                let took = t.elapsed().as_secs_f64() * 1000.0;
                if d.full && full_ms.is_none() {
                    full_ms = Some(took);
                }
                let loud = !d.is_empty() || d.full;
                if loud || quiet_printed.elapsed() >= Duration::from_secs(1) {
                    quiet_printed = Instant::now();
                    say(&format!(
                        "живое: +{} -{} ~{}, прочитано {} узлов, {took:.1} мс{}, тишина {} мс",
                        d.added.len(),
                        d.removed.len(),
                        d.changed.len(),
                        d.nodes_read,
                        if d.full { " (целиком)" } else { "" },
                        d.quiet_ms
                    ));
                }
            }
            Err(e) => {
                say(&format!("живое: отказ: {e}"));
                break;
            }
        }
        std::thread::sleep(STEP);
    }
    if let Some(f) = full_ms {
        say(&format!("живое: первое полное чтение {f:.1} мс"));
    }
    desktop.turn_events(false);
}
