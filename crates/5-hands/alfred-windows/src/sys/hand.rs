//! Рука хозяина во время дела: печатает ли он и щёлкал ли мышью.
//!
//! Raw Input отличает настоящее устройство от посланного через `SendInput`: у посланного
//! устройства нет (`hDevice` ноль). От клавиатуры берётся только заголовок события: какая
//! клавиша нажата, не читается. Встроенный тачпад тоже приходит без устройства, его щелчки не
//! видны. Подписка живёт, пока идёт ход; между ходами поток спит, а событий нет.
//!
//! Второй вопрос того же потока: трогал ли хозяин окна одной программы ([`guard`]). Урок стережёт
//! так свой лист, пока ждёт: набранное в другой программе его листа не меняет. Сюда идёт только
//! «чьё окно впереди» или «чьё под курсором», а не клавиша.

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, PoisonError, mpsc};
use std::time::Duration;

use ::windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use ::windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAW_INPUT_DATA_COMMAND_FLAGS, RAWINPUT, RAWINPUTDEVICE,
    RAWINPUTDEVICE_FLAGS, RAWINPUTHEADER, RID_HEADER, RID_INPUT, RIDEV_INPUTSINK, RIDEV_REMOVE,
    RIM_TYPEKEYBOARD, RIM_TYPEMOUSE, RegisterRawInputDevices,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, GA_ROOT, GetAncestor, GetCursorPos, GetForegroundWindow,
    GetMessageW, GetWindowThreadProcessId, HWND_MESSAGE, MSG, PostMessageW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_APP, WM_INPUT, WindowFromPoint,
};
use ::windows::core::{PCWSTR, w};
use alfred_desktop::OwnerHand;

static ON: AtomicBool = AtomicBool::new(false);
static KEYS: AtomicU32 = AtomicU32::new(0);
static CLICKS: AtomicU32 = AtomicU32::new(0);

/// Нажатие левой, правой, средней и боковых кнопок (`RI_MOUSE_*_DOWN`).
const DOWN: u16 = 0x0001 | 0x0004 | 0x0010 | 0x0040 | 0x0100;

/// Любая кнопка мыши, нажатая или отпущенная: отпускание над листом бросает на него перенесённое.
const BUTTONS: u16 = 0x03ff;

/// Процесс, чьи окна стерегут; ноль, если никакой.
static GUARDED: AtomicU32 = AtomicU32::new(0);
/// Стережём без перерыва с начала: подписка удалась и не снималась.
static GUARDING: AtomicBool = AtomicBool::new(false);
/// Трогал ли хозяин его окна.
static TOUCHED: AtomicBool = AtomicBool::new(false);

/// Просьба окну слежения: снять или включить счёт рук, сверить подписку со сторожем.
const OFF: isize = 0;
const COUNT: isize = 1;
const GUARD: isize = 2;

/// Номер последней просьбы включить или снять подписку.
static ASKED: AtomicU32 = AtomicU32::new(0);
/// Номер последней исполненной просьбы и сигнал о ней.
static SWITCHED: (Mutex<u32>, Condvar) = (Mutex::new(0), Condvar::new());
/// Дольше ответа потока слежения не ждём: обычно он приходит за доли миллисекунды.
const SWITCH_WAIT: Duration = Duration::from_millis(200);

/// Окно слежения; ноль, если его не вышло завести.
fn window() -> usize {
    static WINDOW: OnceLock<usize> = OnceLock::new();
    *WINDOW.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel(1);
        let spawned = std::thread::Builder::new()
            .name("alfred-hand".into())
            .spawn(move || run(&tx));
        spawned.ok().and_then(|_| rx.recv().ok()).unwrap_or(0)
    })
}

pub(crate) fn watch_hand(on: bool) {
    if !on {
        ON.store(false, Ordering::SeqCst);
    }
    ask(if on { COUNT } else { OFF }, on);
}

