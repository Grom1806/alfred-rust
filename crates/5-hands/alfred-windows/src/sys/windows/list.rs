//! Перечисление окон и чтение их подписей: верхний уровень, диалоги, дочерние.
//!
//! Личных окон самого Альфреда ([`is_private`]) нет ни в одном списке: отсюда начинает всё, что
//! ищет, читает и снимает окна. И снимать его плеер они поэтому не мешают: процесс у них общий, а
//! соседнее окно, которое нельзя прочитать, сошло бы за окно с паролем.

use ::windows::Win32::Foundation::{FALSE, HWND, LPARAM, TRUE};
use ::windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use ::windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GA_ROOTOWNER, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor,
    GetClassNameW, GetWindow, GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible, WS_CAPTION, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};
use alfred_desktop::{DIALOG, SYSTEM_DIALOGS};
use alfred_domain::WindowRef;

use super::{hwnd_to_u64, is_cloaked, is_private, u64_to_hwnd};

/// Длина стекового буфера под заголовок окна.
const TITLE_CAP: usize = 256;

/// Что собирает [`collect`]: обычные окна или только скрытые DWM.
struct TopQuery<'a> {
    cloaked: bool,
    out: &'a mut Vec<WindowRef>,
}

/// Колбэк `EnumWindows`: собирает видимые окна верхнего уровня без владельца и не tool-окна.
///
/// # Safety
/// `lparam` обязан быть `*mut TopQuery`, живым на время вызова `EnumWindows`.
unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> ::windows::core::BOOL {
    // SAFETY: `enumerate` передаёт здесь ровно `&mut TopQuery`, а `EnumWindows` вызывает
    // колбэк синхронно в том же потоке, пока значение живо.
    let q = unsafe { &mut *(lparam.0 as *mut TopQuery<'_>) };
    // SAFETY: `hwnd` выдан системой только что; все вызовы безопасны для любого значения.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return TRUE;
        }
        // GetWindow вернёт Err, если владельца нет, — это и нужно.
        if GetWindow(hwnd, GW_OWNER).is_ok() {
            return TRUE;
        }
        // Старшие биты стиля нам не нужны: сравниваем только флаг tool-окна.
        // Расширенные стили занимают младшие 32 бита: усечение здесь задумано.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if ex & WS_EX_TOOLWINDOW.0 != 0 {
            return TRUE;
        }
        // Скрытые DWM окна (спящие UWP-рамки, окна других рабочих столов) видимы для
        // `IsWindowVisible`, но на экране их нет: это не окна программы.
        if is_cloaked(hwnd) != q.cloaked || is_private(hwnd_to_u64(hwnd)) {
            return TRUE;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&raw mut pid));
        if pid != 0 {
            q.out.push(WindowRef {
                handle: hwnd_to_u64(hwnd),
                pid,
            });
        }
    }
    TRUE
}

/// Дописать в `out` видимые окна верхнего уровня. Ошибка системы — пустой результат.
pub(crate) fn top_level_windows(out: &mut Vec<WindowRef>) {
    enumerate(TopQuery {
        cloaked: false,
        out,
    });
}

/// Окна, скрытые DWM: спящие рамки приложений Магазина и окна других рабочих столов. Чем именно
/// они скрыты, различает [`crate::sys::on_other_desktop`].
pub(crate) fn cloaked_windows(out: &mut Vec<WindowRef>) {
    enumerate(TopQuery { cloaked: true, out });
}

fn enumerate(mut q: TopQuery<'_>) {
    let ptr = std::ptr::from_mut(&mut q) as isize;
    // SAFETY: колбэк `collect` ожидает именно `*mut TopQuery`; `q` живёт дольше вызова.
    // Если перечисление прервалось, в векторе остаётся то, что успели собрать.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(ptr)) };
}

/// Класс окна верхнего уровня (имя оконного класса, не содержимое окна).
pub(crate) fn window_class(handle: u64) -> Option<String> {
    let mut buf = [0u16; 64];
    // SAFETY: буфер живой и своей длины; для мёртвого окна вернётся ноль.
    let n = unsafe { GetClassNameW(u64_to_hwnd(handle), &mut buf) };
    let n = usize::try_from(n).ok().filter(|n| *n > 0)?;
    Some(String::from_utf16_lossy(&buf[..n]))
}

/// Заголовок окна (обрезается до 255 символов). Пустая строка — заголовка нет, окно исчезло или оно
/// личное.
pub(crate) fn window_title(handle: u64) -> String {
    if is_private(handle) {
        return String::new();
    }
    let mut buf = [0u16; TITLE_CAP];
    // SAFETY: `buf` живёт на стеке и передаётся срезом, длину знает сама функция;
    // для несуществующего окна вернётся 0.
    let n = unsafe { GetWindowTextW(u64_to_hwnd(handle), &mut buf) };
    let n = usize::try_from(n).unwrap_or(0);
    String::from_utf16_lossy(buf.get(..n).unwrap_or_default())
}

