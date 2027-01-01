//! Вызовы Windows. Единственное место этого крейта с `unsafe`.
#![allow(unsafe_code)]

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, HWND, LPARAM, LocalFree, WAIT_OBJECT_0,
    WPARAM,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::Cryptography::ProcessPrng;
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_ELEVATION,
    TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TOKEN_USER, TokenElevation, TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    GetNamedPipeServerProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    PIPE_WAIT,
};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcess, OpenProcessToken,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, SEE_MASK_NOCLOSEPROCESS,
    SHELLEXECUTEINFOW, SHGetKnownFolderPath, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowThreadProcessId, IsHungAppWindow, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK,
    MB_SETFOREGROUND, MessageBoxW, PostMessageW, SW_HIDE, WM_CLOSE,
};
use windows::core::{GUID, PCWSTR, PWSTR};

use crate::judge::{Facts, Ops};

/// Сколько ждать, что остановленной программы не стало.
const STOP_MS: u32 = 5000;

/// Дескриптор, который закроется сам.
pub(super) struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: дескриптор получен от Windows и принадлежит только этому значению.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

// --- папки и пользователь ---------------------------------------------------------------------------

fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: `id` живёт весь вызов; память ответа освобождается ниже, и при пустом ответе тоже.
    unsafe {
        let path: PWSTR = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let told = OsString::from_wide(path.as_wide());
        CoTaskMemFree(Some(path.as_ptr().cast()));
        Some(PathBuf::from(told))
    }
}

/// Program Files. Не из переменных окружения: их правит любая программа пользователя.
pub(super) fn program_files() -> Option<PathBuf> {
    known_folder(&FOLDERID_ProgramFiles)
}

/// `%LOCALAPPDATA%` этого пользователя.
pub(super) fn local_data() -> Option<PathBuf> {
    known_folder(&FOLDERID_LocalAppData)
}

/// System32.
pub(super) fn system_dir() -> Option<PathBuf> {
    let mut buf = [0_u16; 260];
    // SAFETY: буфер на стеке, его длину обёртка передаёт сама.
    let len = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    Some(PathBuf::from(OsString::from_wide(
        buf.get(..len).filter(|p| !p.is_empty())?,
    )))
}

fn open(
    pid: u32,
    rights: windows::Win32::System::Threading::PROCESS_ACCESS_RIGHTS,
) -> Option<Owned> {
    // SAFETY: любой номер процесса безопасен, результат закрывается сам.
    unsafe { OpenProcess(rights, false, pid) }.ok().map(Owned)
}

fn token_of(process: HANDLE) -> Option<Owned> {
    let mut token = HANDLE::default();
    // SAFETY: `process` жив, `token` на стеке.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut token) }.ok()?;
    Some(Owned(token))
}

/// Место под сведения о токене. `u64` держит выравнивание структур Windows.
type TokenBuf = [u64; 32];

/// Записать сведения о токене в `buf`. Буфер принадлежит вызывающему и не копируется: внутри могут
/// лежать указатели на него же.
fn token_info(token: &Owned, class: TOKEN_INFORMATION_CLASS, buf: &mut TokenBuf) -> Option<()> {
    let size = u32::try_from(size_of::<TokenBuf>()).ok()?;
    let mut got = 0_u32;
    // SAFETY: буфер живёт весь вызов, `size` это его размер в байтах.
    unsafe {
        GetTokenInformation(
            token.0,
            class,
            Some(buf.as_mut_ptr().cast()),
            size,
            &raw mut got,
        )
    }
    .ok()
}

fn sid_of(process: HANDLE) -> Option<String> {
    let mut buf: TokenBuf = [0; 32];
    token_info(&token_of(process)?, TokenUser, &mut buf)?;
    // SAFETY: Windows записала сюда `TOKEN_USER`; её указатель смотрит в этот же буфер, а он живёт
    // на месте до конца функции. Строку выделила она же, она освобождается один раз.
    unsafe {
        let user = &*buf.as_ptr().cast::<TOKEN_USER>();
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &raw mut text).ok()?;
        let told = String::from_utf16_lossy(text.as_wide());
        LocalFree(Some(HLOCAL(text.as_ptr().cast())));
        Some(told)
    }
}

fn elevated(process: HANDLE) -> Option<bool> {
    let mut buf: TokenBuf = [0; 32];
    token_info(&token_of(process)?, TokenElevation, &mut buf)?;
    // SAFETY: Windows записала сюда `TOKEN_ELEVATION`, буфер больше и выровнен.
    Some(unsafe { &*buf.as_ptr().cast::<TOKEN_ELEVATION>() }.TokenIsElevated != 0)
}

fn me() -> HANDLE {
    // SAFETY: псевдодескриптор своего процесса, закрывать его не нужно.
    unsafe { GetCurrentProcess() }
}

/// SID пользователя, от чьего имени идёт эта программа.
pub(super) fn my_sid() -> Option<String> {
    sid_of(me())
}

/// Есть ли у этой программы права администратора.
pub(super) fn am_elevated() -> bool {
    elevated(me()).unwrap_or(false)
}