/// Больше не стеречь процесс `pid`. Стерегут уже другой: ничего не меняется.
pub(crate) fn unguard(pid: u32) {
    let ours = GUARDED.compare_exchange(pid, 0, Ordering::SeqCst, Ordering::SeqCst);
    if pid != 0 && ours.is_ok() {
        GUARDING.store(false, Ordering::SeqCst);
        ask(GUARD, false);
    }
}

/// Стеречь окна процесса `pid`. Прежний сторож на этом кончается.
pub(crate) fn guard(pid: u32) {
    GUARDING.store(false, Ordering::SeqCst);
    TOUCHED.store(false, Ordering::SeqCst);
    GUARDED.store(pid, Ordering::SeqCst);
    ask(GUARD, true);
}

/// Точно ли хозяин не трогал окон процесса `pid` с начала сторожа. Не уследили: нет.
pub(crate) fn untouched(pid: u32) -> bool {
    pid != 0
        && GUARDED.load(Ordering::SeqCst) == pid
        && GUARDING.load(Ordering::SeqCst)
        && !TOUCHED.load(Ordering::SeqCst)
}

/// Попросить окно слежения; `wait`: дождаться, пока исполнит.
fn ask(what: isize, wait: bool) {
    let hwnd = window();
    if hwnd == 0 {
        return;
    }
    let id = ASKED.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    // SAFETY: окно своё и живёт до конца процесса; сообщение без указателей.
    let sent = unsafe {
        PostMessageW(
            Some(HWND(hwnd as *mut c_void)),
            WM_APP,
            WPARAM(id as usize),
            LPARAM(what),
        )
    }
    .is_ok();
    // Первый же шаг спросит о руке хозяина, поэтому включения дожидаемся.
    if wait && sent {
        let done = SWITCHED.0.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = SWITCHED
            .1
            .wait_timeout_while(done, SWITCH_WAIT, |n| *n != id);
    }
}

pub(crate) fn owner_hand() -> Option<OwnerHand> {
    ON.load(Ordering::SeqCst).then(|| OwnerHand {
        keys: KEYS.load(Ordering::SeqCst),
        clicks: CLICKS.load(Ordering::SeqCst),
    })
}

fn run(ready: &mpsc::SyncSender<usize>) {
    // SAFETY: невидимое окно встроенного класса `STATIC`, только для сообщений.
    let made = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
    };
    let hwnd = made.unwrap_or_default();
    let _ = ready.send(hwnd.0 as usize);
    if hwnd.is_invalid() {
        return;
    }
    let mut msg = MSG::default();
    // SAFETY: `msg` живёт на стеке; цикл сообщений своего потока спит до события.
    while unsafe { GetMessageW(&raw mut msg, None, 0, 0) }.0 > 0 {
        match msg.message {
            WM_APP => {
                switch(hwnd, msg.lParam.0);
                #[allow(clippy::cast_possible_truncation)]
                let id = msg.wParam.0 as u32;
                *SWITCHED.0.lock().unwrap_or_else(PoisonError::into_inner) = id;
                SWITCHED.1.notify_all();
            }
            WM_INPUT => note(HRAWINPUT(msg.lParam.0 as *mut c_void)),
            _ => {}
        }
        // SAFETY: `msg` заполнен `GetMessageW`; `WM_INPUT` система освобождает в `DefWindowProc`.
        unsafe { DispatchMessageW(&raw const msg) };
    }
}

fn switch(hwnd: HWND, what: isize) {
    let guarded = GUARDED.load(Ordering::SeqCst) != 0;
    let count = what == COUNT || what == GUARD && ON.load(Ordering::SeqCst);
    let (flags, target) = if count || guarded {
        (RIDEV_INPUTSINK, hwnd)
    } else {
        // При снятии подписки окно обязано быть пустым.
        (RIDEV_REMOVE, HWND::default())
    };
    // Общие устройства рабочего стола: мышь (2) и клавиатура (6).
    let devices = [device(2, flags, target), device(6, flags, target)];
    if what != GUARD {
        KEYS.store(0, Ordering::SeqCst);
        CLICKS.store(0, Ordering::SeqCst);
    }
    let size = u32::try_from(size_of::<RAWINPUTDEVICE>()).unwrap_or(0);
    // SAFETY: срез живых записей, размер записи верный, окно своё.
    let done = unsafe { RegisterRawInputDevices(&devices, size) }.is_ok();
    ON.store(count && done, Ordering::SeqCst);
    if what == GUARD {
        GUARDING.store(guarded && done, Ordering::SeqCst);
    } else if !done {
        GUARDING.store(false, Ordering::SeqCst);
    }
}

