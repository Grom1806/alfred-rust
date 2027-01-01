//! Обычное окно Windows без её рамки: строку с названием рисуют точки, а двигать, прилеплять к краю,
//! сворачивать и растягивать его можно как любое другое.

use std::cell::RefCell;
use std::mem::size_of;

use windows::Win32::Foundation::{HANDLE, HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CLOAKED, DWMWA_TRANSITIONS_FORCEDISABLED,
    DWMWA_VISIBLE_FRAME_BORDER_THICKNESS, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DWMWINDOWATTRIBUTE, DwmExtendFrameIntoClientArea, DwmGetWindowAttribute, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW,
    HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
    MONITORINFO, MONITORINFOEXW, MonitorFromPoint, MonitorFromRect, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::DragAcceptFiles;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CreateWindowExW, DestroyWindow, GetClassNameW, GetClientRect, GetCursorPos,
    GetForegroundWindow, GetSystemMetrics, GetWindowRect, HWND_NOTOPMOST, HWND_TOPMOST, IsIconic,
    IsZoomed, RegisterClassExW, RemovePropW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SPI_GETCLIENTAREAANIMATION, SW_HIDE, SW_MAXIMIZE,
    SW_MINIMIZE, SW_RESTORE, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetPropW, SetWindowPos,
    SetWindowTextW, ShowWindow, SystemParametersInfoW, WNDCLASSEXW, WS_CAPTION, WS_EX_APPWINDOW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_POPUP,
    WS_THICKFRAME,
};
use windows::core::{BOOL, HSTRING, PCWSTR, w};

use super::answer::{self, Shape};
use super::badge::Badge;
use super::{Result, What};
use crate::body::Manner;
use crate::flight::{Ground, Sign};
use crate::kit::Cursor;
use crate::spot::{Place, beside};

const CLASS: PCWSTR = w!("AlfredPane");
/// Метка личного окна. По ней съёмка экрана в `alfred-windows` отказывается его снимать, поэтому
/// имя менять только вместе с ней.
pub(super) const PRIVATE: PCWSTR = w!("AlfredPrivate");

/// Окно.
pub(crate) struct Window {
    handle: HWND,
    /// Стоит поверх остальных и клавиатуру не берёт.
    quiet: bool,
    /// Значок на панели задач.
    badge: RefCell<Option<Badge>>,
}

