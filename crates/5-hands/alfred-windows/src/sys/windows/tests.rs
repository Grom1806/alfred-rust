//! Проверки файла `windows.rs`.

use ::windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GW_CHILD, GetWindow, RemovePropW, SW_SHOWNOACTIVATE, SetPropW,
    ShowWindow, WINDOW_EX_STYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use ::windows::core::w;
use alfred_desktop::{Desktop, DesktopError, OWN_PRIVATE, UiHands, UiQuery};
use alfred_domain::WindowRef;

use super::*;
use crate::WindowsDesktop;
use crate::sys::probe_window::Probe;
use crate::sys::{capture, pointer};

#[test]
fn enumerate_is_read_only_and_ok() {
    let mut v = Vec::new();
    top_level_windows(&mut v);
    // На сервере без рабочего стола окон может не быть: проверяем лишь отсутствие паники.
    let _ = v.len();
}

#[test]
fn ascii_name_rejects_non_ascii() {
    assert!(ascii_name(&[0x0436]).is_none());
    assert!(ascii_name(&[u16::from(b'a')]).is_some());
}

/// Метка ставится так же, как в `alfred-panes`.
fn mark(window: HWND, on: bool) {
    let name = w!("AlfredPrivate");
    // SAFETY: окно своё, имя живёт всю программу, значение просто число.
    let done = unsafe {
        if on {
            SetPropW(window, name, Some(HANDLE(std::ptr::dangling_mut()))).is_ok()
        } else {
            RemovePropW(window, name).is_ok()
        }
    };
    assert!(done, "метка: {on}");
}

/// Голое окно пробы: слой окна `owner` или отдельное. Закрывается раньше главного окна: иначе тому
/// пришлось бы ждать наш поток, и проверка висла бы вместо ошибки.
struct Patch(HWND);

impl Patch {
    /// Вперёд, как и окно с кодом, не выходит.
    fn open(over: WINDOW_EX_STYLE, owner: Option<HWND>) -> Self {
        let (class, side) = (w!("STATIC"), 20);
        // SAFETY: строки статические, окно своё.
        unsafe {
            let made = CreateWindowExW(
                over, class, None, WS_POPUP, 0, 0, side, side, owner, None, None, None,
            );
            let made = made.unwrap_or_else(|why| unreachable!("окно не открылось: {why}"));
            let _ = ShowWindow(made, SW_SHOWNOACTIVATE);
            Self(made)
        }
    }
}

impl Drop for Patch {
    fn drop(&mut self) {
        // SAFETY: окно создано этим же потоком.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// Личное окно Альфреда: пока метка стоит, его нет ни в списках, ни на снимке, ни в дереве, и ни
/// нажатие, ни клавиши до него не доходят. То же окно без метки обычное, как плеер, и личное окно
/// рядом ему не мешает.
#[test]
#[ignore = "открывает своё окно и выводит его вперёд"]
fn a_marked_window_is_shut_and_the_same_one_unmarked_is_not() {
    let probe = Probe::open(true).unwrap_or_else(|why| unreachable!("{why}"));
    let window = WindowRef {
        handle: probe.top(),
        pid: std::process::id(),
    };
    let top = u64_to_hwnd(window.handle);
    let layer = Patch::open(WINDOW_EX_STYLE(0), Some(top));
    // SAFETY: только чтение, окно своё.
    let button = unsafe { GetWindow(top, GW_CHILD) }.unwrap_or_default();
    assert!(bring_to_front(window.handle, true) && foreground_root() == Some(window));
    let at = probe
        .button_center()
        .and_then(|(x, y)| pointer::screen_point_of(window.handle, x, y).ok())
        .map_or_default(|p| (p.x, p.y));

    let Some(home) = crate::chord::parse_any("home") else {
        unreachable!("такая клавиша есть")
    };
    let desk = WindowsDesktop::new();
    let shut = || DesktopError::Refused(OWN_PRIVATE);
    for private in [true, false] {
        mark(top, private);
        for part in [top, button, layer.0] {
            assert_eq!(is_private(hwnd_to_u64(part)), private, "{part:?}");
        }
        let mut listed = Vec::new();
        top_level_windows(&mut listed);
        assert_eq!(listed.contains(&window), !private);
        assert_eq!(windows_over(window.handle).is_empty(), private);
        assert_eq!(desk.window_title(window) == Err(shut()), private);
        assert_eq!(
            desk.find(window, &UiQuery::new("", None)) == Err(shut()),
            private
        );
        // Поиск выше прикрыт дважды, а чтение экрана для мозга держится на одной общей защите.
        assert_eq!(desk.outside_documents(window) == Err(shut()), private);
        assert_eq!(desk.focused_value() == Err(shut()), private);
        assert_eq!(capture::window_bgrx(window.handle).is_none(), private);
        assert_eq!(pointer::tap(window.handle, at).is_err(), private);
        // Пустой текст: проверяется отказ, а клавиш на чужой стол не уходит и при ошибке.
        assert_eq!(type_text("", false) == Err(OWN_PRIVATE), private);
        assert!(!private || send_chord(&home) == Err(OWN_PRIVATE));
        assert_eq!(private_at(at.0, at.1), private);
    }

    // Окно с кодом стоит поверх остальных, а процесс у него с плеером общий.
    let code = Patch::open(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST, None);
    mark(code.0, true);
    let shown = hwnd_to_u64(code.0);
    assert!(is_private(shown) && is_visible(shown));
    assert_eq!(foreground_root(), Some(window));
    assert!(capture::window_bgrx(window.handle).is_some());
    assert!(pointer::tap(window.handle, at).is_ok());
    assert!(type_text("", false).is_ok());
    assert_ne!(desk.focused_value(), Err(shut()));
}
