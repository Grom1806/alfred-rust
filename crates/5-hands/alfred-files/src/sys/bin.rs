//! Удаление только через Корзину. Windows сама удаляет насовсем то, что в Корзину не помещается
//! или лежит на диске без неё, и при отключённых вопросах делает это молча. Три преграды:
//! размер против предела Корзины, ответ Windows перед самым удалением (`PreDeleteItem` без
//! `TSF_DELETE_RECYCLE_IF_POSSIBLE` значит «мимо Корзины») и сверка записи в Корзине после.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use ::windows::Win32::Foundation::{E_ABORT, ERROR_SUCCESS};
use ::windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetVolumeNameForVolumeMountPointW, GetVolumePathNameW,
};
use ::windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use ::windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use ::windows::Win32::UI::Shell::{
    FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOFX_RECYCLEONDELETE,
    FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl,
    IShellItem, SHCreateItemFromParsingName, TSF_DELETE_RECYCLE_IF_POSSIBLE,
};
use ::windows::core::{HRESULT, PCWSTR, Ref, Result as WinResult};

use super::{ComScope, bin_items, wide, win_err};
use crate::error::FilesError;
use crate::shell::{Recycled, default_bin_cap, fits, pick_bin};

/// Что увидели во время удаления: ещё ничего.
const NOTHING: u8 = 0;
/// Windows собиралась удалить мимо Корзины, мы запретили.
const REFUSED: u8 = 1;
/// Объект лежит в Корзине.
const BINNED: u8 = 2;

/// Слушатель удаления.
struct Sink(Arc<AtomicU8>);

::windows::core::implement_decl! {
    impl Sink as Sink_Impl: [IFileOperationProgressSink]
}

impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> WinResult<()> {
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0.unsigned_abs() == 0 {
            self.0.store(REFUSED, Ordering::Release);
            return Err(E_ABORT.into());
        }
        Ok(())
    }
    fn PostDeleteItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        result: HRESULT,
        in_bin: Ref<IShellItem>,
    ) -> WinResult<()> {
        // По описанию Windows пустой указатель здесь значит «удалено насовсем».
        if result.is_ok() && in_bin.is_some() {
            self.0.store(BINNED, Ordering::Release);
        }
        Ok(())
    }
    fn StartOperations(&self) -> WinResult<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> WinResult<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> WinResult<()> {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> WinResult<()> {
        Ok(())
    }
    fn PreMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> WinResult<()> {
        Ok(())
    }
    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> WinResult<()> {
        Ok(())
    }
    fn PreCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> WinResult<()> {
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> WinResult<()> {
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> WinResult<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> WinResult<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> WinResult<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> WinResult<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> WinResult<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> WinResult<()> {
        Ok(())
    }
}

/// Предел Корзины на диске этого пути, байт. Сначала то, что записано у Windows (раздел реестра
/// не описан в документации, поэтому это лишь первая преграда), иначе размер по умолчанию.
/// `None`: диск не ответил, решает сама Windows.
pub(crate) fn bin_cap(path: &Path) -> Option<u64> {
    let file = wide(path);
    let mut root = [0u16; 512];
    // SAFETY: строка нуль-терминирована, буфер живёт до конца вызова и передан с длиной.
    unsafe { GetVolumePathNameW(PCWSTR(file.as_ptr()), &mut root) }.ok()?;
    let mut volume = [0u16; 64];
    // SAFETY: `root` нуль-терминирован предыдущим вызовом; буфер передан с длиной.
    if unsafe { GetVolumeNameForVolumeMountPointW(PCWSTR(root.as_ptr()), &mut volume) }.is_ok() {
        let end = volume.iter().position(|c| *c == 0).unwrap_or(0);
        let name = String::from_utf16_lossy(&volume[..end]);
        // `\\?\Volume{…}\`: в реестре остаётся только `{…}`.
        if let Some(at) = name.find('{') {
            let key = wide(Path::new(&format!(
                "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\BitBucket\\Volume\\{}",
                name[at..].trim_end_matches('\\')
            )));
            let value = wide(Path::new("MaxCapacity"));
            let (mut megabytes, mut size) = (0u32, 4u32);
            // SAFETY: строки нуль-терминированы, число и его размер живут до конца вызова.
            let read = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    PCWSTR(key.as_ptr()),
                    PCWSTR(value.as_ptr()),
                    RRF_RT_REG_DWORD,
                    None,
                    Some((&raw mut megabytes).cast()),
                    Some(&raw mut size),
                )
            };
            if read == ERROR_SUCCESS {
                return Some(u64::from(megabytes) * 1024 * 1024);
            }
        }
    }
    let mut total = 0u64;
    // SAFETY: `root` нуль-терминирован; число живёт до конца вызова, остальное не нужно.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), None, Some(&raw mut total), None) }.ok()?;
    Some(default_bin_cap(total))
}

/// Убрать в Корзину. Не помещается или Корзины нет: ничего не удаляется, причина в ответе.
pub(crate) fn recycle(path: &Path) -> Result<(), FilesError> {
    if let Some(cap) = bin_cap(path)
        && !fits(path, cap)?
    {
        return Err(FilesError::NotRecyclable);
    }
    let _com = ComScope::enter()?;
    let w = wide(path);
    // SAFETY: COM инициализирован; строка нуль-терминирована и живёт весь вызов.
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None) }
        .map_err(|_| FilesError::NotFound)?;
    // SAFETY: COM инициализирован; CLSID и интерфейс заданы типами.
    let op: IFileOperation = unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_ALL) }
        .map_err(|_| win_err("file_operation"))?;
    let seen = Arc::new(AtomicU8::new(NOTHING));
    let sink: IFileOperationProgressSink = Sink(Arc::clone(&seen)).into();
    let flags =
        FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOFX_RECYCLEONDELETE;
    // SAFETY: `op`, `item` и `sink` - живые COM-объекты этого потока.
    let done = unsafe {
        op.SetOperationFlags(flags)
            .map_err(|_| win_err("recycle_flags"))?;
        op.DeleteItem(&item, &sink)
            .map_err(|_| win_err("recycle_queue"))?;
        op.PerformOperations()
            .and_then(|()| op.GetAnyOperationsAborted())
    };
    match (seen.load(Ordering::Acquire), done) {
        (REFUSED, _) => Err(FilesError::NotRecyclable),
        (_, Err(_)) => Err(win_err("recycle_perform")),
        (_, Ok(aborted)) if aborted.as_bool() => Err(win_err("recycle_aborted")),
        (BINNED, Ok(_)) => Ok(()),
        // Записи в Корзине нам не показали: ищем её сами, прежде чем обещать возврат.
        (_, Ok(_)) => {
            let want = Recycled {
                original: path.to_path_buf(),
                stored: None,
                deleted_at: crate::shell::unix_now(),
            };
            match pick_bin(&bin_items()?, &want) {
                Some(_) => Ok(()),
                None => Err(FilesError::MissedBin),
            }
        }
    }
}