const fn device(usage: u16, flags: RAWINPUTDEVICE_FLAGS, target: HWND) -> RAWINPUTDEVICE {
    RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: usage,
        dwFlags: flags,
        hwndTarget: target,
    }
}

fn note(input: HRAWINPUT) {
    let Some(header) = read::<RAWINPUTHEADER>(input, RID_HEADER) else {
        // Что это было, неизвестно: для сторожа рука хозяина.
        return touch(HWND::default());
    };
    // Без устройства приходит посланное Альфредом, но и тачпад, экранная клавиатура, голосовой ввод.
    // Кнопка мыши для сторожа всегда рука хозяина, клавиша: если Альфред сейчас ничего не слал.
    let real = !header.hDevice.0.is_null();
    if header.dwType == RIM_TYPEKEYBOARD.0 {
        if real {
            KEYS.fetch_add(1, Ordering::SeqCst);
        }
        if real || !crate::owner::sending() {
            // SAFETY: чтение без указателей; окна впереди может не быть.
            touch(unsafe { GetForegroundWindow() });
        }
    } else if header.dwType == RIM_TYPEMOUSE.0 {
        let Some(raw) = read::<RAWINPUT>(input, RID_INPUT) else {
            return touch(HWND::default());
        };
        // SAFETY: вид события «мышь» проверен по заголовку, поле объединения заполнено.
        let buttons = unsafe { raw.data.mouse.Anonymous.Anonymous.usButtonFlags };
        if real && buttons & DOWN != 0 {
            CLICKS.fetch_add(1, Ordering::SeqCst);
        }
        if buttons & BUTTONS != 0 {
            let mut at = POINT::default();
            // SAFETY: `at` живёт на стеке до конца вызова.
            let known = unsafe { GetCursorPos(&raw mut at) }.is_ok();
            // SAFETY: точка передаётся значением; пустое окно ниже считается своим.
            touch(if known {
                unsafe { WindowFromPoint(at) }
            } else {
                HWND::default()
            });
        }
    }
}

/// Рука хозяина у окна `at`. Чьё оно, не узнать: считаем, что тронул наше.
fn touch(at: HWND) {
    let guarded = GUARDED.load(Ordering::SeqCst);
    if guarded == 0 {
        return;
    }
    // Внутри рамки программ Магазина лежит окно другого процесса: сверяется рамка.
    // SAFETY: чтение без указателей; у пустого окна предка нет.
    let at = unsafe { GetAncestor(at, GA_ROOT) };
    let mut pid = 0;
    // SAFETY: `pid` живёт на стеке до конца вызова; для пустого окна система вернёт ноль.
    unsafe { GetWindowThreadProcessId(at, Some(&raw mut pid)) };
    if pid == guarded || pid == 0 {
        TOUCHED.store(true, Ordering::SeqCst);
    }
}

/// Прочитать часть события, которую просит `what`.
fn read<T: Default>(input: HRAWINPUT, what: RAW_INPUT_DATA_COMMAND_FLAGS) -> Option<T> {
    let mut out = T::default();
    let mut size = u32::try_from(size_of::<T>()).ok()?;
    let header = u32::try_from(size_of::<RAWINPUTHEADER>()).ok()?;
    // SAFETY: `out` простая запись Win32, `size` её размер: больше система не запишет.
    let got = unsafe {
        GetRawInputData(
            input,
            what,
            Some((&raw mut out).cast()),
            &raw mut size,
            header,
        )
    };
    (got != u32::MAX && got != 0).then_some(out)
}
