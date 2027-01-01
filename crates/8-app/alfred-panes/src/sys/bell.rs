//! Звонок между потоками и сон, пока ничего не происходит.

use std::sync::Arc;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
    PeekMessageW, QS_ALLINPUT, TranslateMessage, WM_QUIT,
};

use super::{Result, What};

/// Звонок из другого потока: «готово, проснись».
#[derive(Clone)]
pub(crate) struct Bell(Arc<Handle>);

struct Handle(HANDLE);

// SAFETY: событием Windows можно пользоваться из любого потока, дескриптор закрывается один раз.
unsafe impl Send for Handle {}
// SAFETY: то же самое; `SetEvent` сам себе синхронизация.
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: последний владелец закрывает свой дескриптор.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Bell {
    /// Новый, ещё не звонивший.
    pub(crate) fn new() -> Result<Self> {
        // SAFETY: событие без имени, сбрасывается само после пробуждения.
        let event = unsafe { CreateEventW(None, false, false, None) }.what("звонок")?;
        Ok(Self(Arc::new(Handle(event))))
    }

    /// Разбудить.
    pub(crate) fn ring(&self) {
        // SAFETY: дескриптор жив, пока жив `self`.
        let _ = unsafe { SetEvent(self.0.0) };
    }
}

/// Очередь кадров одного листа: сигнал, что экран готов взять следующий.
#[derive(Clone, Copy)]
pub(crate) struct Turn(pub(super) HANDLE);

/// Спать, пока не позвонят, не придёт сообщение окну, не освободится кадр или не выйдет срок. Без
/// срока спит сколько угодно: ни таймеров, ни кадров в это время нет. Отвечает, чей кадр готов.
pub(crate) fn wait(bell: &Bell, turns: &[Turn], limit: Option<Duration>) -> Option<usize> {
    let ms = limit.map_or(INFINITE, |limit| {
        // Срок в полмиллисекунды не должен превращаться в ноль: это уже не сон, а бег на месте.
        (limit.as_micros().div_ceil(1_000)).min(u128::from(INFINITE - 1)) as u32
    });
    let mut all = vec![bell.0.0];
    all.extend(turns.iter().take(60).map(|turn| turn.0));
    // SAFETY: дескриптор звонка жив, пока жив `bell`, а кадры принадлежат листам открытых окон,
    // и ни одно окно не закрывается, пока этот поток спит.
    let woke =
        unsafe { MsgWaitForMultipleObjectsEx(Some(&all), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
    let which = woke.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
    (1..all.len()).contains(&which).then(|| which - 1)
}

/// Раздать окнам их сообщения. `false`: Windows просит программу закончить.
pub(crate) fn pump() -> bool {
    let mut message = MSG::default();
    // SAFETY: очередь своего потока, `message` живёт весь цикл.
    unsafe {
        while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
            if message.message == WM_QUIT {
                return false;
            }
            let _ = TranslateMessage(&raw const message);
            DispatchMessageW(&raw const message);
        }
    }
    true
}
