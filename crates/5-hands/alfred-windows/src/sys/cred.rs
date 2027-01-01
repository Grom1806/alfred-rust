//! Общие записи Диспетчера учётных данных Windows: прочитать, положить, убрать.

use ::windows::Win32::Foundation::{E_INVALIDARG, ERROR_NOT_FOUND};
use ::windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};
use ::windows::core::{PCWSTR, PWSTR};

/// Почему с записью не вышло.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CredFail {
    /// Любая ошибка системы, кроме «нет такой записи»; число — код HRESULT.
    Os(i32),
}

/// Прочитанная запись: имя пользователя и сырые байты пароля. Байты принадлежат вызывающему,
/// он обязан затереть их после разбора.
pub(crate) struct CredRecord {
    pub(crate) user: String,
    pub(crate) blob: Vec<u8>,
}

/// Запись, выданная системой; освобождается через `CredFree` ровно один раз.
struct CredGuard(*mut CREDENTIALW);

impl Drop for CredGuard {
    fn drop(&mut self) {
        // SAFETY: указатель выдан `CredReadW` успешно и не null; до `CredFree` блок жив.
        // Перед освобождением затираем байты пароля в памяти системы: блок наш до `CredFree`.
        unsafe {
            let c = &*self.0;
            if !c.CredentialBlob.is_null() {
                let len = c.CredentialBlobSize as usize;
                core::slice::from_raw_parts_mut(c.CredentialBlob, len).fill(0);
            }
            CredFree(self.0.cast_const().cast());
        }
    }
}

/// Длина строки с нулём на конце.
///
/// # Safety
/// `p` либо null, либо указывает на строку UTF-16 с нулём на конце.
unsafe fn wide_to_string(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    // SAFETY: по условию функции строка кончается нулём, читаем не дальше него.
    while unsafe { *p.add(len) } != 0 {
        len += 1;
    }
    // SAFETY: `len` элементов от `p` только что прочитаны.
    String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(p, len) })
}

/// Строка UTF-16 с нулём на конце.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// Положить общую запись; прежняя с тем же именем цели заменяется. Живёт только на этом ПК.
pub(crate) fn write_generic(target: &str, user: &str, blob: &mut [u8]) -> Result<(), CredFail> {
    let (mut target, mut user) = (wide(target), wide(user));
    let record = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_mut_ptr()),
        CredentialBlobSize: u32::try_from(blob.len()).map_err(|_| CredFail::Os(E_INVALIDARG.0))?,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: PWSTR(user.as_mut_ptr()),
        ..CREDENTIALW::default()
    };
    // SAFETY: обе строки нулём-терминированы, в блоке ровно `CredentialBlobSize` байт, всё это
    // живёт до конца вызова; система снимает с записи свою копию.
    unsafe { CredWriteW(&raw const record, 0) }.map_err(|e| CredFail::Os(e.code().0))
}

/// Убрать общую запись. Её и не было: тоже хорошо.
pub(crate) fn delete_generic(target: &str) -> Result<(), CredFail> {
    let target = wide(target);
    // SAFETY: строка нулём-терминирована и живёт весь вызов.
    match unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None) } {
        Err(e) if e.code() != ERROR_NOT_FOUND.to_hresult() => Err(CredFail::Os(e.code().0)),
        _ => Ok(()),
    }
}

/// Прочитать общую запись по имени цели. `Ok(None)`: такой записи нет.
pub(crate) fn read_generic(target: &str) -> Result<Option<CredRecord>, CredFail> {
    let wide = wide(target);
    let mut out: *mut CREDENTIALW = core::ptr::null_mut();
    // SAFETY: `wide` нулём-терминирован и живёт весь вызов; `out` — допустимое место для указателя.
    let res = unsafe { CredReadW(PCWSTR(wide.as_ptr()), CRED_TYPE_GENERIC, None, &raw mut out) };
    if let Err(e) = res {
        return if e.code() == ERROR_NOT_FOUND.to_hresult() {
            Ok(None)
        } else {
            Err(CredFail::Os(e.code().0))
        };
    }
    if out.is_null() {
        return Ok(None);
    }
    let guard = CredGuard(out);
    // SAFETY: запись жива до конца `guard`; строка имени пользователя нуль-терминирована,
    // блок пароля имеет ровно `CredentialBlobSize` байт.
    let (user, blob) = unsafe {
        let c = &*guard.0;
        let blob = if c.CredentialBlob.is_null() {
            Vec::new()
        } else {
            core::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec()
        };
        (wide_to_string(c.UserName.0), blob)
    };
    Ok(Some(CredRecord { user, blob }))
}
