//! Что Windows говорит окну и что оно отвечает: мышь, клавиши, края, размер.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::mem::size_of;
use std::path::PathBuf;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{ScreenToClient, ValidateRect};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
    TrackMouseEvent, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE,
    VK_HOME, VK_INSERT, VK_LEFT, VK_MENU, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetClientRect, GetCursorPos, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION,
    HTCLIENT, HTLEFT, HTMAXBUTTON, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IDC_ARROW, IDC_CROSS,
    IDC_HAND, IDC_IBEAM, IsZoomed, KillTimer, LoadCursorW, MA_NOACTIVATE, MINMAXINFO,
    NCCALCSIZE_PARAMS, SM_CXFRAME, SM_CXPADDEDBORDER, SM_CYFRAME, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_NOZORDER, SetCursor, SetTimer, SetWindowPos, WINDOWPOS, WM_CAPTURECHANGED, WM_CHAR,
    WM_CLOSE, WM_DPICHANGED, WM_DROPFILES, WM_ENTERSIZEMOVE, WM_ERASEBKGND, WM_EXITSIZEMOVE,
    WM_GETMINMAXINFO, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK,
    WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_PAINT, WM_SETCURSOR,
    WM_SETFOCUS, WM_SIZE, WM_TIMER, WM_WINDOWPOSCHANGING,
};

use crate::kit::{Cursor, Key, Press, Rect, Walk, join_halves};

/// Что случилось с окном. Места в единицах Windows от его угла.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Event {
    /// Указатель здесь или ушёл.
    Point(Option<[f32; 2]>),
    /// Нажали левую кнопку.
    Press(Press),
    /// Отпустили.
    Release,
    /// Крутнули колесо, вниз положительно.
    Roll(f32),
    /// Клавиша.
    Key(Key),
    /// Буква.
    Write(char),
    /// Клавиатура пришла к окну или ушла к другому.
    Listen(bool),
    /// Размер или масштаб сменились.
    Resized,
    /// Нужен новый кадр: окно открыли из-под другого.
    Stale,
    /// Нажали «развернуть».
    Widen,
    /// На окно бросили файлы.
    Dropped(Vec<PathBuf>),
    /// Окно просят закрыть.
    Close,
}

/// Чем окно отвечает на вопрос Windows «что здесь». Меняется вместе с кадром.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Shape {
    /// Высота строки с названием: за неё окно двигают.
    pub(crate) title: f32,
    /// Кнопки в этой строке: свои и «развернуть».
    pub(crate) buttons: Rect,
    /// Кнопка «развернуть»: над ней Windows сама покажет раскладки.
    pub(crate) wide: Rect,
    /// Меньше этого не сжимается.
    pub(crate) least: [f32; 2],
    /// Тихое окно: клавиатуру не берёт и размера не меняет.
    pub(crate) quiet: bool,
}

thread_local! {
    /// Окна живут на одном потоке, поэтому события ждут здесь без замков.
    static EVENTS: RefCell<Vec<(isize, Event)>> = const { RefCell::new(Vec::new()) };
    static SHAPES: RefCell<HashMap<isize, Shape>> = RefCell::new(HashMap::new());
    static CURSOR: Cell<Cursor> = const { Cell::new(Cursor::Arrow) };
    /// Кто рисует, пока Windows сама крутит окно: в это время главный круг стоит.
    static TURN: Cell<Option<fn()>> = const { Cell::new(None) };
    /// Тихое окно везут за строку с названием: где в нём взялась рука, в точках экрана.
    static CARRY: Cell<Option<[i32; 2]>> = const { Cell::new(None) };
    /// Окно меняют словами: клавиатура остаётся там, где хозяин пишет.
    static BY_WORDS: Cell<bool> = const { Cell::new(false) };
    /// Первая половина знака, который Windows присылает двумя сообщениями.
    static HALF: Cell<Option<u16>> = const { Cell::new(None) };
}

const TIMER: usize = 1;
/// В сообщении о мыши: зажат Shift.
const WITH_SHIFT: usize = 0x4;

fn tell(window: HWND, event: Event) {
    // Обработчик может быть вызван изнутри самого себя; тогда список занят, и событие можно
    // пропустить: следующее придёт через мгновение.
    EVENTS.with(|all| {
        if let Ok(mut all) = all.try_borrow_mut() {
            all.push((window.0 as isize, event));
        }
    });
}

fn turn() {
    if let Some(turn) = TURN.get() {
        turn();
    }
}

fn shape_of(window: HWND) -> Option<Shape> {
    SHAPES.with(|all| all.try_borrow().ok()?.get(&(window.0 as isize)).copied())
}