/// Что собирает [`collect_dialogs`]: процесс и найденные окна.
struct DialogQuery {
    pid: u32,
    out: Vec<WindowRef>,
}

/// Колбэк `EnumWindows`: видимые окна верхнего уровня заданного процесса, у которых есть
/// владелец (диалоги). Именно их пропускает [`collect`].
///
/// # Safety
/// `lparam` обязан быть `*mut DialogQuery`, живым на время вызова `EnumWindows`.
unsafe extern "system" fn collect_dialogs(hwnd: HWND, lparam: LPARAM) -> ::windows::core::BOOL {
    // SAFETY: `dialogs_of` передаёт здесь ровно `&mut DialogQuery`, а `EnumWindows` вызывает
    // колбэк синхронно в том же потоке, пока значение живо.
    let q = unsafe { &mut *(lparam.0 as *mut DialogQuery) };
    // SAFETY: `hwnd` выдан системой только что; все вызовы безопасны для любого значения.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || GetWindow(hwnd, GW_OWNER).is_err() {
            return TRUE;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&raw mut pid));
        let handle = hwnd_to_u64(hwnd);
        if pid == q.pid && !is_private(handle) {
            q.out.push(WindowRef { handle, pid });
        }
    }
    TRUE
}

/// Видимые диалоги (окна с владельцем) процесса `pid`.
pub(crate) fn dialogs_of(pid: u32) -> Vec<WindowRef> {
    let mut q = DialogQuery {
        pid,
        out: Vec::new(),
    };
    let ptr = std::ptr::from_mut(&mut q) as isize;
    // SAFETY: колбэк `collect_dialogs` ожидает именно `*mut DialogQuery`; `q` живёт дольше вызова.
    let _ = unsafe { EnumWindows(Some(collect_dialogs), LPARAM(ptr)) };
    q.out
}

/// Больше окон поверх одного не бывает: дальше тени и подсказки.
const MOST_OVER: usize = 4;
/// Класс всплывшего меню Windows.
const MENU: &str = "#32768";

/// Что собирает [`collect_over`]: окно дела, его процесс и поток, найденные окна сверху вниз.
struct OverQuery {
    main: HWND,
    pid: u32,
    thread: u32,
    out: Vec<WindowRef>,
}

/// Колбэк `EnumWindows` (порядок у него сверху вниз): видимые окна того же процесса, которые
/// принадлежат окну дела, и меню его потока. Окно под самим окном дела поверх него не лежит.
///
/// # Safety
/// `lparam` обязан быть `*mut OverQuery`, живым на время вызова `EnumWindows`.
unsafe extern "system" fn collect_over(hwnd: HWND, lparam: LPARAM) -> ::windows::core::BOOL {
    // SAFETY: `windows_over` передаёт здесь ровно `&mut OverQuery`, а `EnumWindows` вызывает
    // колбэк синхронно в том же потоке, пока значение живо.
    let q = unsafe { &mut *(lparam.0 as *mut OverQuery) };
    if hwnd == q.main {
        return FALSE;
    }
    // SAFETY: `hwnd` выдан системой только что; все вызовы безопасны для любого значения.
    unsafe {
        let mut pid = 0u32;
        let thread = GetWindowThreadProcessId(hwnd, Some(&raw mut pid));
        if pid != q.pid || !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return TRUE;
        }
        let handle = hwnd_to_u64(hwnd);
        let ours = GetAncestor(hwnd, GA_ROOTOWNER) == q.main
            || thread == q.thread && window_class(handle).as_deref() == Some(MENU);
        // Стили занимают младшие 32 бита: усечение здесь задумано.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (style, ex) = (
            GetWindowLongPtrW(hwnd, GWL_STYLE) as u32,
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32,
        );
        // Щелчок проходит насквозь, или окно заперто и без заголовка: это тень и подсветка рамки.
        let shade = ex & WS_EX_TRANSPARENT.0 != 0
            || !IsWindowEnabled(hwnd).as_bool() && style & WS_CAPTION.0 != WS_CAPTION.0;
        if ours && !shade && !is_cloaked(hwnd) && !is_private(handle) {
            q.out.push(WindowRef { handle, pid });
        }
    }
    (q.out.len() < MOST_OVER).into()
}

/// Окна, которые лежат поверх окна `main` и принадлежат ему (диалоги, меню), сверху вниз. Окон
/// других программ здесь не бывает. У браузера сюда входят только диалоги самой Windows: свои
/// окошки («Сохранить пароль?», автозаполнение, расширения) к странице не относятся.
pub(crate) fn windows_over(main: u64) -> Vec<WindowRef> {
    let hwnd = u64_to_hwnd(main);
    let mut pid = 0u32;
    // SAFETY: чтение номера процесса и потока; для мёртвого окна ноль.
    let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    if pid == 0 {
        return Vec::new();
    }
    let mut q = OverQuery {
        main: hwnd,
        pid,
        thread,
        out: Vec::new(),
    };
    let ptr = std::ptr::from_mut(&mut q) as isize;
    // SAFETY: колбэк `collect_over` ожидает именно `*mut OverQuery`; `q` живёт дольше вызова.
    // Прерванный обход оставляет найденное.
    let _ = unsafe { EnumWindows(Some(collect_over), LPARAM(ptr)) };
    // Имени файла не узнали: считаем, что это браузер.
    if !q.out.is_empty() && super::exe_file(pid).is_none_or(|exe| alfred_domain::is_browser(&exe)) {
        q.out
            .retain(|w| window_class(w.handle).as_deref() == Some(alfred_desktop::DIALOG));
    }
    q.out
}

