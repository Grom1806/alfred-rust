//! Буфер Windows: взять из него текст и положить свой. Открывается на каждый раз и тут же закрывается.

use std::time::Duration;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::core::w;

use super::{Result, What, Window};
use crate::hidden::Hidden;

/// Обычный текст, `CF_UNICODETEXT`.
const TEXT: u32 = 13;
/// Длиннее в поле всё равно не войдёт.
const MOST: usize = 200_000;

/// Открытый буфер; закрывается сам.
struct Open;

impl Open {
    /// Буфер один на всех, и другая программа могла взять его на мгновение.
    fn new(window: &Window) -> Result<Self> {
        const TRIES: usize = 6;
        let mut last = Ok(());
        for n in 0..TRIES {
            if n > 0 {
                std::thread::sleep(Duration::from_millis(10));
            }
            // SAFETY: окно своё и живо; пара к удачному вызову в `Drop`.
            last = unsafe { OpenClipboard(Some(window.handle())) };
            if last.is_ok() {
                break;
            }
        }
        last.what("буфер").map(|()| Self)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: буфер открыт этим же потоком в `new`.
        let _ = unsafe { CloseClipboard() };
    }
}

/// Текст из буфера; `None`: в нём пусто, картинка или файлы.
pub(crate) fn read(window: &Window) -> Option<Hidden> {
    let _open = Open::new(window).ok()?;
    // SAFETY: память записи принадлежит буферу и жива, пока он открыт; читается не больше её размера,
    // пока она закреплена.
    unsafe {
        let held = HGLOBAL(GetClipboardData(TEXT).ok()?.0);
        let most = (GlobalSize(held) / size_of::<u16>()).min(MOST);
        let start = GlobalLock(held).cast::<u16>();
        if start.is_null() {
            return None;
        }
        let units = std::slice::from_raw_parts(start, most);
        let text = units.split(|unit| *unit == 0).next().unwrap_or_default();
        let text = Hidden::new(String::from_utf16_lossy(text));
        let _ = GlobalUnlock(held);
        Some(text)
    }
}

/// Положить текст. `private`: в историю буфера и в облако Windows его не возьмёт.
pub(crate) fn write(window: &Window, text: &Hidden, private: bool) -> Result<()> {
    let _open = Open::new(window)?;
    // SAFETY: буфер открыт этим же потоком.
    unsafe { EmptyClipboard() }.what("буфер")?;
    let units = text.text().encode_utf16().chain([0]);
    put(TEXT, &units.flat_map(u16::to_ne_bytes).collect::<Vec<u8>>())?;
    if private {
        // Важно только само имя такой записи, что в ней лежит, никто не читает.
        // SAFETY: имя статическое и кончается нулём.
        let mark =
            unsafe { RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")) };
        put(mark, &[0; 4])?;
    }
    Ok(())
}

/// Отдать буферу копию этих байт.
fn put(format: u32, bytes: &[u8]) -> Result<()> {
    // SAFETY: копируется ровно столько, сколько выделено, пока память закреплена. Принятую память
    // дальше держит Windows, непринятая осталась нашей и освобождается здесь.
    unsafe {
        let held = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).what("буфер")?;
        let start = GlobalLock(held).cast::<u8>();
        if !start.is_null() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), start, bytes.len());
            let _ = GlobalUnlock(held);
        }
        let done = SetClipboardData(format, Some(HANDLE(held.0)));
        if done.is_err() {
            let _ = GlobalFree(Some(held));
        }
        done.map(|_| ()).what("буфер")
    }
}