fn scale_of(window: HWND) -> f32 {
    // SAFETY: окно живо, пока идёт его обработчик.
    unsafe { GetDpiForWindow(window) }.max(96) as f32 / 96.0
}

/// Точка из сообщения; `screen`: она дана от угла экрана, а не окна.
fn spot(window: HWND, long: LPARAM, screen: bool) -> [f32; 2] {
    let mut at = POINT {
        x: i32::from(long.0 as i16),
        y: i32::from((long.0 >> 16) as i16),
    };
    if screen {
        // SAFETY: окно живо, пока идёт его обработчик.
        let _ = unsafe { ScreenToClient(window, &raw mut at) };
    }
    let scale = scale_of(window);
    [at.x as f32 / scale, at.y as f32 / scale]
}

fn follow(window: HWND, title: bool) {
    let mut ask = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: if title {
            TME_LEAVE | TME_NONCLIENT
        } else {
            TME_LEAVE
        },
        hwndTrack: window,
        dwHoverTime: 0,
    };
    // SAFETY: описание живо до конца вызова.
    let _ = unsafe { TrackMouseEvent(&raw mut ask) };
}

fn point_as(cursor: Cursor) {
    let shape = match cursor {
        Cursor::Arrow => IDC_ARROW,
        Cursor::Hand => IDC_HAND,
        Cursor::Cross => IDC_CROSS,
        Cursor::Text => IDC_IBEAM,
    };
    // SAFETY: указатели системные, освобождать их не нужно.
    unsafe {
        SetCursor(LoadCursorW(None, shape).ok());
    }
}

fn key_of(code: u16) -> Option<Key> {
    // SAFETY: чтение состояния клавиш своего потока.
    let down = |key: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(key.0)) } < 0;
    // Правый Alt на многих раскладках это Ctrl и Alt разом, и он печатает буквы.
    let ctrl = down(VK_CONTROL) && !down(VK_MENU);
    let shift = down(VK_SHIFT);
    let key = match VIRTUAL_KEY(code) {
        VK_SPACE => Key::Space,
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_HOME => Key::Walk(Walk::Home, false),
        VK_END => Key::Walk(Walk::End, false),
        VK_TAB => Key::Tab(false),
        VK_BACK => Key::Erase(false),
        VK_DELETE => Key::Delete(false),
        VK_INSERT if ctrl => Key::Copy,
        VK_INSERT if shift => Key::Paste,
        VIRTUAL_KEY(letter @ 0x41..=0x5A) if ctrl => {
            Key::of_letter(char::from(letter as u8), shift)?
        }
        _ => return None,
    };
    Some(key.with(ctrl, shift))
}

/// Буква из сообщения; `None`: это только первая её половина.
fn letter_of(unit: u16) -> Option<char> {
    let mut half = HALF.get();
    let letter = join_halves(&mut half, unit);
    HALF.set(half);
    letter.filter(|letter| !letter.is_control())
}

/// Что под этой точкой: край, за который тянут, строка названия или само окно.
fn part_at(window: HWND, long: LPARAM) -> u32 {
    const EDGE: f32 = 6.0;
    const CORNER: f32 = 14.0;
    let [x, y] = spot(window, long, true);
    let shape = shape_of(window).unwrap_or_default();
    if shape.quiet {
        return HTCLIENT;
    }
    // SAFETY: окно живо, пока идёт его обработчик.
    if !unsafe { IsZoomed(window) }.as_bool() {
        let mut seen = RECT::default();
        // SAFETY: окно живо, `seen` живёт до конца вызова.
        let _ = unsafe { GetClientRect(window, &raw mut seen) };
        let scale = scale_of(window);
        let (right, bottom) = (seen.right as f32 / scale, seen.bottom as f32 / scale);
        let near = |far: f32| [x < far, x >= right - far, y < far, y >= bottom - far];
        let [left, to_right, top, below] = near(EDGE);
        if left || to_right || top || below {
            let [left, to_right, top, below] = near(CORNER);
            return match (left, to_right, top, below) {
                (true, _, true, _) => HTTOPLEFT,
                (_, true, true, _) => HTTOPRIGHT,
                (true, _, _, true) => HTBOTTOMLEFT,
                (_, true, _, true) => HTBOTTOMRIGHT,
                (true, ..) => HTLEFT,
                (_, true, ..) => HTRIGHT,
                (_, _, true, _) => HTTOP,
                _ => HTBOTTOM,
            };
        }
    }
    match [x, y] {
        at if shape.wide.has(at) => HTMAXBUTTON,
        at if shape.buttons.has(at) => HTCLIENT,
        _ if y < shape.title => HTCAPTION,
        _ => HTCLIENT,
    }
}