/// Заперто ли окно: программа ждёт ответа в другом, своём же.
pub(crate) fn is_shut(handle: u64) -> bool {
    let hwnd = u64_to_hwnd(handle);
    // SAFETY: только чтение, дескриптор любой.
    unsafe { IsWindowVisible(hwnd).as_bool() && !IsWindowEnabled(hwnd).as_bool() }
}

/// Колбэк `EnumWindows`: видимые диалоги Windows любых программ. `EnumWindows` идёт сверху вниз.
///
/// # Safety
/// `lparam` обязан быть `*mut Vec<WindowRef>`, живым на время вызова `EnumWindows`.
unsafe extern "system" fn collect_system(hwnd: HWND, lparam: LPARAM) -> ::windows::core::BOOL {
    // SAFETY: `system_dialogs` передаёт здесь ровно `&mut Vec<WindowRef>`, а `EnumWindows`
    // вызывает колбэк синхронно в том же потоке, пока вектор жив.
    let out = unsafe { &mut *(lparam.0 as *mut Vec<WindowRef>) };
    let handle = hwnd_to_u64(hwnd);
    // SAFETY: `hwnd` выдан системой только что; вызов безопасен для любого значения.
    let seen = unsafe { IsWindowVisible(hwnd).as_bool() } && !is_cloaked(hwnd);
    if !seen || window_class(handle).as_deref() != Some(DIALOG) || is_private(handle) {
        return TRUE;
    }
    let mut pid = 0u32;
    // SAFETY: то же окно, `pid` живёт на стеке.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    if pid != 0 {
        out.push(WindowRef { handle, pid });
    }
    if out.len() < SYSTEM_DIALOGS {
        TRUE
    } else {
        FALSE
    }
}

/// Видимые диалоги Windows всех программ, сверху вниз, не больше [`SYSTEM_DIALOGS`].
pub(crate) fn system_dialogs() -> Vec<WindowRef> {
    let mut out: Vec<WindowRef> = Vec::new();
    let ptr = std::ptr::from_mut(&mut out) as isize;
    // SAFETY: колбэк `collect_system` ожидает именно `*mut Vec<WindowRef>`; `out` живёт дольше
    // вызова. Прерванный колбэком обход система считает ошибкой, собранное остаётся.
    let _ = unsafe { EnumWindows(Some(collect_system), LPARAM(ptr)) };
    out
}

/// Что собирает [`collect_child`]: процесс рамки и первый чужой процесс среди дочерних окон.
struct ChildQuery {
    frame_pid: u32,
    found: u32,
}

/// Колбэк `EnumChildWindows`: первое дочернее окно не из процесса рамки.
///
/// # Safety
/// `lparam` обязан быть `*mut ChildQuery`, живым на время вызова `EnumChildWindows`.
unsafe extern "system" fn collect_child(hwnd: HWND, lparam: LPARAM) -> ::windows::core::BOOL {
    // SAFETY: `frame_child_pid` передаёт здесь ровно `&mut ChildQuery`, а `EnumChildWindows`
    // вызывает колбэк синхронно в том же потоке, пока значение живо.
    let q = unsafe { &mut *(lparam.0 as *mut ChildQuery) };
    let mut pid = 0u32;
    // SAFETY: `hwnd` выдан системой только что; вызов безопасен для любого значения.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    if pid != 0 && pid != q.frame_pid {
        q.found = pid;
        return FALSE;
    }
    TRUE
}

/// Процесс настоящей программы за рамкой `ApplicationFrameHost`: первое дочернее окно
/// из другого процесса. `None` — не нашлось (программа ещё рисует окно).
pub(crate) fn frame_child_pid(handle: u64, frame_pid: u32) -> Option<u32> {
    let mut q = ChildQuery {
        frame_pid,
        found: 0,
    };
    let ptr = std::ptr::from_mut(&mut q) as isize;
    // SAFETY: колбэк `collect_child` ожидает именно `*mut ChildQuery`; `q` живёт дольше вызова.
    // Прерывание обхода колбэком (`FALSE`) сообщается как ошибка, поэтому результат игнорируем.
    let _ =
        unsafe { EnumChildWindows(Some(u64_to_hwnd(handle)), Some(collect_child), LPARAM(ptr)) };
    (q.found != 0).then_some(q.found)
}