fn image_of(process: &Owned) -> Option<String> {
    let mut buf = vec![0_u16; 32_768];
    let mut len = 32_767_u32;
    // SAFETY: буфер длиннее `len`, дескриптор жив.
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &raw mut len,
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(buf.get(..len as usize)?))
}

/// Полный путь файла процесса.
pub(super) fn exe_of(pid: u32) -> Option<String> {
    image_of(&open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?)
}

// --- окна -------------------------------------------------------------------------------------------

/// Настоящая Windows для [`crate::judge::Judge`].
pub(super) struct Windows;

fn hwnd(handle: u64) -> Option<HWND> {
    Some(HWND(std::ptr::with_exposed_provenance_mut(
        usize::try_from(handle).ok()?,
    )))
}

fn pid_of(handle: u64) -> Option<u32> {
    let mut pid = 0_u32;
    // SAFETY: любой номер окна безопасен, `pid` на стеке.
    unsafe { GetWindowThreadProcessId(hwnd(handle)?, Some(&raw mut pid)) };
    (pid != 0).then_some(pid)
}

impl Ops for Windows {
    type Program = (u32, Owned);

    fn program_of(&self, handle: u64) -> Option<(Self::Program, Facts)> {
        let pid = pid_of(handle)?;
        let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE)?;
        // Процесс открыт, теперь его номер никому не отдадут. Окно всё ещё его?
        if pid_of(handle) != Some(pid) {
            return None;
        }
        let facts = Facts {
            pid,
            exe: image_of(&process)?,
            same_user: sid_of(process.0).is_some_and(|sid| Some(sid) == my_sid()),
            elevated: elevated(process.0).unwrap_or(false),
        };
        Some(((pid, process), facts))
    }

    fn ask_close(&self, handle: u64) -> bool {
        // SAFETY: `PostMessageW` безопасна для любого окна и не ждёт ответа.
        hwnd(handle).is_some_and(|h| {
            unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok()
        })
    }

    fn hung(&self, handle: u64) -> bool {
        // SAFETY: только чтение, окно годится любое.
        hwnd(handle).is_some_and(|h| unsafe { IsHungAppWindow(h) }.as_bool())
    }

    fn stop(&self, (pid, held): &Self::Program) -> bool {
        // Пока держим `held`, под этим номером может быть только проверенная программа.
        let Some(process) = open(*pid, PROCESS_TERMINATE) else {
            return false;
        };
        // SAFETY: оба дескриптора живы, права получены при открытии.
        unsafe {
            TerminateProcess(process.0, 1).is_ok()
                && WaitForSingleObject(held.0, STOP_MS) == WAIT_OBJECT_0
        }
    }

    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&self, time: Duration) {
        std::thread::sleep(time);
    }
}

// --- канал ------------------------------------------------------------------------------------------

/// Чтение и запись без права заводить свой экземпляр канала (`FILE_CREATE_PIPE_INSTANCE`, 0x4):
/// иначе программа без прав администратора ответила бы вместо помощника.
pub(super) const PIPE_RIGHTS: u32 = 0x0012_019B;

/// Серверный конец канала. Экземпляр один на всё время, имя не освобождается ни на миг.
pub(super) struct Pipe {
    handle: Owned,
    event: Owned,
}

