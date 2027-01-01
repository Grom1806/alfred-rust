//! Рабочий стол: экраны, чужие окна и вопрос «не занят ли хозяин».

use std::mem::size_of;
use std::sync::mpsc;
use std::thread::JoinHandle;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    COLOR_WINDOW, EnumDisplayMonitors, GetMonitorInfoW, HBRUSH, HDC, HMONITOR,
    MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI,
    SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::Shell::{
    QUNS_BUSY, QUNS_NOT_PRESENT, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
    SHQueryUserNotificationState,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetForegroundWindow, GetMessageW,
    GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, MONITORINFOF_PRIMARY, MSG,
    PostMessageW, PostQuitMessage, RegisterClassExW, SW_SHOWNOACTIVATE, SWP_ASYNCWINDOWPOS,
    SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, ShowWindow, WM_CLOSE, WM_DESTROY,
    WNDCLASSEXW, WS_EX_NOACTIVATE, WS_OVERLAPPEDWINDOW,
};
use windows::core::{BOOL, w};

use super::{Result, What};
use crate::form::Rect;

/// Левый, верхний, правый и нижний край в точках всех экранов.
type Edges = [i32; 4];

/// Один экран.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Screen {
    /// Левый верхний угол и размер в точках экрана.
    pub(crate) at: [i32; 2],
    pub(crate) size: [u32; 2],
    /// То же без панели задач: левый верхний угол и правый нижний.
    work: Edges,
    /// Масштаб, заданный в настройках Windows.
    pub(crate) scale: f32,
    /// Главный ли он.
    pub(crate) main: bool,
}

impl Screen {
    /// Размер в единицах Windows.
    pub(crate) fn units(&self) -> [f32; 2] {
        self.size.map(|side| side as f32 / self.scale)
    }

    /// Точка из точек всех экранов в единицы этого экрана.
    pub(crate) fn inside(&self, at: [i32; 2]) -> [f32; 2] {
        [0, 1].map(|k| (at[k] - self.at[k]) as f32 / self.scale)
    }

    /// Место без панели задач, в единицах этого экрана.
    pub(crate) fn free(&self) -> Rect {
        self.rect(self.work.map(|edge| edge as f32))
    }

    /// Прямоугольник из точек всех экранов: левый, верхний, правый и нижний край.
    pub(crate) fn rect(&self, [left, top, right, bottom]: [f32; 4]) -> Rect {
        let [x, y] = self.at.map(|v| v as f32);
        Rect {
            x: (left - x) / self.scale,
            y: (top - y) / self.scale,
            w: (right - left) / self.scale,
            h: (bottom - top) / self.scale,
        }
    }

    /// Края в точках всех экранов.
    pub(crate) fn edges(&self) -> Edges {
        let [x, y] = self.at;
        let [w, h] = self.size.map(|side| side as i32);
        [x, y, x + w, y + h]
    }

    /// Один экран от края до края всех `parts`: то, что едет с одного на другой, на стыке не режется.
    /// Масштаб и рабочее место у него как у `main`. `None`: такой картины видеокарта не держит.
    pub(crate) fn spanning(parts: &[Self], main: &Self) -> Option<Self> {
        const MOST: u32 = 16384;
        let whole = parts.iter().map(Self::edges).fold(main.edges(), |a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        });
        let size = [whole[2] - whole[0], whole[3] - whole[1]].map(|side| side.max(1) as u32);
        (size[0] <= MOST && size[1] <= MOST).then_some(Self {
            at: [whole[0], whole[1]],
            size,
            ..*main
        })
    }

    /// Точка из единиц этого экрана в точки всех экранов.
    fn outside(&self, [x, y]: [f32; 2]) -> [i32; 2] {
        [
            self.at[0] + (x * self.scale).round() as i32,
            self.at[1] + (y * self.scale).round() as i32,
        ]
    }
}

