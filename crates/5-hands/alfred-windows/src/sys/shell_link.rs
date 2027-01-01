//! Оболочка Windows для индекса программ: цель ярлыка `.lnk`, перечисление `shell:AppsFolder`
//! (программы из Магазина) и запуск ярлыка или приложения по AUMID.
//!
//! Подключается из `app_index.rs` через `#[path]`; единственный `unsafe` этого файла — вызовы
//! COM/Shell с пояснением у каждого блока, COM-поток закрывается RAII-стражем.
//!
//! Запуск приложения из Магазина: `ShellExecuteExW("shell:AppsFolder\<AUMID>")`. Это проще и
//! надёжнее `IApplicationActivationManager` (не нужен свой COM-интерфейс и разбор ошибок
//! активации), а оболочка сама выбирает верный способ. Цена: процесс принадлежит `explorer`
//! или хосту приложения, поэтому номер процесса не возвращается (0).

#![allow(unsafe_code)]

use ::windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, HANDLE, RPC_E_CHANGED_MODE};
use ::windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW;
use ::windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
};
use ::windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, FOLDERID_Desktop, FOLDERID_Startup, IEnumShellItems,
    IShellItem, IShellLinkW, KF_FLAG_DEFAULT, SEE_MASK_NOCLOSEPROCESS, SHCreateItemFromParsingName,
    SHELLEXECUTEINFOW, SHGetKnownFolderItem, SHGetKnownFolderPath, SIGDN_NORMALDISPLAY,
    SIGDN_PARENTRELATIVEPARSING, ShellExecuteExW, ShellLink,
};
use ::windows::Win32::UI::WindowsAndMessaging::{SW_SHOWMINNOACTIVE, SW_SHOWNORMAL};
use ::windows::core::{PCWSTR, PWSTR};
use std::path::Path;

use super::Target;
use super::scan::started_exe;
use super::side::side_link;

/// Предел длины пути/команды, которую берёмся запускать (с запасом над 32 767 не нужен).
const LONG_PATH: usize = 32_768;

/// COM в текущем потоке: `CoUninitialize` ровно один раз, если инициализация удалась.
struct ComGuard(bool);

impl ComGuard {
    fn init() -> Self {
        // SAFETY: обычная инициализация COM потока; парный `CoUninitialize` — в `Drop`.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        // Поток уже в другой модели (`RPC_E_CHANGED_MODE`): COM пригоден, но выгружать нельзя.
        Self(hr.is_ok() && hr != RPC_E_CHANGED_MODE)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: парный к успешному `CoInitializeEx` в этом же потоке.
            unsafe { CoUninitialize() };
        }
    }
}

/// Нуль-терминированная UTF-16 строка; `None`, если пусто или длиннее предела.
fn wide(text: &str) -> Option<Vec<u16>> {
    let mut v: Vec<u16> = text.encode_utf16().collect();
    if v.is_empty() || v.len() >= LONG_PATH || v.contains(&0) {
        return None;
    }
    v.push(0);
    Some(v)
}

/// Строка от системы в `String` и освобождение её памяти.
fn take_pwstr(p: PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: `p` выдан оболочкой (`GetDisplayName`), нуль-терминирован; освобождается ровно
    // один раз через `CoTaskMemFree` после копирования.
    let s = unsafe { p.to_string() }.ok();
    // SAFETY: память выделена `CoTaskMemAlloc` оболочкой, `p` больше не используется.
    unsafe { CoTaskMemFree(Some(p.0.cast_const().cast())) };
    s
}

/// Один сеанс разбора ярлыков: COM поднят один раз на все файлы.
pub(crate) struct LinkReader {
    link: IShellLinkW,
    file: IPersistFile,
    _com: ComGuard,
}

impl LinkReader {
    /// Поднять COM и объект ярлыка; `None`, если оболочка недоступна.
    pub(crate) fn new() -> Option<Self> {
        let com = ComGuard::init();
        // SAFETY: COM в потоке инициализирован; CLSID — константа оболочки, агрегата нет,
        // тип результата совпадает с запрошенным интерфейсом.
        let link: IShellLinkW =
            unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
        let file: IPersistFile = ::windows::core::Interface::cast(&link).ok()?;
        Some(Self {
            link,
            file,
            _com: com,
        })
    }

