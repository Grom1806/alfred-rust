//! Присмотр Windows за папками: `ReadDirectoryChangesW` копит изменения сама, а поток спит, пока ей
//! не о чем сказать.

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::{Component, Path, Prefix};

use ::windows::Win32::Foundation::{
    ERROR_IO_INCOMPLETE, ERROR_NOTIFY_ENUM_DIR, HANDLE, WAIT_OBJECT_0,
};
use ::windows::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW,
    ReadDirectoryChangesW,
};
use ::windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use ::windows::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects,
};
use ::windows::core::HSTRING;

/// Столько слов по четыре байта Windows копит, пока мы разбираем прошлый ответ: около двухсот имён.
const WORDS: u32 = 8 * 1024;
/// Так `GetDriveTypeW` называет диск самого компьютера.
const DRIVE_FIXED: u32 = 3;

/// Звонок, от которого просыпается поток присмотра.
pub(crate) struct Bell(OwnedHandle);

impl Bell {
    pub(crate) fn new() -> Option<Self> {
        // SAFETY: событие без имени. Само оно не гаснет: этого `GetOverlappedResult` не допускает.
        let event = unsafe { CreateEventW(None, true, false, None) }.ok()?;
        // SAFETY: дескриптор только что выдан нам, закроет его один `OwnedHandle`.
        Some(Self(unsafe { OwnedHandle::from_raw_handle(event.0) }))
    }

    pub(crate) fn ring(&self) {
        // SAFETY: событие живо, пока жив `self`.
        let _ = unsafe { SetEvent(self.handle()) };
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }
}

/// Папка под присмотром вместе со всем, что внутри. Живёт в одном потоке: с его концом Windows
/// снимает и вопрос.
pub(crate) struct Eye {
    dir: File,
    bell: Bell,
    /// Пока вопрос задан, в `call` и `told` пишет Windows, поэтому это указатели, а не `Box`.
    call: *mut OVERLAPPED,
    told: *mut [u32],
    asked: bool,
}

impl Eye {
    /// Начать присмотр. `None`: папка не открылась или лежит не на диске самого компьютера, сетевой об
    /// изменениях может и промолчать.
    pub(crate) fn open(root: &Path) -> Option<Self> {
        if !on_own_disk(root) {
            return None;
        }
        // Другим программам открытая так папка не мешает ни писать, ни переименовывать, ни удалять.
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let dir = OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY.0)
            .share_mode(share.0)
            .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED).0)
            .open(root)
            .ok()?;
        let bell = Bell::new()?;
        let call = OVERLAPPED {
            hEvent: bell.handle(),
            ..OVERLAPPED::default()
        };
        let mut eye = Self {
            dir,
            bell,
            call: Box::into_raw(Box::new(call)),
            told: Box::into_raw(vec![0; WORDS as usize].into_boxed_slice()),
            asked: false,
        };
        eye.ask().then_some(eye)
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.dir.as_raw_handle())
    }

    /// Спросить, что изменится дальше. Изменения между вопросами Windows не теряет.
    fn ask(&mut self) -> bool {
        let what = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_LAST_WRITE
            | FILE_NOTIFY_CHANGE_SIZE;
        // SAFETY: на прошлый вопрос уже ответили; место выровнено на четыре байта, названо своей длиной
        // и вместе с `call` живо до ответа: за этим следит `Drop`.
        let asked = unsafe {
            ReadDirectoryChangesW(
                self.handle(),
                self.told.cast::<c_void>(),
                WORDS * 4,
                true,
                what,
                None,
                Some(self.call),
                None,
            )
        };
        self.asked = asked.is_ok();
        self.asked
    }

    /// Ответ, о котором прозвенел звонок. Пусто: изменений было больше, чем помещается. `None`:
    /// следить больше не за чем.
    fn hear(&mut self) -> Option<Vec<u32>> {
        let mut len = 0;
        // SAFETY: папка и `call` живы, пока жив `self`; ждать здесь нечего.
        let heard = unsafe { GetOverlappedResult(self.handle(), self.call, &raw mut len, false) };
        let is = |code: ::windows::Win32::Foundation::WIN32_ERROR| {
            heard.as_ref().is_err_and(|e| e.code() == code.to_hresult())
        };
        self.asked = is(ERROR_IO_INCOMPLETE);
        if is(ERROR_NOTIFY_ENUM_DIR) {
            return Some(Vec::new());
        }
        heard.ok()?;
        // SAFETY: Windows дописала ответ и до следующего вопроса это место не трогает.
        let told = unsafe { &*self.told };
        let words = usize::try_from(len.div_ceil(4)).ok()?;
        told.get(..words).map(<[u32]>::to_vec)
    }
}

impl Drop for Eye {
    fn drop(&mut self) {
        let mut len = 0;
        // SAFETY: незакрытый вопрос сначала снимается, и конца его дожидаются; после этого Windows ни в
        // `call`, ни в `told` не пишет, а `Box` забирает каждый указатель один раз.
        unsafe {
            if self.asked {
                let _ = CancelIoEx(self.handle(), Some(self.call));
                let _ = GetOverlappedResult(self.handle(), self.call, &raw mut len, true);
            }
            drop(Box::from_raw(self.call));
            drop(Box::from_raw(self.told));
        }
    }
}

/// Спать, пока в одной из папок что-то не изменится: её номер и ответ Windows. `None`: прозвенел
/// `stop` или следить больше не за чем.
pub(crate) fn next(eyes: &mut [Eye], stop: &Bell) -> Option<(usize, Vec<u32>)> {
    let bells = std::iter::once(stop).chain(eyes.iter().map(|eye| &eye.bell));
    let bells: Vec<HANDLE> = bells.map(Bell::handle).collect();
    // SAFETY: события живы, пока живы `stop` и `eyes`.
    let rang = unsafe { WaitForMultipleObjects(&bells, false, INFINITE) };
    let rang = usize::try_from(rang.0.checked_sub(WAIT_OBJECT_0.0)?).ok()?;
    let at = rang.checked_sub(1)?;
    let eye = eyes.get_mut(at)?;
    let told = eye.hear()?;
    eye.ask().then_some((at, told))
}

fn on_own_disk(root: &Path) -> bool {
    let Some(Component::Prefix(disk)) = root.components().next() else {
        return false;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = disk.kind() else {
        return false;
    };
    let disk = HSTRING::from(format!("{}:\\", char::from(letter)));
    // SAFETY: строка живёт на время вызова.
    unsafe { GetDriveTypeW(&disk) == DRIVE_FIXED }
}