impl Window {
    /// Создать скрытым: показывается оно, когда нарисован первый кадр. `was`: где окно стояло в
    /// прошлый раз. `turn` рисует, пока Windows сама крутит окно.
    pub(crate) fn new(
        title: &str,
        manner: &Manner,
        was: Option<[i32; 4]>,
        turn: fn(),
    ) -> Result<Self> {
        answer::drawn_by(turn);
        let quiet = manner.quiet;
        let [x, y, wide, high] = if quiet {
            Work::in_front().corner(manner.size)
        } else {
            was.filter(|place| is_on_screen(*place))
                .unwrap_or_else(|| Work::here().middle(manner.size))
        };
        let (over, style) = if quiet {
            let over = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
            (over, WS_POPUP | WS_CAPTION | WS_THICKFRAME)
        } else {
            (WS_EX_APPWINDOW, WS_OVERLAPPEDWINDOW)
        };
        let title = HSTRING::from(title);
        // SAFETY: имена и описание класса живы до конца вызовов. Повторная регистрация вернёт ноль,
        // и это не важно: класс уже есть.
        let handle = unsafe {
            let me = GetModuleHandleW(None).what("окно")?;
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS,
                lpfnWndProc: Some(answer::answer),
                hInstance: me.into(),
                lpszClassName: CLASS,
                ..WNDCLASSEXW::default()
            };
            RegisterClassExW(&raw const class);
            CreateWindowExW(
                over,
                CLASS,
                &title,
                style,
                x,
                y,
                wide,
                high,
                None,
                None,
                Some(me.into()),
                None,
            )
            .what("окно")?
        };
        let window = Self {
            handle,
            quiet,
            badge: RefCell::default(),
        };
        if manner.private {
            window.hide_from_shots()?;
        }
        window.dress();
        Ok(window)
    }

    /// Пометить личным. Без метки такое окно не открывается совсем.
    fn hide_from_shots(&self) -> Result<()> {
        // SAFETY: окно своё; значение это просто число, а не адрес.
        unsafe { SetPropW(self.handle, PRIVATE, Some(HANDLE(std::ptr::dangling_mut()))) }
            .what("личное окно")
    }

    /// Тень и круглые углы от Windows, хотя рамки у окна нет.
    fn dress(&self) {
        let line = MARGINS {
            cyTopHeight: 1,
            ..MARGINS::default()
        };
        self.set(DWMWA_WINDOW_CORNER_PREFERENCE.0, DWMWCP_ROUND.0 as u32);
        // SAFETY: окно своё; старая Windows откажет, и окно просто останется с прямыми углами.
        unsafe {
            let _ = DwmExtendFrameIntoClientArea(self.handle, &raw const line);
            DragAcceptFiles(self.handle, true);
            // Рамка уже посчитана при создании; просим пересчитать её по-нашему.
            let same = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
            let _ = SetWindowPos(self.handle, None, 0, 0, 0, 0, same);
        }
    }

    fn set(&self, what: i32, value: u32) {
        // SAFETY: окно своё, число живо до конца вызова. Незнакомое свойство Windows не примет.
        let _ = unsafe {
            DwmSetWindowAttribute(
                self.handle,
                DWMWINDOWATTRIBUTE(what),
                (&raw const value).cast(),
                size_of::<u32>() as u32,
            )
        };
    }

    /// Цвет тонкой черты вокруг окна.
    pub(crate) fn border(&self, ink: crate::kit::Ink) {
        let [r, g, b, _] = ink.0;
        self.set(DWMWA_BORDER_COLOR.0, u32::from_le_bytes([r, g, b, 0]));
    }

    pub(crate) fn handle(&self) -> HWND {
        self.handle
    }

    /// Показать, не отбирая клавиатуру у того, чем хозяин занят.
    pub(crate) fn show(&self) {
        // SAFETY: окно своё и живо.
        let _ = unsafe { ShowWindow(self.handle, SW_SHOWNOACTIVATE) };
    }

    pub(crate) fn minimize(&self) {
        // SAFETY: окно своё и живо.
        let _ = unsafe { ShowWindow(self.handle, SW_MINIMIZE) };
    }

    /// Развернуть или вернуть обычный размер.
    pub(crate) fn widen(&self) {
        let how = if self.is_wide() {
            SW_RESTORE
        } else {
            SW_MAXIMIZE
        };
        // SAFETY: окно своё и живо.
        let _ = unsafe { ShowWindow(self.handle, how) };
    }

    pub(crate) fn is_wide(&self) -> bool {
        // SAFETY: окно своё и живо.
        unsafe { IsZoomed(self.handle) }.as_bool()
    }

    /// Свёрнуто: рисовать незачем.
    pub(crate) fn is_low(&self) -> bool {
        // SAFETY: окно своё и живо.
        unsafe { IsIconic(self.handle) }.as_bool()
    }

    /// Название на панели задач.
    pub(crate) fn name(&self, title: &str) {
        // SAFETY: строка жива до конца вызова.
        let _ = unsafe { SetWindowTextW(self.handle, &HSTRING::from(title)) };
    }

    /// Сменить значок на панели задач: `draw` рисует его с такой стороной. Тихого окна там нет.
    pub(crate) fn badge(&self, draw: impl FnOnce(u32) -> Vec<u8>) {
        // Панель рисует значок в 24 точки: вдвое больший она уменьшает без потерь.
        const SIDE: f32 = 48.0;
        if self.quiet {
            return;
        }
        let side = (SIDE * self.scale()).round() as u32;
        if let Some(badge) = Badge::new(side, &draw(side)) {
            badge.hang(self.handle);
            self.badge.replace(Some(badge));
        }
    }

    /// Сколько точек экрана в единице Windows.
    pub(crate) fn scale(&self) -> f32 {
        // SAFETY: окно своё и живо.
        unsafe { GetDpiForWindow(self.handle) }.max(96) as f32 / 96.0
    }

    /// Размер окна в точках экрана.
    pub(crate) fn size(&self) -> [u32; 2] {
        let mut seen = RECT::default();
        // SAFETY: окно своё, `seen` живёт до конца вызова.
        let _ = unsafe { GetClientRect(self.handle, &raw mut seen) };
        [seen.right - seen.left, seen.bottom - seen.top].map(|side| side.max(1) as u32)
    }

    /// Где окно на экране, в точках.
    pub(crate) fn place(&self) -> [i32; 4] {
        let mut seen = RECT::default();
        // SAFETY: окно своё, `seen` живёт до конца вызова.
        let _ = unsafe { GetWindowRect(self.handle, &raw mut seen) };
        [
            seen.left,
            seen.top,
            seen.right - seen.left,
            seen.bottom - seen.top,
        ]
    }

    /// Сменить размер, не сдвигая угла; `size` без учёта масштаба.
    pub(crate) fn set_size(&self, size: [f32; 2]) {
        let [wide, high] = size.map(|side| (side * self.scale()) as i32);
        let still = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: окно своё и живо.
        let _ = unsafe { SetWindowPos(self.handle, None, 0, 0, wide, high, still) };
    }

    /// Другой размер обычного окна: угол стоит на месте, пока окно помещается на экран.
    pub(crate) fn fit(&self, size: [f32; 2]) {
        // SAFETY: окно своё и живо.
        let screen = unsafe { MonitorFromWindow(self.handle, MONITOR_DEFAULTTONEAREST) };
        let [x, y, ..] = self.place();
        let [x, y, wide, high] = Work::of(screen).hold([x, y], size);
        let still = SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: окно своё и живо.
        let _ = unsafe { SetWindowPos(self.handle, None, x, y, wide, high, still) };
    }

    /// Встать рядом с открытыми окнами `taken`, а не поверх них. Тихое окно стоит в своём углу.
    pub(crate) fn step_aside(&self, taken: &[Place]) {
        if self.quiet {
            return;
        }
        // SAFETY: окно своё и живо.
        let screen = unsafe { MonitorFromWindow(self.handle, MONITOR_DEFAULTTONEAREST) };
        let work = Work::of(screen);
        let (own, [left, top], [wide, high]) = (self.place(), work.at, work.size);
        let [x, y] = beside(own, taken, [left, top, wide, high], work.gap());
        let still = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: окно своё и живо.
        let _ = unsafe { SetWindowPos(self.handle, None, x, y, 0, 0, still) };
    }

    /// Тихое окно другого размера: растёт из своего угла экрана.
    pub(crate) fn set_quiet_size(&self, size: [f32; 2]) {
        // SAFETY: окно своё и живо.
        let screen = unsafe { MonitorFromWindow(self.handle, MONITOR_DEFAULTTONEAREST) };
        let [x, y, wide, high] = Work::of(screen).corner(size);
        let still = SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: окно своё и живо.
        let _ = unsafe { SetWindowPos(self.handle, None, x, y, wide, high, still) };
    }

    /// Чем отвечать Windows на «что здесь».
    pub(crate) fn shape(&self, shape: Shape) {
        answer::shape(self.handle, Some(shape));
    }

    /// Вывести вперёд, не отбирая клавиатуру. Чужой программе Windows не даёт просто встать сверху,
    /// поэтому окно на миг становится верхним и сразу возвращается к обычным. Тихое и закреплённое
    /// так и остаются сверху.
    pub(crate) fn lift(&self) {
        let still = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        let count = if self.quiet || self.is_pinned() { 1 } else { 2 };
        // SAFETY: окно своё и живо.
        unsafe {
            if IsIconic(self.handle).as_bool() {
                let _ = ShowWindow(self.handle, SW_SHOWNOACTIVATE);
            }
            for level in [HWND_TOPMOST, HWND_NOTOPMOST].into_iter().take(count) {
                let _ = SetWindowPos(self.handle, Some(level), 0, 0, 0, 0, still);
            }
        }
    }

    /// Окна не видно: свёрнуто или стоит на другом рабочем столе.
    pub(crate) fn is_away(&self) -> bool {
        let mut cloaked = 0_u32;
        // SAFETY: окно своё, число живёт до конца вызова. Старая Windows откажет, и останется ноль.
        let _ = unsafe {
            DwmGetWindowAttribute(
                self.handle,
                DWMWA_CLOAKED,
                (&raw mut cloaked).cast(),
                size_of::<u32>() as u32,
            )
        };
        cloaked != 0 || self.is_low()
    }

    /// Сколько раз в секунду обновляется экран, на котором стоит окно.
    pub(crate) fn beats(&self) -> f32 {
        const USUAL: f32 = 60.0;
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..DEVMODEW::default()
        };
        // SAFETY: описания нужного размера живут до конца вызовов; имя экрана лежит в `info` и
        // кончается нулём.
        let known = unsafe {
            let screen = MonitorFromWindow(self.handle, MONITOR_DEFAULTTONEAREST);
            GetMonitorInfoW(screen, (&raw mut info).cast()).as_bool()
                && EnumDisplaySettingsW(
                    PCWSTR(info.szDevice.as_ptr()),
                    ENUM_CURRENT_SETTINGS,
                    &raw mut mode,
                )
                .as_bool()
        };
        // Ноль и единица значат «как у железа», то есть неизвестно.
        if known && mode.dmDisplayFrequency > 20 {
            mode.dmDisplayFrequency as f32
        } else {
            USUAL
        }
    }

    pub(crate) fn id(&self) -> isize {
        self.handle.0 as isize
    }

    /// Где на экране этого окна знак Альфреда и сколько места занимают все экраны вместе.
    pub(crate) fn ground(&self) -> Ground {
        let mut corner = POINT::default();
        // SAFETY: окно своё и живо, `corner` живёт до конца вызова; остальное только спрашивает.
        let (screen, desk) = unsafe {
            let all = [
                SM_XVIRTUALSCREEN,
                SM_YVIRTUALSCREEN,
                SM_CXVIRTUALSCREEN,
                SM_CYVIRTUALSCREEN,
            ];
            // У развёрнутого окна лист начинается не от угла самого окна.
            let _ = ClientToScreen(self.handle, &raw mut corner);
            let screen = MonitorFromWindow(self.handle, MONITOR_DEFAULTTONEAREST);
            (screen, all.map(|side| GetSystemMetrics(side)))
        };
        Ground {
            corner: [corner.x, corner.y],
            scale: self.scale(),
            sign: Work::of(screen).sign(),
            desk,
        }
    }

    /// Скругление углов окна и толщина черты вокруг него, в точках экрана. Черту и круглые углы
    /// рисует только Windows 11; у развёрнутого окна их нет.
    pub(crate) fn trim(&self) -> [f32; 2] {
        const CURVE: f32 = 8.0;
        let mut line = 0_u32;
        // SAFETY: окно своё, число живёт до конца вызова. Старая Windows такого не знает и откажет.
        let known = unsafe {
            DwmGetWindowAttribute(
                self.handle,
                DWMWA_VISIBLE_FRAME_BORDER_THICKNESS,
                (&raw mut line).cast(),
                size_of::<u32>() as u32,
            )
        };
        if known.is_ok() && !self.is_wide() {
            [CURVE * self.scale(), line as f32]
        } else {
            [0.0, 0.0]
        }
    }

    /// Появляться и исчезать сразу, без движения самой Windows: его заменяет полёт точек.
    pub(crate) fn snap(&self, on: bool) {
        self.set(DWMWA_TRANSITIONS_FORCEDISABLED.0, u32::from(on));
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        answer::shape(self.handle, None);
        // SAFETY: окно создано этим же потоком. Уже закрытое вернёт ошибку, она не важна. Метку
        // Windows просит снять до конца окна; её может и не быть. Сначала окно прячется: без метки
        // личное не стоит на экране ни мгновения.
        unsafe {
            let _ = ShowWindow(self.handle, SW_HIDE);
            let _ = RemovePropW(self.handle, PRIVATE);
            let _ = DestroyWindow(self.handle);
        }
    }
}