    /// Цель ярлыка: имя exe строчными (нет, если цель не программа) и другие имена программы.
    pub(crate) fn target(&self, path: &str) -> Target {
        let mut also: Vec<Box<str>> = Vec::new();
        // Служебные ярлыки Windows лежат под английскими именами, а видит их хозяин по-русски.
        also.extend(shown_name(path).map(String::into_boxed_str));
        let mut out = Target {
            also,
            ..Target::default()
        };
        let Some(full) = self.target_path(path) else {
            return out;
        };
        let args = self.arguments().unwrap_or_default();
        out.side = side_link(&full, &args);
        let file = full.rsplit(['\\', '/']).next().unwrap_or(&full);
        let lower = file.to_lowercase();
        let is_program = Path::new(&lower).extension().is_some_and(|x| x == "exe");
        if !is_program {
            return out;
        }
        // Обновлятор подписан своим именем, поэтому других имён у такой программы нет.
        if let Some(started) = started_exe(&args) {
            out.exe = Some(started.into_boxed_str());
            return out;
        }
        let about = crate::sys::file_description(&full).unwrap_or_default();
        out.also
            .extend(about.into_iter().map(String::into_boxed_str));
        out.exe = Some(lower.into_boxed_str());
        out
    }

    /// Аргументы ярлыка, загруженного последним [`Self::target_path`].
    fn arguments(&self) -> Option<String> {
        let mut buf = [0u16; 1024];
        // SAFETY: буфер жив на время вызова, его длину знает сама функция.
        unsafe { self.link.GetArguments(&mut buf) }.ok()?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16(&buf[..len]).ok()
    }

    /// Полный путь цели ярлыка.
    pub(crate) fn target_path(&self, path: &str) -> Option<String> {
        let p = wide(path)?;
        // SAFETY: `p` нуль-терминирована и живёт до конца вызова; объект ярлыка принадлежит нам.
        unsafe { self.file.Load(PCWSTR(p.as_ptr()), STGM_READ) }.ok()?;
        let mut buf = [0u16; 520];
        let mut data = WIN32_FIND_DATAW::default();
        // SAFETY: буфер и `data` живы на время вызова; ярлык загружен выше.
        unsafe { self.link.GetPath(&mut buf, &raw mut data, 0) }.ok()?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16(&buf[..len])
            .ok()
            .filter(|p| !p.is_empty())
    }
}

/// Имя файла, каким его показывает Проводник (с переводом Windows, без `.lnk`).
fn shown_name(path: &str) -> Option<String> {
    let p = wide(path)?;
    // SAFETY: `p` нуль-терминирована и живёт до конца вызова; COM поднят вызывающим.
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(PCWSTR(p.as_ptr()), None) }.ok()?;
    // SAFETY: `item` жив; строку возвращает оболочка, она копируется и освобождается.
    unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }
        .ok()
        .and_then(take_pwstr)
}

/// Где лежит ярлык Альфреда.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkPlace {
    /// Автозагрузка хозяина.
    Startup,
    /// Рабочий стол хозяина.
    Desktop,
}

/// Ярлык `name` у хозяина: поставить, обновить или убрать (`None`). Окно такой программы
/// открывается свёрнутым и не отнимает место у того, чем хозяин занят.
pub(crate) fn put_link(place: LinkPlace, name: &str, link: Option<(&Path, &str, &Path)>) -> bool {
    let _com = ComGuard::init();
    let id = match place {
        LinkPlace::Startup => FOLDERID_Startup,
        LinkPlace::Desktop => FOLDERID_Desktop,
    };
    // SAFETY: GUID живёт до конца вызова, токена нет; строку освобождает `take_pwstr`.
    let folder = unsafe { SHGetKnownFolderPath(&raw const id, KF_FLAG_DEFAULT, None) }
        .ok()
        .and_then(take_pwstr);
    let Some(file) = folder.map(|f| Path::new(&f).join(format!("{name}.lnk"))) else {
        return false;
    };
    let Some((exe, args, dir)) = link else {
        return match std::fs::remove_file(&file) {
            Ok(()) => true,
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        };
    };
    write_link(&file, exe, args, dir).is_some()
}