/// Видеть настоящие точки экрана, а не пересчитанные: иначе при масштабе 150 % Windows растянула
/// бы готовую картинку, и буквы стали бы мыльными. Действует только на этот поток и его окна.
pub(crate) fn see_real_dots() {
    // SAFETY: функция без условий; на Windows старше 10 (1607) она просто вернёт пустой ответ.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// Все экраны, главный первым.
pub(crate) fn screens() -> Vec<Screen> {
    let mut found: Vec<Screen> = Vec::new();
    // SAFETY: Windows вызывает `see` только до возврата из этой функции, и `found` всё это время
    // принадлежит только ей.
    unsafe {
        let list = LPARAM((&raw mut found) as isize);
        let _ = EnumDisplayMonitors(None, None, Some(see), list);
    }
    found.sort_by_key(|screen| !screen.main);
    found
}

unsafe extern "system" fn see(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..MONITORINFO::default()
    };
    let mut dpi = [96; 2];
    // SAFETY: `list` ведёт на список из `screens`, который ждёт нас на том же потоке.
    unsafe {
        if GetMonitorInfoW(monitor, &raw mut info).as_bool() {
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut dpi[0], &raw mut dpi[1]);
            let (r, work) = (info.rcMonitor, info.rcWork);
            (*(list.0 as *mut Vec<Screen>)).push(Screen {
                at: [r.left, r.top],
                size: [r.right - r.left, r.bottom - r.top].map(|side| side.max(1) as u32),
                work: [work.left, work.top, work.right, work.bottom],
                scale: dpi[0] as f32 / 96.0,
                main: info.dwFlags & MONITORINFOF_PRIMARY != 0,
            });
        }
    }
    true.into()
}

/// Номер экрана с окном, в котором сейчас работают. `None`: такого окна нет.
pub(crate) fn screen_in_use(all: &[Screen]) -> Option<usize> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..MONITORINFO::default()
    };
    // SAFETY: функции только спрашивают; закрытое окно и пустой ответ дают `None`.
    let known = unsafe {
        let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTONULL);
        !monitor.is_invalid() && GetMonitorInfoW(monitor, &raw mut info).as_bool()
    };
    let corner = [info.rcMonitor.left, info.rcMonitor.top];
    let mut screens = all.iter();
    known.then(|| screens.position(|screen| screen.at == corner))?
}

/// На каком из экранов середина прямоугольника, а если ни на каком, то ближайший к ней.
pub(crate) fn screen_under(all: &[Screen], [left, top, right, bottom]: Edges) -> Option<&Screen> {
    let middle = [left.midpoint(right), top.midpoint(bottom)];
    let away = |screen: &&Screen| {
        let [x, y, far, low] = screen.edges();
        let out = |v: i32, from: i32, to: i32| i64::from((from - v).max(v - to).max(0));
        out(middle[0], x, far - 1).pow(2) + out(middle[1], y, low - 1).pow(2)
    };
    all.iter().min_by_key(away)
}

/// Где сейчас видно окно с номером `id`: с рамкой, но без невидимых полей вокруг неё. `None`: его
/// закрыли, спрятали или свернули. Кроме места о чужом окне не узнаётся ничего.
pub(crate) fn window_at(id: u64) -> Option<Edges> {
    let window = HWND(std::ptr::without_provenance_mut(usize::try_from(id).ok()?));
    // SAFETY: функции только спрашивают; номер, за которым окна нет, даёт отрицательный ответ.
    let visible = unsafe { IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool() };
    let (seen, _) = frame_of(window).filter(|_| visible)?;
    Some(edges_of(&seen))
}

fn edges_of(r: &RECT) -> Edges {
    [r.left, r.top, r.right, r.bottom]
}

/// Видимая рамка окна и полный прямоугольник вместе с невидимыми полями.
fn frame_of(window: HWND) -> Option<(RECT, RECT)> {
    let (mut whole, mut seen) = (RECT::default(), RECT::default());
    // SAFETY: оба прямоугольника живут до конца вызовов, размер назван верно. Окно могло уже
    // закрыться: тогда обе функции вернут ошибку.
    unsafe {
        GetWindowRect(window, &raw mut whole).ok()?;
        let ok = DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut seen).cast(),
            size_of::<RECT>() as u32,
        );
        if ok.is_err() || seen.right <= seen.left {
            seen = whole;
        }
    }
    Some((seen, whole))
}

/// Игра, фильм во весь экран, показ слайдов или экран заблокирован: материи сейчас не место.
///
/// Обычное «занято» считается тоже: игры в окне без рамки Windows называет именно так.
pub(crate) fn is_owner_busy() -> bool {
    // SAFETY: функция без условий, ответ возвращается по значению.
    let state = unsafe { SHQueryUserNotificationState() };
    state.is_ok_and(|state| {
        [
            QUNS_NOT_PRESENT,
            QUNS_BUSY,
            QUNS_RUNNING_D3D_FULL_SCREEN,
            QUNS_PRESENTATION_MODE,
        ]
        .contains(&state)
    })
}

/// Окно для пробы переноса. Живёт в собственном потоке, как и настоящие чужие окна: если оно
/// задумается, материя от этого не замрёт. Окон хозяина проба не касается.
pub(crate) struct Guest {
    window: isize,
    life: Option<JoinHandle<()>>,
}