/// Свободное место экрана, на котором сейчас работают.
pub(super) struct Work {
    pub(super) at: [i32; 2],
    pub(super) size: [i32; 2],
    pub(super) scale: f32,
}

impl Work {
    /// Место для нового окна такого размера: посередине и чуть выше середины.
    fn middle(&self, size: [f32; 2]) -> [i32; 4] {
        let [wide, high] = [0, 1].map(|n| {
            let most = self.size[n] as f32 - 24.0;
            (size[n] * self.scale).min(most) as i32
        });
        [
            self.at[0] + (self.size[0] - wide) / 2,
            self.at[1] + ((self.size[1] - high) as f32 * 0.46) as i32,
            wide,
            high,
        ]
    }

    /// Место с этим углом. Не помещается вправо или вниз, и угол отступает.
    fn hold(&self, at: [i32; 2], size: [f32; 2]) -> [i32; 4] {
        let sides = [0, 1].map(|n| ((size[n] * self.scale) as i32).min(self.size[n]));
        let [x, y] = [0, 1].map(|n| at[n].min(self.at[n] + self.size[n] - sides[n]));
        [x, y, sides[0], sides[1]]
    }

    /// Место в правом нижнем углу: рядом с делом, но не на нём.
    fn corner(&self, size: [f32; 2]) -> [i32; 4] {
        let gap = self.gap();
        let [wide, high] = [0, 1].map(|n| {
            let most = self.size[n] - 2 * gap;
            ((size[n] * self.scale) as i32).min(most)
        });
        [
            self.at[0] + self.size[0] - wide - gap,
            self.at[1] + self.size[1] - high - gap,
            wide,
            high,
        ]
    }