fn write_link(file: &Path, exe: &Path, args: &str, dir: &Path) -> Option<()> {
    let (exe, args) = (wide(exe.to_str()?)?, wide(args)?);
    let (dir, file) = (wide(dir.to_str()?)?, wide(file.to_str()?)?);
    // SAFETY: COM в потоке поднят вызывающим; CLSID — константа оболочки, агрегата нет.
    let link: IShellLinkW =
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
    // SAFETY: все строки нуль-терминированы и живут до конца вызовов, ярлык принадлежит нам.
    unsafe {
        link.SetPath(PCWSTR(exe.as_ptr())).ok()?;
        link.SetArguments(PCWSTR(args.as_ptr())).ok()?;
        link.SetWorkingDirectory(PCWSTR(dir.as_ptr())).ok()?;
        link.SetShowCmd(SW_SHOWMINNOACTIVE).ok()?;
    }
    let disk: IPersistFile = ::windows::core::Interface::cast(&link).ok()?;
    // SAFETY: путь нуль-терминирован и живёт до конца вызова.
    unsafe { disk.Save(PCWSTR(file.as_ptr()), true) }.ok()
}

/// Все элементы `shell:AppsFolder`: (отображаемое имя, AUMID). Пусто при любой ошибке.
pub(crate) fn apps_folder() -> Vec<(String, String)> {
    let _com = ComGuard::init();
    let mut out = Vec::new();
    // SAFETY: GUID — константа, токена нет; результат запрошен как `IShellItem`.
    let Ok(folder): Result<IShellItem, _> =
        (unsafe { SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) })
    else {
        return out;
    };
    // SAFETY: `folder` жив; обработчик перечисления запрошен как `IEnumShellItems`.
    let Ok(items): Result<IEnumShellItems, _> =
        (unsafe { folder.BindToHandler(None, &BHID_EnumItems) })
    else {
        return out;
    };
    loop {
        let mut slot: [Option<IShellItem>; 1] = [None];
        let mut got = 0u32;
        // SAFETY: `slot` и `got` живут на время вызова; запрашивается один элемент.
        let r = unsafe { items.Next(&mut slot, Some(&raw mut got)) };
        let (Ok(()), 1, Some(item)) = (r, got, slot[0].take()) else {
            break;
        };
        // SAFETY: `item` жив; строки возвращает оболочка, они забираются и освобождаются.
        let name = unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }
            .ok()
            .and_then(take_pwstr);
        // SAFETY: то же; для AppsFolder относительный разбор — это AUMID.
        let aumid = unsafe { item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING) }
            .ok()
            .and_then(take_pwstr);
        if let (Some(n), Some(a)) = (name, aumid) {
            out.push((n, a));
        }
    }
    out
}

/// Почему запуск не удался.
pub(crate) enum OpenFail {
    /// Файл или приложение не найдено.
    NotFound,
    /// Другая причина, коротко и без личных данных.
    Other(&'static str),
}

/// Открыть `target` оболочкой (`open`): путь к ярлыку или `shell:AppsFolder\<AUMID>`.
/// Возвращает номер процесса или 0, если оболочка передала запрос чужому процессу.
pub(crate) fn open(target: &str) -> Result<u32, OpenFail> {
    let _com = ComGuard::init();
    let file = wide(target).ok_or(OpenFail::Other("недопустимая цель запуска"))?;
    let verb = [b'o', b'p', b'e', b'n', 0].map(u16::from);
    let mut info = SHELLEXECUTEINFOW {
        // Размер структуры — десятки байт, в `u32` помещается.
        #[allow(clippy::cast_possible_truncation)]
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `info` заполнен по контракту, строки нуль-терминированы и живут до конца вызова.
    if let Err(e) = unsafe { ShellExecuteExW(&raw mut info) } {
        return Err(if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() {
            OpenFail::NotFound
        } else {
            OpenFail::Other("система отказала в запуске")
        });
    }
    if info.hProcess.is_invalid() {
        return Ok(0);
    }
    let h: HANDLE = info.hProcess;
    // SAFETY: дескриптор валиден (проверено выше) и принадлежит нам до `CloseHandle`.
    let pid = unsafe { ::windows::Win32::System::Threading::GetProcessId(h) };
    // SAFETY: закрываем ровно один раз; больше `h` не используется.
    let _ = unsafe { ::windows::Win32::Foundation::CloseHandle(h) };
    Ok(pid)
}
