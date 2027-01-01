//! Переднее окно: вывести вперёд, узнать, что впереди и не вопрос ли это.

use ::windows::Win32::Foundation::{HWND, LPARAM};
use ::windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use ::windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, IsWindowEnabled, MOUSEINPUT, SendInput,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumThreadWindows, GA_ROOTOWNER, GW_OWNER, GWL_STYLE, GetAncestor,
    GetForegroundWindow, GetWindow, GetWindowLongPtrW, GetWindowThreadProcessId, IsWindowVisible,
    SetForegroundWindow, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_THICKFRAME,
};
use alfred_domain::WindowRef;

use super::{hwnd_to_u64, u64_to_hwnd, window_class};
use crate::machine::fills_screen;

/// Сколько раз и с какой паузой смотрим, вышло ли окно вперёд.
const FRONT_LOOKS: u32 = 10;

const FRONT_STEP: std::time::Duration = std::time::Duration::from_millis(15);

/// Вывести окно вперёд. Возврат `true` — система приняла просьбу; что окно впереди, проверяет
/// вызывающий через [`foreground_root`].
///
/// Сначала обычный `SetForegroundWindow`. Windows отказывает ему, если вызывающий процесс не
/// получал последнего ввода (наш случай: хозяин говорит голосом, ввода в Альфреда нет), и тогда
/// окно лишь мигает на панели задач. Если окно впереди не оказалось, применяется обходной путь:
/// на время вызова поток присоединяется к потоку окна, которое сейчас впереди, и получает
/// право на передний план. Присоединение Windows в своих условиях не называет, поэтому последним
/// остаётся документированное «вызывающий получил последний ввод»: пустое событие мыши
/// (ни движения, ни кнопок), после которого просьба повторяется. Открытое меню впереди отменяет и
/// это: <https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setforegroundwindow>.
///
/// `nudge` — можно ли послать пустое событие: только по команде хозяина и в уроке, не в фоне.
/// Поверх игры и видео на весь экран остаётся одна обычная просьба: ни присоединения, ни события.
/// Рабочий стол тоже во весь экран, но он не в счёт. Игру в обычном окне с рамкой от другой
/// программы не отличить, туда пустое событие уйти может. Клавиши не шлются. Идёт слежение и
/// хозяин вернулся — окно у него не отнимается ни одним способом.
pub(crate) fn bring_to_front(handle: u64, nudge: bool) -> bool {
    let hwnd = u64_to_hwnd(handle);
    // SAFETY: `SetForegroundWindow` безопасна для любого значения дескриптора.
    let ask = || unsafe { SetForegroundWindow(hwnd) }.as_bool();
    let mut accepted = false;
    for attempt in [
        &ask as &dyn Fn() -> bool,
        &|| attached_to_front(hwnd),
        &|| nudge && after_empty_input(hwnd),
    ] {
        if crate::owner::owner_came() {
            return false;
        }
        // Согласие ещё не значит, что окно вышло: смотрим сами.
        if attempt() {
            accepted = true;
            if came_forward(handle) {
                return true;
            }
        }
    }
    accepted
}

/// Дождаться, что окно (или его диалог) впереди: чужой процесс меняет активное окно не сразу.
fn came_forward(handle: u64) -> bool {
    for _ in 0..FRONT_LOOKS {
        // SAFETY: только чтение: само окно впереди или его диалог.
        let front = hwnd_to_u64(unsafe { GetForegroundWindow() });
        if front == handle || foreground_root().is_some_and(|w| w.handle == handle) {
            return true;
        }
        std::thread::sleep(FRONT_STEP);
    }
    false
}

/// Та же просьба после пустого своего ввода.
fn after_empty_input(hwnd: HWND) -> bool {
    if foreground_root().is_none_or(|w| fills_screen(w.handle)) {
        return false;
    }
    let empty = [INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT::default(),
        },
    }];
    let Ok(size) = i32::try_from(size_of::<INPUT>()) else {
        return false;
    };
    // SAFETY: массив и размер структуры соответствуют друг другу; пустое событие ничего не жмёт.
    let sent = crate::owner::own_input(|| unsafe { SendInput(&empty, size) });
    // SAFETY: `SetForegroundWindow` безопасна для любого значения дескриптора.
    sent == Ok(1) && unsafe { SetForegroundWindow(hwnd) }.as_bool()
}

/// Попросить от имени потока переднего окна. К игре и видео на весь экран не цепляемся.
fn attached_to_front(hwnd: HWND) -> bool {
    if foreground_root().is_none_or(|w| fills_screen(w.handle)) {
        return false;
    }
    // SAFETY: чтение номера текущего потока и переднего окна, без побочных эффектов.
    let (me, front_thread) = unsafe {
        let front = GetForegroundWindow();
        if front.0.is_null() {
            return false;
        }
        (GetCurrentThreadId(), GetWindowThreadProcessId(front, None))
    };
    if front_thread == 0 || front_thread == me {
        return false;
    }
    // SAFETY: присоединяем свой поток к потоку переднего окна и обязательно отсоединяем
    // тем же вызовом ниже; между ними только `SetForegroundWindow` и `BringWindowToTop`.
    unsafe {
        if !AttachThreadInput(me, front_thread, true).as_bool() {
            return false;
        }
        let ok = SetForegroundWindow(hwnd).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = AttachThreadInput(me, front_thread, false);
        ok
    }
}

