//! Ожидание только что открытой программы: окно впереди, лист показан, палитра собралась.

use alfred_desktop::{Desktop, UiElement, UiHands, UiQuery};
use alfred_domain::{WindowCmd, WindowRef};

use crate::dabs::Dabs;
use crate::paint::DrawError;
use crate::palette::find_palette;
use crate::plan::CanvasRect;
use crate::run::{DrawIo, Stop};
use crate::scene::Rgb;
use crate::sheet::find_canvas;

/// Сколько ждём, пока интерфейс новой программы соберётся, мс.
const UI_READY_MS: u64 = 10_000;
/// Сколько ждём, пока окно выйдет вперёд, и через сколько просим снова, мс.
const FOCUS_WAIT_MS: u64 = 3000;
const FOCUS_AGAIN_MS: u64 = 1000;
/// Сколько ждём, пока программа покажет лист, мс.
const SHEET_WAIT_MS: u64 = 3000;

/// Вывести окно вперёд и дождаться этого.
pub(crate) fn bring_front(
    desktop: &impl Desktop,
    io: &mut dyn DrawIo,
    window: WindowRef,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), DrawError> {
    let mut waited = 0;
    // Стояло впереди до просьбы: если вышло что-то третье, фокус у него не забираем.
    let behind = io.foreground();
    let _ = desktop.set_state(window, WindowCmd::Focus);
    while io.foreground() != Some(window) {
        if cancelled() {
            return Err(DrawError::Stopped(Stop::Cancelled));
        }
        if waited >= FOCUS_WAIT_MS {
            return Err(DrawError::NoFocus);
        }
        io.pause_ms(50);
        waited += 50;
        // Система могла не выпустить окно с первого раза.
        if waited % FOCUS_AGAIN_MS == 0 && io.foreground() == behind {
            let _ = desktop.set_state(window, WindowCmd::Focus);
        }
    }
    Ok(())
}

/// Дождаться листа: он рисуется позже заголовка окна, а поверх него может гаснуть подсказка. С
/// красками лист готов, только когда видны и они.
pub(crate) fn wait_sheet(
    io: &mut dyn DrawIo,
    window: WindowRef,
    dabs: Option<&Dabs>,
    cancelled: &dyn Fn() -> bool,
) -> Result<CanvasRect, DrawError> {
    let mut waited = 0;
    loop {
        let win = io.window_rect(window).ok_or(DrawError::NoFocus)?;
        let canvas = find_canvas(io, win);
        let ready = canvas.is_some_and(|c| dabs.is_none_or(|d| d.locate(io, c).is_some()));
        if ready || waited >= SHEET_WAIT_MS {
            return canvas.ok_or(DrawError::NoCanvas);
        }
        if cancelled() {
            return Err(DrawError::Stopped(Stop::Cancelled));
        }
        io.pause_ms(200);
        waited += 200;
    }
}

/// Интерфейс только что открытой программы собирается не сразу: ждём палитру до срока.
pub(crate) fn wait_palette<D: UiHands>(
    desktop: &D,
    io: &mut dyn DrawIo,
    window: WindowRef,
    cancelled: &dyn Fn() -> bool,
) -> Vec<(Rgb, UiElement)> {
    let mut palette = Vec::new();
    let mut waited = 0;
    while palette.is_empty() && waited <= UI_READY_MS && !cancelled() {
        let els = desktop
            .find(window, &UiQuery::new("", None))
            .unwrap_or_default();
        palette = find_palette(io, &els);
        if palette.is_empty() {
            io.pause_ms(400);
            waited += 400;
        }
    }
    palette
}