/// Окну отдаётся весь прямоугольник вместе с местом бывшей рамки. У развёрнутого окна Windows
/// прячет рамку за край экрана, и эту часть надо оставить ей.
fn whole(window: HWND, long: LPARAM) {
    // SAFETY: окно живо, пока идёт его обработчик.
    if !unsafe { IsZoomed(window) }.as_bool() {
        return;
    }
    // SAFETY: при ненулевом WPARAM сообщение WM_NCCALCSIZE несёт указатель на эту запись, и она
    // принадлежит обработчику до его конца.
    unsafe {
        let dpi = GetDpiForWindow(window);
        let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        let [x, y] = [SM_CXFRAME, SM_CYFRAME].map(|side| GetSystemMetricsForDpi(side, dpi) + pad);
        let ask = long.0 as *mut NCCALCSIZE_PARAMS;
        let place = &mut (*ask).rgrc[0];
        place.left += x;
        place.right -= x;
        place.top += y;
        place.bottom -= y;
    }
}

/// Везти тихое окно самим: круг Windows для этого вывел бы его вперёд и забрал клавиатуру.
fn carry(window: HWND) {
    let Some(grip) = CARRY.get() else { return };
    let mut at = POINT::default();
    // SAFETY: `at` живёт до конца вызова, окно живо, пока идёт его обработчик.
    unsafe {
        if GetCursorPos(&raw mut at).is_ok() {
            let still = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
            let (x, y) = (at.x - grip[0], at.y - grip[1]);
            let _ = SetWindowPos(window, None, x, y, 0, 0, still);
        }
    }
}

fn dropped(window: HWND, wide: WPARAM) {
    let drop = HDROP(std::ptr::with_exposed_provenance_mut(wide.0));
    // SAFETY: дескриптор пришёл в сообщении WM_DROPFILES и освобождается один раз; длина каждого
    // пути спрошена заранее, место под завершающий ноль оставлено.
    let files = unsafe {
        let count = DragQueryFileW(drop, u32::MAX, None);
        let files = (0..count.min(2_000))
            .map(|n| {
                let long = DragQueryFileW(drop, n, None) as usize;
                let mut name = vec![0_u16; long + 1];
                DragQueryFileW(drop, n, Some(&mut name));
                name.truncate(long);
                PathBuf::from(String::from_utf16_lossy(&name))
            })
            .collect();
        DragFinish(drop);
        files
    };
    tell(window, Event::Dropped(files));
}

pub(super) unsafe extern "system" fn answer(
    window: HWND,
    message: u32,
    wide: WPARAM,
    long: LPARAM,
) -> LRESULT {
    // SAFETY: данные пришли от Windows и без изменений уходят в её обычный обработчик.
    let usual = || unsafe { DefWindowProcW(window, message, wide, long) };
    let say = |event: Event| {
        tell(window, event);
        LRESULT(0)
    };
    match message {
        WM_NCCALCSIZE if wide.0 != 0 => {
            whole(window, long);
            LRESULT(0)
        }
        WM_NCHITTEST => LRESULT(part_at(window, long) as isize),
        WM_GETMINMAXINFO => {
            if let Some(Shape { least, .. }) = shape_of(window) {
                let scale = scale_of(window);
                // SAFETY: сообщение несёт указатель на эту запись, и она живёт до конца обработчика.
                unsafe {
                    let info = long.0 as *mut MINMAXINFO;
                    (*info).ptMinTrackSize = POINT {
                        x: (least[0] * scale) as i32,
                        y: (least[1] * scale) as i32,
                    };
                }
            }
            LRESULT(0)
        }
        WM_NCMOUSEMOVE if wide.0 == HTMAXBUTTON as usize => {
            follow(window, true);
            say(Event::Point(Some(spot(window, long, true))))
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wide.0 == HTMAXBUTTON as usize => LRESULT(0),
        WM_NCLBUTTONUP if wide.0 == HTMAXBUTTON as usize => say(Event::Widen),
        WM_MOUSEACTIVATE if shape_of(window).is_some_and(|shape| shape.quiet) => {
            LRESULT(MA_NOACTIVATE as isize)
        }
        WM_MOUSEMOVE if CARRY.get().is_some() => {
            carry(window);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            follow(window, false);
            say(Event::Point(Some(spot(window, long, false))))
        }
        WM_MOUSELEAVE | WM_NCMOUSELEAVE => say(Event::Point(None)),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            // SAFETY: окно живо, пока идёт его обработчик.
            unsafe { SetCapture(window) };
            let at = spot(window, long, false);
            if shape_of(window).is_some_and(|s| s.quiet && at[1] < s.title && !s.buttons.has(at)) {
                CARRY.set(Some([long.0 as i16, (long.0 >> 16) as i16].map(i32::from)));
                return LRESULT(0);
            }
            tell(window, Event::Point(Some(at)));
            say(Event::Press(match message {
                WM_LBUTTONDBLCLK => Press::Twice,
                _ if wide.0 & WITH_SHIFT != 0 => Press::Reach,
                _ => Press::Once,
            }))
        }
        WM_LBUTTONUP => {
            CARRY.set(None);
            // SAFETY: отпускает только то, что держит это же окно.
            let _ = unsafe { ReleaseCapture() };
            say(Event::Release)
        }
        // Руку увели на другую программу посреди дороги.
        WM_CAPTURECHANGED => {
            CARRY.set(None);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => say(Event::Roll(-f32::from((wide.0 >> 16) as i16) / 120.0)),
        WM_SETCURSOR if long.0 as u32 & 0xFFFF == HTCLIENT => {
            point_as(CURSOR.get());
            LRESULT(1)
        }
        WM_KEYDOWN => key_of(wide.0 as u16).map_or_else(usual, |key| say(Event::Key(key))),
        WM_CHAR => letter_of(wide.0 as u16).map_or(LRESULT(0), |l| say(Event::Write(l))),
        WM_SETFOCUS | WM_KILLFOCUS => say(Event::Listen(message == WM_SETFOCUS)),
        WM_DROPFILES => {
            dropped(window, wide);
            LRESULT(0)
        }
        WM_CLOSE => say(Event::Close),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            // SAFETY: окно живо; без области проверенным считается всё окно.
            let _ = unsafe { ValidateRect(Some(window), None) };
            say(Event::Stale)
        }
        _ => shifts(window, message, wide, long),
    }
}