    /// Просвет между окнами и до края экрана.
    pub(super) fn gap(&self) -> i32 {
        const GAP: f32 = 20.0;
        (GAP * self.scale) as i32
    }

    /// Где на этом экране стоит знак раздумья. Рисует его «Материя», см. `Room::sign` и `Mark` в
    /// `alfred-matter`: точки полёта выходят из него же, поэтому числа те же.
    fn sign(&self) -> Sign {
        const LOW: f32 = 14.0;
        const GAP: f32 = 17.0;
        const RADIUS: f32 = 2.6;
        let [wide, high] = self.size.map(|side| side as f32);
        let zoom = (high / self.scale / 1040.0).clamp(0.9, 1.3) * self.scale;
        Sign {
            at: [
                self.at[0] as f32 + wide / 2.0,
                self.at[1] as f32 + high - LOW * zoom,
            ],
            gap: GAP * zoom,
            r: RADIUS * zoom,
        }
    }

    /// Экран окна, в котором хозяин сейчас работает.
    fn in_front() -> Self {
        // SAFETY: окна впереди может и не быть, тогда берётся главный экран.
        Self::of(unsafe { MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY) })
    }

    fn here() -> Self {
        let mut at = POINT::default();
        // SAFETY: `at` живёт до конца вызова; на экране блокировки ответа нет, и останется угол.
        let screen = unsafe {
            let _ = GetCursorPos(&raw mut at);
            MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST)
        };
        Self::of(screen)
    }

    pub(super) fn of(screen: HMONITOR) -> Self {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..MONITORINFO::default()
        };
        let (mut across, mut down) = (96, 96);
        // SAFETY: описания нужного размера живут до конца вызовов.
        unsafe {
            let _ = GetMonitorInfoW(screen, &raw mut info);
            let _ = GetDpiForMonitor(screen, MDT_EFFECTIVE_DPI, &raw mut across, &raw mut down);
        }
        let work = info.rcWork;
        Self {
            at: [work.left, work.top],
            size: [work.right - work.left, work.bottom - work.top],
            scale: across.max(96) as f32 / 96.0,
        }
    }
}

