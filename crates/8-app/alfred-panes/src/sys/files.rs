//! Файлы хозяина: что запись знает о себе и окно Windows, в котором выбирают файлы.

use std::os::windows::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use windows::Win32::Foundation::{HWND, PROPERTYKEY};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantToStringAlloc};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::PropertiesSystem::{
    GPS_DEFAULT, IPropertyStore, SHGetPropertyStoreFromParsingName,
};
use windows::Win32::UI::Shell::{
    FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FileOpenDialog, IFileOpenDialog,
    IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::core::{GUID, HSTRING, PCWSTR, PWSTR, w};

use super::{Bell, Com};
use crate::shelf::{KNOWN, Tags};

/// Название записи.
const TITLE: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xf29f_85e0_4ff9_1068_ab91_0800_2b27_b3d9),
    pid: 2,
};
/// Кто читает.
const AUTHOR: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x56a3_372e_ce9c_11d2_9f0e_0060_97c6_86f6),
    pid: 2,
};
/// Длина в сотнях наносекунд.
const LONG: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x6444_0490_4c8b_11d1_8b70_0800_36b1_1a03),
    pid: 3,
};

/// Путь так, как его ждёт Windows.
pub(super) fn wide(path: &Path) -> HSTRING {
    let letters: Vec<u16> = path.as_os_str().encode_wide().collect();
    HSTRING::from_wide(&letters)
}

/// Что файл говорит о себе: то же, что показывает о нём Проводник.
pub(super) fn tags(path: &Path) -> Option<Tags> {
    let name = wide(path);
    // SAFETY: COM в этом потоке поднят, строка пути жива до конца вызова.
    let about: IPropertyStore =
        unsafe { SHGetPropertyStoreFromParsingName(&name, None, GPS_DEFAULT) }.ok()?;
    let read = |key: &PROPERTYKEY| {
        // SAFETY: ключ жив до конца вызова, ответ освобождается сам.
        unsafe { about.GetValue(key) }.ok()
    };
    let words = |key| read(key).as_ref().and_then(text).unwrap_or_default();
    let ticks = read(&LONG).and_then(|long| u64::try_from(&long).ok());
    Some(Tags {
        title: words(&TITLE),
        author: words(&AUTHOR),
        secs: ticks.map_or(0.0, |ticks| (ticks as f64 / 1e7) as f32),
    })
}

fn text(value: &PROPVARIANT) -> Option<String> {
    // SAFETY: строку Windows отдаёт во владение, `owned` освобождает её один раз.
    unsafe { PropVariantToStringAlloc(value).ok().map(|raw| owned(raw)) }
}

/// Забрать строку, которую Windows отдала во владение.
///
/// # Safety
/// `raw` кончается нулём, выделена Windows и больше никем не освобождается.
unsafe fn owned(raw: PWSTR) -> String {
    // SAFETY: условия вызова.
    unsafe {
        let text = String::from_utf16_lossy(raw.as_wide());
        CoTaskMemFree(Some(raw.0.cast_const().cast()));
        text
    }
}

/// Дать хозяину выбрать записи. Окно выбора живёт в своём потоке, поэтому узор в плеере не
/// замирает; ответ приходит позже, вместе со звонком. Пусто: он передумал.
pub(crate) fn pick(owner: isize, bell: &Bell) -> Receiver<Vec<PathBuf>> {
    let (tx, rx) = channel();
    let bell = bell.clone();
    // Не поднялся поток: канал закроется, и это то же самое, что «передумал».
    let _ = std::thread::Builder::new()
        .name("alfred-pick".to_owned())
        .spawn(move || {
            let _com = Com::window();
            let owner = HWND(std::ptr::with_exposed_provenance_mut(owner.cast_unsigned()));
            let _ = tx.send(ask(owner).unwrap_or_default());
            bell.ring();
        });
    rx
}

fn ask(owner: HWND) -> windows::core::Result<Vec<PathBuf>> {
    let known: Vec<String> = KNOWN.iter().map(|kind| format!("*.{kind}")).collect();
    let known = HSTRING::from(known.join(";"));
    let kinds = [
        COMDLG_FILTERSPEC {
            pszName: w!("Записи"),
            pszSpec: PCWSTR(known.as_ptr()),
        },
        COMDLG_FILTERSPEC {
            pszName: w!("Все файлы"),
            pszSpec: w!("*.*"),
        },
    ];
    // SAFETY: COM поднят в этом потоке для окон; строки и список видов живы до конца вызовов;
    // окно-владелец могло закрыться, тогда Windows откажет, и ответ будет пустым.
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
        let was = dialog.GetOptions()?;
        dialog.SetOptions(was | FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM)?;
        dialog.SetTitle(w!("Выберите записи"))?;
        dialog.SetOkButtonLabel(w!("Добавить"))?;
        dialog.SetFileTypes(&kinds)?;
        if let Some(home) = std::env::var_os("USERPROFILE") {
            let home = wide(&PathBuf::from(home).join("Downloads"));
            // Впервые откроется в «Загрузках», дальше Windows сама помнит последнюю папку.
            if let Ok(home) = SHCreateItemFromParsingName::<_, _, IShellItem>(&home, None) {
                let _ = dialog.SetDefaultFolder(&home);
            }
        }
        dialog.Show(Some(owner))?;
        let chosen = dialog.GetResults()?;
        let count = chosen.GetCount()?;
        Ok((0..count)
            .filter_map(|n| chosen.GetItemAt(n).ok())
            .filter_map(|item| item.GetDisplayName(SIGDN_FILESYSPATH).ok())
            .map(|raw| PathBuf::from(owned(raw)))
            .collect())
    }
}