/// Само окно, куда сейчас идут клавиши, пусть это и диалог.
pub(crate) fn front_window() -> u64 {
    // SAFETY: только чтение состояния системы.
    hwnd_to_u64(unsafe { GetForegroundWindow() })
}

/// Окно, которое сейчас впереди; для диалога — его окно-владелец верхнего уровня.
pub(crate) fn foreground_root() -> Option<WindowRef> {
    // SAFETY: только чтение состояния системы; все значения дескрипторов безопасны для вызовов.
    unsafe {
        let front = GetForegroundWindow();
        if front.0.is_null() {
            return None;
        }
        let root = GetAncestor(front, GA_ROOTOWNER);
        let hwnd = if root.0.is_null() { front } else { root };
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&raw mut pid));
        (pid != 0).then(|| WindowRef {
            handle: hwnd_to_u64(hwnd),
            pid,
        })
    }
}

/// Окно, куда идут клавиши, если оно ждёт ответа. Класс `#32770` есть только у диалогов самой
/// Windows; у Qt, Electron, Java, WPF и приложений Магазина класс свой, поэтому вопрос узнаётся
/// по поведению окна: у него есть видимый владелец, или оно заперло другое окно своего потока,
/// или его нельзя ни растянуть, ни свернуть. Лишнее «это вопрос» стоит отказа рядом с опасной
/// кнопкой, пропуск — нажатого «Удалить».
pub(crate) fn front_dialog() -> Option<WindowRef> {
    // SAFETY: только чтение состояния системы; все значения дескрипторов безопасны для вызовов.
    let (front, pid, thread) = unsafe {
        let front = GetForegroundWindow();
        if front.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        let thread = GetWindowThreadProcessId(front, Some(&raw mut pid));
        (front, pid, thread)
    };
    let handle = hwnd_to_u64(front);
    let class = window_class(handle);
    // Рабочий стол и панель задач тоже не растягиваются, но вопросов не задают.
    if class
        .as_deref()
        .is_some_and(alfred_desktop::is_shell_surface)
    {
        return None;
    }
    let asks = class.is_none_or(|c| c == alfred_desktop::DIALOG)
        || owned(front)
        || window_style(front).is_none_or(|s| s & FRAME == 0)
        || locks_other(front, thread);
    asks.then_some(WindowRef { handle, pid })
}

/// Главное окно программы, построенное как диалог: видимого хозяина нет, его можно свернуть, и
/// других окон своего потока оно не запирает. Не прочитать: нет.
pub(crate) fn stands_alone(handle: u64) -> bool {
    let window = u64_to_hwnd(handle);
    // SAFETY: только чтение; для мёртвого окна поток нулевой.
    let thread = unsafe { GetWindowThreadProcessId(window, None) };
    thread != 0
        && window_class(handle).is_some()
        && window_style(window).is_some_and(|s| s & WS_MINIMIZEBOX.0 != 0)
        && !owned(window)
        && !locks_other(window, thread)
}

/// Есть ли у окна видимый хозяин.
fn owned(window: HWND) -> bool {
    // SAFETY: только чтение; мёртвое окно даёт ошибку или ноль.
    unsafe { GetWindow(window, GW_OWNER).is_ok_and(|o| IsWindowVisible(o).as_bool()) }
}

/// Приметы обычного окна: его можно растянуть, свернуть или развернуть.
const FRAME: u32 = WS_THICKFRAME.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0;

/// Стиль окна; `None` — не прочитать.
fn window_style(hwnd: HWND) -> Option<u32> {
    // SAFETY: только чтение, дескриптор любой.
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
    // Стили занимают младшие 32 бита: усечение здесь задумано.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let style = style as u32;
    (style != 0).then_some(style)
}

/// Держит ли окно впереди запертым другое обычное окно того же потока: так ведут себя модальные
/// вопросы без владельца. Тени и подсветки рамок тоже заперты, но рамки у них самих нет.
fn locks_other(front: HWND, thread: u32) -> bool {
    /// # Safety
    /// `lparam` обязан быть `*mut (HWND, bool)`, живым на время перечисления.
    unsafe extern "system" fn look(hwnd: HWND, lparam: LPARAM) -> ::windows::core::BOOL {
        // SAFETY: `locks_other` передаёт ровно этот указатель, колбэк идёт в том же потоке.
        let (front, found) = unsafe { &mut *(lparam.0 as *mut (HWND, bool)) };
        // SAFETY: `hwnd` выдан системой только что; оба вызова только читают.
        let shut = unsafe { IsWindowVisible(hwnd).as_bool() && !IsWindowEnabled(hwnd).as_bool() };
        *found = shut && hwnd != *front && window_style(hwnd).is_some_and(|s| s & FRAME != 0);
        (!*found).into()
    }
    let mut state = (front, false);
    let ptr = std::ptr::from_mut(&mut state) as isize;
    // SAFETY: `state` живёт дольше перечисления; прерванный обход оставляет найденное.
    let _ = unsafe { EnumThreadWindows(thread, Some(look), LPARAM(ptr)) };
    state.1
}