/// Перемены размера и места: пока окно тянут, Windows крутит свой круг, и рисовать надо изнутри.
fn shifts(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
    const BEAT_MS: u32 = 8;
    match message {
        WM_WINDOWPOSCHANGING if BY_WORDS.get() => {
            // SAFETY: сообщение несёт указатель на эту запись, и она живёт до конца обработчика.
            // Остальное с ней делает сама Windows.
            unsafe {
                (*(long.0 as *mut WINDOWPOS)).flags |= SWP_NOACTIVATE;
                DefWindowProcW(window, message, wide, long)
            }
        }
        WM_SIZE => {
            tell(window, Event::Resized);
            turn();
            LRESULT(0)
        }
        WM_ENTERSIZEMOVE => {
            // SAFETY: окно живо; таймер снимается, когда его отпустят.
            unsafe { SetTimer(Some(window), TIMER, BEAT_MS, None) };
            LRESULT(0)
        }
        WM_EXITSIZEMOVE => {
            // SAFETY: таймер этого же окна.
            let _ = unsafe { KillTimer(Some(window), TIMER) };
            tell(window, Event::Stale);
            LRESULT(0)
        }
        WM_TIMER => {
            turn();
            LRESULT(0)
        }
        WM_DPICHANGED => {
            // SAFETY: сообщение несёт указатель на прямоугольник, который Windows предлагает окну.
            unsafe {
                let place = *(long.0 as *const RECT);
                let _ = SetWindowPos(
                    window,
                    None,
                    place.left,
                    place.top,
                    place.right - place.left,
                    place.bottom - place.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            tell(window, Event::Resized);
            LRESULT(0)
        }
        // SAFETY: данные пришли от Windows и без изменений уходят в её обычный обработчик.
        _ => unsafe { DefWindowProcW(window, message, wide, long) },
    }
}

/// Забрать всё, что случилось с окнами.
pub(crate) fn events() -> Vec<(isize, Event)> {
    EVENTS.with(|all| {
        all.try_borrow_mut()
            .map_or_else(|_| Vec::new(), |mut all| std::mem::take(&mut *all))
    })
}

/// Чем отвечать на «что здесь»; `None`: окна больше нет.
pub(super) fn shape(window: HWND, shape: Option<Shape>) {
    SHAPES.with(|all| {
        if let Ok(mut all) = all.try_borrow_mut() {
            match shape {
                Some(shape) => all.insert(window.0 as isize, shape),
                None => all.remove(&(window.0 as isize)),
            };
        }
    });
}

/// Каким быть указателю над нашими окнами.
pub(super) fn cursor(cursor: Cursor) {
    if CURSOR.replace(cursor) != cursor {
        point_as(cursor);
    }
}

/// Сделать это с окном, не отдавая ему клавиатуру: у «развернуть» нет такого же тихого слова.
pub(super) fn quietly(change: impl FnOnce()) {
    BY_WORDS.set(true);
    change();
    BY_WORDS.set(false);
}

/// Кого звать рисовать, пока Windows сама крутит окно.
pub(super) fn drawn_by(turn: fn()) {
    TURN.set(Some(turn));
}
