//! Своё пробное окно с одной кнопкой: сюда безопасно нажимать при замере ввода без мыши.
//!
//! Окно живёт в своём потоке с циклом сообщений, считает нажатия кнопки и стоит на втором
//! экране; без второго экрана оно не открывается (кроме явного разрешения).

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, TRUE, WPARAM};
use ::windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetClientRect, GetMessageW, HMENU, MONITORINFOF_PRIMARY, MSG, PostMessageW, PostQuitMessage,
    RegisterClassExW, SW_SHOWNOACTIVATE, ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WM_CLOSE,
    WM_COMMAND, WM_DESTROY, WNDCLASSEXW, WS_CHILD, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use ::windows::core::{BOOL, w};

use super::windows::{hwnd_to_u64, u64_to_hwnd};

/// Номер кнопки в `WM_COMMAND`.
const BUTTON_ID: usize = 1001;
/// Размер окна.
const SIZE: (i32, i32) = (360, 220);

static CLICKS: AtomicU32 = AtomicU32::new(0);

/// Пробное окно.
#[derive(Debug)]
pub(crate) struct Probe {
    top: u64,
    button: u64,
    thread: Option<JoinHandle<()>>,
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND if wp.0 & 0xffff == BUTTON_ID && u32::try_from(wp.0 >> 16) == Ok(BN_CLICKED) => {
            CLICKS.fetch_add(1, Ordering::SeqCst);
            LRESULT(0)
        }
        WM_CLOSE => {
            // SAFETY: окно наше, зовётся из его потока.
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: без аргументов-указателей.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: сообщение пришло от системы, передаётся как есть.
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    // SAFETY: `data` — вектор вызвавшей функции, она ждёт конца перечисления.
    if let Some(all) = unsafe { (data.0 as *mut Vec<RECT>).as_mut() } {
        let mut info = MONITORINFO {
            cbSize: u32::try_from(size_of::<MONITORINFO>()).unwrap_or(0),
            ..MONITORINFO::default()
        };
        // SAFETY: структура заполнена по контракту.
        if unsafe { GetMonitorInfoW(m, &raw mut info) }.as_bool()
            && info.dwFlags & MONITORINFOF_PRIMARY == 0
        {
            all.push(info.rcWork);
        }
    }
    TRUE
}

/// Рабочая область первого экрана, который не основной.
fn second_screen() -> Option<RECT> {
    let mut all: Vec<RECT> = Vec::new();
    // SAFETY: колбэк живёт всю программу, вектор переживает перечисление.
    let _ =
        unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut all as isize)) };
    all.first().copied()
}

impl Probe {
    /// Открыть окно на втором экране; `here` разрешает основной (если второго нет).
    pub(crate) fn open(here: bool) -> Result<Self, &'static str> {
        let (x, y) = match second_screen() {
            Some(r) => (r.left + 80, r.top + 80),
            None if here => (80, 80),
            None => {
                return Err(
                    "второго экрана нет, пробное окно не открываю (--here разрешает основной)",
                );
            }
        };
        let (tx, rx) = mpsc::channel::<Option<(u64, u64)>>();
        let thread = thread::spawn(move || run(x, y, &tx));
        match rx.recv() {
            Ok(Some((top, button))) => Ok(Self {
                top,
                button,
                thread: Some(thread),
            }),
            _ => Err("пробное окно не открылось"),
        }
    }

    pub(crate) const fn top(&self) -> u64 {
        self.top
    }

    /// Нажатий кнопки с открытия окна.
    pub(crate) fn clicks() -> u32 {
        CLICKS.load(Ordering::SeqCst)
    }

    /// Центр кнопки в координатах клиента окна.
    pub(crate) fn button_center(&self) -> Option<(i32, i32)> {
        use ::windows::Win32::Foundation::POINT;
        use ::windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
        let mut r = RECT::default();
        // SAFETY: структуры живут до конца вызовов, окна наши.
        unsafe {
            GetClientRect(u64_to_hwnd(self.button), &raw mut r).ok()?;
            let mut p = POINT {
                x: i32::midpoint(r.left, r.right),
                y: i32::midpoint(r.top, r.bottom),
            };
            if !ClientToScreen(u64_to_hwnd(self.button), &raw mut p).as_bool()
                || !ScreenToClient(u64_to_hwnd(self.top), &raw mut p).as_bool()
            {
                return None;
            }
            Some((p.x, p.y))
        }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        // SAFETY: сообщение без указателей; окно могло уже закрыться, тогда ошибка не важна.
        let _ =
            unsafe { PostMessageW(Some(u64_to_hwnd(self.top)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(x: i32, y: i32, tx: &mpsc::Sender<Option<(u64, u64)>>) {
    // SAFETY: все вызовы из одного потока, строки статические, окна наши.
    unsafe {
        let class = w!("AlfredMouseProbe");
        let wc = WNDCLASSEXW {
            cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap_or(0),
            lpfnWndProc: Some(proc),
            lpszClassName: class,
            ..WNDCLASSEXW::default()
        };
        // Повторная регистрация вернёт 0 и это не беда: класс уже есть.
        let _ = RegisterClassExW(&raw const wc);
        let top = CreateWindowExW(
            WS_EX_TOPMOST,
            class,
            w!("Alfred mouse probe"),
            WS_OVERLAPPEDWINDOW,
            x,
            y,
            SIZE.0,
            SIZE.1,
            None,
            None,
            None,
            None,
        );
        let Ok(top) = top else {
            let _ = tx.send(None);
            return;
        };
        let button = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("BUTTON"),
            w!("Probe"),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE_BS,
            40,
            40,
            160,
            60,
            Some(top),
            Some(HMENU(BUTTON_ID as *mut core::ffi::c_void)),
            None,
            None,
        );
        let Ok(button) = button else {
            let _ = tx.send(None);
            return;
        };
        let _ = ShowWindow(top, SW_SHOWNOACTIVATE);
        let _ = tx.send(Some((hwnd_to_u64(top), hwnd_to_u64(button))));
        let mut msg = MSG::default();
        while GetMessageW(&raw mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
    }
}

const WINDOW_STYLE_BS: ::windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE =
    ::windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(BS_PUSHBUTTON as u32);
