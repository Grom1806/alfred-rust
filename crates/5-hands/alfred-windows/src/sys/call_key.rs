//! Клавиша вызова на всю систему: `RegisterHotKey`. Система сама сообщает о ней одной, остальных
//! нажатий хозяина Альфред не видит (никаких хуков клавиатуры).

use std::sync::mpsc;

use ::windows::Win32::Foundation::ERROR_HOTKEY_ALREADY_REGISTERED;
use ::windows::Win32::System::Diagnostics::Debug::MessageBeep;
use ::windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
};
use ::windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MB_OK, MSG, WM_HOTKEY};

use crate::call_key::CallKeyError;

/// Номер клавиши внутри своего потока.
const ID: i32 = 1;

/// Занять клавишу. `pressed` зовётся на каждое нажатие и отвечает, жив ли получатель; ложь
/// освобождает клавишу и завершает поток. Поток спит, пока клавишу не нажали.
pub(crate) fn listen(
    mods: u32,
    key: u16,
    pressed: impl Fn() -> bool + Send + 'static,
) -> Result<(), CallKeyError> {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("alfred-call-key".into())
        .spawn(move || run(mods, key, &pressed, &tx))
        .map_err(|_| CallKeyError::Refused)?;
    rx.recv().unwrap_or(Err(CallKeyError::Refused))
}

fn run(
    mods: u32,
    key: u16,
    pressed: &dyn Fn() -> bool,
    ready: &mpsc::SyncSender<Result<(), CallKeyError>>,
) {
    // SAFETY: без окна: сообщения приходят в очередь этого же потока, указателей нет.
    let taken = unsafe {
        RegisterHotKey(
            None,
            ID,
            HOT_KEY_MODIFIERS(mods) | MOD_NOREPEAT,
            u32::from(key),
        )
    };
    let result = taken.map_err(|e| {
        if e.code() == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult() {
            CallKeyError::Busy
        } else {
            CallKeyError::Refused
        }
    });
    let failed = result.is_err();
    let _ = ready.send(result);
    if failed {
        return;
    }
    let mut msg = MSG::default();
    // SAFETY: `msg` живёт на время вызова; очередь принадлежит этому потоку. Ноль и -1: выход.
    while unsafe { GetMessageW(&raw mut msg, None, 0, 0) }.0 > 0 {
        if msg.message != WM_HOTKEY {
            continue;
        }
        if !pressed() {
            break;
        }
        // SAFETY: без указателей. Короткий звук Windows: хозяин слышит, что вызов принят.
        let _ = unsafe { MessageBeep(MB_OK) };
    }
    // SAFETY: клавиша занята этим же потоком выше.
    let _ = unsafe { UnregisterHotKey(None, ID) };
}
