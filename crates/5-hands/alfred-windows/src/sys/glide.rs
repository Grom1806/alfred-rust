//! Окно едет по экрану: чтение рамки, перенос по кадрам, постановка на место. Дорогу и место
//! считает [`crate::glide`].

use std::thread::sleep;
use std::time::{Duration, Instant};

use ::windows::Win32::Foundation::RECT;
use ::windows::Win32::Graphics::Dwm::{
    DWMWA_EXTENDED_FRAME_BOUNDS, DwmFlush, DwmGetWindowAttribute,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
};

use super::windows::u64_to_hwnd;
use crate::glide::{Edges, Frame, Glide, size};

/// Программа молчит дольше: плавно её окно не довезти, остаётся поставить его сразу на место.
const STUCK: Duration = Duration::from_millis(120);

pub(super) fn edges(r: &RECT) -> Edges {
    [r.left, r.top, r.right, r.bottom]
}

/// Рамка окна и её видимая часть. `None`: окна уже нет.
pub(super) fn frame_of(handle: u64) -> Option<Frame> {
    let hwnd = u64_to_hwnd(handle);
    let (mut whole, mut seen) = (RECT::default(), RECT::default());
    let len = u32::try_from(size_of::<RECT>()).unwrap_or(0);
    // SAFETY: оба прямоугольника живут до конца вызовов, размер назван верно; для исчезнувшего
    // окна вернутся ошибки.
    let known = unsafe {
        GetWindowRect(hwnd, &raw mut whole).ok()?;
        let seen = (&raw mut seen).cast();
        DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, seen, len).is_ok()
    };
    Some(Frame::new(edges(&whole), known.then(|| edges(&seen))))
}

/// Поставить окно так, чтобы его видимая часть заняла `place`. Размер просится, только когда он
/// другой: иначе просьба затёрла бы тот, что программа выбрала сама на экране другого масштаба.
/// Зависшее окно нас не держит. `true`: просьба принята.
pub(super) fn put(handle: u64, frame: &Frame, place: Edges) -> bool {
    let whole = frame.around(place);
    let ([wide, high], same) = (size(whole), size(whole) == size(frame.whole));
    let mut how = SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    if same {
        how |= SWP_NOSIZE;
    }
    // SAFETY: размеры взяты у живого экрана; для исчезнувшего окна вызов вернёт ошибку.
    unsafe {
        SetWindowPos(
            u64_to_hwnd(handle),
            None,
            whole[0],
            whole[1],
            wide,
            high,
            how,
        )
    }
    .is_ok()
}

/// Везти окно по дороге `glide`. Точно на место его ставит вызвавший, даже если довезти не вышло.
///
/// Следующая просьба уходит, только когда программа исполнила прежнюю: у медленной не копится
/// очередь, и окно не доезжает её ещё секунду после конца.
pub(super) fn ride(handle: u64, glide: &Glide) {
    let start = Instant::now();
    // Откуда и куда просили, и когда.
    let mut asked: Option<([i32; 2], [i32; 2], Instant)> = None;
    while let Some(next) = glide.at(start.elapsed().as_secs_f64()) {
        let Some(frame) = frame_of(handle) else {
            return;
        };
        let [left, top, ..] = frame.whole;
        let now = [left, top];
        match asked {
            Some((from, to, at)) if now == from && now != to => {
                if at.elapsed() > STUCK {
                    return;
                }
            }
            _ if now != next => {
                if !step(handle, next) {
                    return;
                }
                asked = Some((now, next, Instant::now()));
            }
            _ => {}
        }
        next_frame();
    }
}

fn step(handle: u64, [x, y]: [i32; 2]) -> bool {
    let how = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    // SAFETY: обычная просьба о переносе; для исчезнувшего или чужого по правам окна вернётся
    // ошибка.
    unsafe { SetWindowPos(u64_to_hwnd(handle), None, x, y, 0, 0, how) }.is_ok()
}

/// Дождаться следующего кадра экрана.
fn next_frame() {
    let before = Instant::now();
    // SAFETY: функция без условий, только ждёт.
    let waited = unsafe { DwmFlush() };
    // Без сборщика кадров ждать нечего, и цикл крутился бы вхолостую.
    if waited.is_err() || before.elapsed() < Duration::from_millis(1) {
        sleep(Duration::from_millis(4));
    }
}