impl Guest {
    /// Открыть окно в единицах экрана.
    pub(crate) fn open(screen: &Screen, place: Rect) -> Result<Self> {
        let [x, y] = screen.outside([place.x, place.y]);
        let size = [place.w, place.h].map(|side| (side * screen.scale) as i32);
        let (tell, hear) = mpsc::channel();
        let life = std::thread::spawn(move || {
            see_real_dots();
            let made = open_guest([x, y], size);
            let failed = made.is_err();
            // Если слушать уже некому, окно просто проживёт до конца программы.
            let _ = tell.send(made);
            if !failed {
                live();
            }
        });
        let window = hear.recv().ok().what("окно для пробы")??;
        Ok(Self {
            window,
            life: Some(life),
        })
    }

    /// Окно, если оно ещё открыто. Номер закрытого Windows может отдать кому угодно, и тогда
    /// просьбы ушли бы чужому окну; поэтому каждый раз сверяется, что оно всё ещё этой программы.
    fn handle(&self) -> Option<HWND> {
        let window = HWND(self.window as *mut _);
        let mut owner = 0;
        // SAFETY: `owner` живёт до конца вызова; если окна уже нет, он останется нулём.
        unsafe {
            GetWindowThreadProcessId(window, Some(&raw mut owner));
            (owner == GetCurrentProcessId()).then_some(window)
        }
    }

    /// Где окно на самом деле: вместе с рамкой, но без невидимых полей вокруг неё.
    pub(crate) fn place(&self, screen: &Screen) -> Option<Rect> {
        let (_, seen, _) = self.frame()?;
        Some(screen.rect(edges_of(&seen).map(|edge| edge as f32)))
    }

    /// Само окно, его видимая рамка и полный прямоугольник.
    fn frame(&self) -> Option<(HWND, RECT, RECT)> {
        let window = self.handle()?;
        let (seen, whole) = frame_of(window)?;
        Some((window, seen, whole))
    }

    /// Поставить окно видимым углом в `at`. Просьба уходит в поток окна, ждать его не нужно:
    /// настоящее место на следующем кадре спросят у [`Self::place`].
    pub(crate) fn carry(&self, screen: &Screen, at: [f32; 2]) {
        let Some((window, seen, whole)) = self.frame() else {
            return;
        };
        let [x, y] = screen.outside(at);
        let keep = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
        // SAFETY: обычная просьба о переносе; закрытое окно вернёт ошибку, и она не важна.
        let _ = unsafe {
            SetWindowPos(
                window,
                None,
                x - (seen.left - whole.left),
                y - (seen.top - whole.top),
                0,
                0,
                keep,
            )
        };
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        if let Some(window) = self.handle() {
            // SAFETY: окно своё, это только что проверено; просьба закрыться уходит в его поток.
            let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        if let Some(life) = self.life.take() {
            let _ = life.join();
        }
    }
}

fn open_guest([x, y]: [i32; 2], [width, height]: [i32; 2]) -> Result<isize> {
    let name = w!("AlfredMatterGuest");
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(guest_answers),
        lpszClassName: name,
        hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as usize as *mut _),
        ..WNDCLASSEXW::default()
    };
    // SAFETY: имена статические, описание класса живо до конца вызова. Повторная регистрация
    // вернёт ноль, и это не важно: класс уже есть.
    let window = unsafe {
        RegisterClassExW(&raw const class);
        CreateWindowExW(
            WS_EX_NOACTIVATE,
            name,
            w!("Окно для пробы"),
            WS_OVERLAPPEDWINDOW,
            x,
            y,
            width,
            height,
            None,
            None,
            None,
            None,
        )
        .what("окно для пробы")?
    };
    // SAFETY: окно только что создано этим же потоком. Показ без захвата клавиатуры.
    let _ = unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
    Ok(window.0 as isize)
}

fn live() {
    let mut message = MSG::default();
    // SAFETY: очередь своего потока; `message` живёт весь цикл.
    unsafe {
        while GetMessageW(&raw mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&raw const message);
        }
    }
}

unsafe extern "system" fn guest_answers(
    window: HWND,
    message: u32,
    wide: WPARAM,
    long: LPARAM,
) -> LRESULT {
    // SAFETY: вызвано Windows с её же данными, они уходят в обычный обработчик.
    unsafe {
        if message == WM_DESTROY {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        DefWindowProcW(window, message, wide, long)
    }
}
