//! Событие «впереди другое окно»: `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` в своём потоке.
//!
//! Ни опроса, ни таймеров: поток спит в `GetMessageW`, система будит его только на смене окна
//! впереди. Запись окна в событии не хранится: подписчик сам спросит, что впереди, когда решит.

use std::cell::RefCell;
use std::sync::mpsc;

use ::windows::Win32::Foundation::HWND;
use ::windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use ::windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_SYSTEM_FOREGROUND, GetMessageW, MSG, PostQuitMessage, TranslateMessage,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};

thread_local! {
    /// Кому колбэк сообщает о событии; ложь в ответ — получателя больше нет. Колбэк
    /// `OUTOFCONTEXT` вызывается в потоке, поставившем подписку, поэтому достаточно локальной
    /// для потока ячейки.
    static SINK: RefCell<Option<Box<dyn Fn() -> bool>>> = const { RefCell::new(None) };
}

/// Колбэк системы: кто-то вышел вперёд. Только отправка в канал; нет получателя — выходим из цикла.
unsafe extern "system" fn on_foreground(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    let alive = SINK.with(|s| s.borrow().as_ref().is_some_and(|notify| notify()));
    if !alive {
        // SAFETY: колбэк идёт в потоке цикла сообщений; запрос выхода из него безопасен.
        unsafe { PostQuitMessage(0) };
    }
}

/// Запустить слежение: `notify` вызывается в потоке слежения на каждую смену окна впереди и
/// отвечает «получатель жив»; ложь завершает поток. Ложь в ответе — подписка не вышла.
pub(crate) fn watch_foreground(notify: impl Fn() -> bool + Send + 'static) -> bool {
    let (ready_tx, ready_rx) = mpsc::sync_channel::<bool>(1);
    let spawned = std::thread::Builder::new()
        .name("alfred-focus".into())
        .spawn(move || run(Box::new(notify), &ready_tx));
    spawned.is_ok() && ready_rx.recv().unwrap_or(false)
}

fn run(notify: Box<dyn Fn() -> bool>, ready: &mpsc::SyncSender<bool>) {
    SINK.with(|s| *s.borrow_mut() = Some(notify));
    // SAFETY: колбэк — функция с нужной подписью, живёт весь процесс; `OUTOFCONTEXT` не
    // внедряет код в чужие процессы; свои окна пропускаются флагом.
    let hook = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(on_foreground),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    let ok = !hook.is_invalid();
    let _ = ready.send(ok);
    if !ok {
        return;
    }
    let mut msg = MSG::default();
    // SAFETY: `msg` живёт на стеке; цикл сообщений своего потока; `GetMessageW` спит до события.
    unsafe {
        while GetMessageW(&raw mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
        let _ = UnhookWinEvent(hook);
    }
}