impl Pipe {
    /// Создать канал. `None`: имя уже занято или Windows не дала.
    ///
    /// Подключается только пользователь `sid` и только с этого компьютера. Метка «средний уровень»
    /// нужна, чтобы обычный Альфред мог писать помощнику; программам из песочниц нельзя.
    pub(super) fn new(name: &str, sid: &str) -> Option<Self> {
        let sddl = wide(format!(
            "D:P(A;;GA;;;BA)(A;;{PIPE_RIGHTS:#x};;;{sid})S:(ML;;NW;;;ME)"
        ));
        let name = wide(name);
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: строки кончаются нулём и живут весь вызов; описатель освобождается один раз.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl.as_ptr()),
                SDDL_REVISION_1,
                &raw mut descriptor,
                None,
            )
            .ok()?;
            let security = SECURITY_ATTRIBUTES {
                nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).ok()?,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: false.into(),
            };
            let handle = CreateNamedPipeW(
                PCWSTR(name.as_ptr()),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                1024,
                1024,
                0,
                Some(&raw const security),
            );
            LocalFree(Some(HLOCAL(descriptor.0)));
            if handle.is_invalid() {
                return None;
            }
            let handle = Owned(handle);
            let event = Owned(CreateEventW(None, true, false, None).ok()?);
            Some(Self { handle, event })
        }
    }

    /// Дождаться клиента.
    pub(super) fn accept(&self) -> bool {
        self.run(INFINITE, |pipe, wait| {
            // SAFETY: `wait` живёт до конца операции: её дожидается `run`.
            match unsafe { ConnectNamedPipe(pipe, Some(wait)) } {
                Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => Start::Done,
                other => Start::from(other),
            }
        })
        .is_some()
    }

    /// Прочитать не больше, чем влезет в `buf`. `None`: молчит дольше срока или ушёл.
    pub(super) fn read(&self, buf: &mut [u8], ms: u32) -> Option<usize> {
        let got = self.run(ms, |pipe, wait| {
            // SAFETY: `buf` и `wait` живут до конца операции: её дожидается `run`.
            Start::from(unsafe { ReadFile(pipe, Some(buf), None, Some(wait)) })
        })?;
        Some(got as usize)
    }

    /// Записать всё за срок.
    pub(super) fn write(&self, bytes: &[u8], ms: u32) -> bool {
        self.run(ms, |pipe, wait| {
            // SAFETY: `bytes` и `wait` живут до конца операции: её дожидается `run`.
            Start::from(unsafe { WriteFile(pipe, Some(bytes), None, Some(wait)) })
        })
        .is_some_and(|sent| sent as usize == bytes.len())
    }

    /// Номер процесса клиента.
    pub(super) fn client(&self) -> Option<u32> {
        let mut pid = 0_u32;
        // SAFETY: канал жив, `pid` на стеке.
        unsafe { GetNamedPipeClientProcessId(self.handle.0, &raw mut pid) }.ok()?;
        (pid != 0).then_some(pid)
    }

    /// Положить трубку. Канал остаётся и ждёт следующего.
    pub(super) fn hang_up(&self) {
        // SAFETY: канал жив.
        let _ = unsafe { DisconnectNamedPipe(self.handle.0) };
    }

    /// Начать операцию и дождаться её не дольше `ms`; не успела, отменить и дождаться отмены.
    /// Возвращается всегда после конца операции, поэтому её буферы могут жить у вызывающего.
    fn run(&self, ms: u32, start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> Start) -> Option<u32> {
        let mut wait = OVERLAPPED {
            hEvent: self.event.0,
            ..OVERLAPPED::default()
        };
        let wait = &raw mut wait;
        match start(self.handle.0, wait) {
            Start::Done => return Some(0),
            Start::Failed => return None,
            Start::Going => {}
        }
        let mut count = 0_u32;
        // SAFETY: канал, событие и `wait` живы; после отмены ждём, пока Windows отпустит `wait`.
        unsafe {
            if WaitForSingleObject(self.event.0, ms) != WAIT_OBJECT_0 {
                let _ = CancelIoEx(self.handle.0, Some(wait));
            }
            GetOverlappedResult(self.handle.0, wait, &raw mut count, true).ok()?;
        }
        Some(count)
    }
}

/// Как началась операция канала.
enum Start {
    /// Ждать не нужно и считать нечего.
    Done,
    /// Идёт или уже кончилась: счёт у Windows.
    Going,
    Failed,
}

impl From<windows::core::Result<()>> for Start {
    fn from(started: windows::core::Result<()>) -> Self {
        use windows::Win32::Foundation::ERROR_IO_PENDING;
        match started {
            Ok(()) => Self::Going,
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => Self::Going,
            Err(_) => Self::Failed,
        }
    }
}

/// Файл программы, которая держит другой конец канала `file`.
pub(super) fn server_exe(file: &std::fs::File) -> Option<String> {
    use std::os::windows::io::AsRawHandle;
    let mut pid = 0_u32;
    // SAFETY: `file` жив весь вызов, `pid` на стеке.
    unsafe { GetNamedPipeServerProcessId(HANDLE(file.as_raw_handle()), &raw mut pid) }.ok()?;
    exe_of(pid)
}

/// Одноразовое слово: 128 случайных бит.
pub(super) fn nonce() -> Option<String> {
    use std::fmt::Write;
    let mut bytes = [0_u8; 16];
    // SAFETY: буфер на стеке, длину обёртка берёт у него.
    if !unsafe { ProcessPrng(&mut bytes) }.as_bool() {
        return None;
    }
    Some(bytes.iter().fold(String::new(), |mut text, b| {
        let _ = write!(text, "{b:02x}");
        text
    }))
}

// --- установка --------------------------------------------------------------------------------------

/// Запустить `exe` с правами администратора (окно Windows «Разрешить?») и дождаться кода.
/// `None`: хозяин отказал или не запустилось.
pub(super) fn run_as_admin(exe: &Path, args: &str) -> Option<u32> {
    let (verb, file, args) = (wide("runas"), wide(exe), wide(args));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>()).ok()?,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..SHELLEXECUTEINFOW::default()
    };
    let mut code = 0_u32;
    // SAFETY: строки кончаются нулём и живут весь вызов; дескриптор процесса закрывается сам.
    unsafe {
        ShellExecuteExW(&raw mut info).ok()?;
        if info.hProcess.is_invalid() {
            return None;
        }
        let process = Owned(info.hProcess);
        WaitForSingleObject(process.0, INFINITE);
        GetExitCodeProcess(process.0, &raw mut code).ok()?;
    }
    Some(code)
}

/// Окошко с одной кнопкой.
pub(super) fn tell(text: &str, good: bool) {
    let (text, title) = (wide(text), wide("Альфред"));
    let icon = if good {
        MB_ICONINFORMATION
    } else {
        MB_ICONWARNING
    };
    // SAFETY: строки кончаются нулём и живут, пока окно открыто.
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_SETFOREGROUND | icon,
        );
    }
}