/// Каким быть указателю над окнами.
pub(crate) fn cursor(cursor: Cursor) {
    answer::cursor(cursor);
}

/// Виден ли на каком-нибудь экране хоть кусок строки с названием: экран могли отключить.
fn is_on_screen([x, y, wide, _]: [i32; 4]) -> bool {
    let head = RECT {
        left: x + 40,
        top: y,
        right: x + wide - 40,
        bottom: y + 40,
    };
    // SAFETY: прямоугольник жив до конца вызова.
    !unsafe { MonitorFromRect(&raw const head, MONITOR_DEFAULTTONULL) }.is_invalid()
}

/// Просит ли хозяин в настройках Windows обойтись без движений.
pub(crate) fn is_calm() -> bool {
    let mut moves = BOOL(1);
    // SAFETY: ответ занимает одно число, и оно живёт до конца вызова. Откажет: движения есть.
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut moves).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    !moves.as_bool()
}

/// Впереди чужое окно во весь экран: игра или фильм. Окна в это время рисуются реже.
pub(crate) fn is_full_in_front() -> bool {
    let mut seen = RECT::default();
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..MONITORINFO::default()
    };
    let mut class = [0_u16; 32];
    // SAFETY: описания живут до конца вызовов, окно может исчезнуть, и тогда ответов просто нет.
    let named = unsafe {
        let front = GetForegroundWindow();
        let screen = MonitorFromWindow(front, MONITOR_DEFAULTTONULL);
        let known = GetWindowRect(front, &raw mut seen).is_ok()
            && GetMonitorInfoW(screen, &raw mut info).as_bool();
        let long = GetClassNameW(front, &mut class);
        known.then(|| String::from_utf16_lossy(&class[..long.max(0) as usize]))
    };
    let all = info.rcMonitor;
    let covers = seen.left <= all.left
        && seen.top <= all.top
        && seen.right >= all.right
        && seen.bottom >= all.bottom;
    // Рабочий стол тоже во весь экран, но это не игра.
    named.is_some_and(|name| covers && !["Progman", "WorkerW", "AlfredPane"].contains(&&*name))
}
