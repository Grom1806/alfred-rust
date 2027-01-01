//! Все окна разом и снимок экрана средствами самой Windows.
//!
//! Окна сворачивает и возвращает оболочка (`IShellDispatch`), как по кнопке у часов: чужие окна
//! по одному мы не трогаем. Снимок делает Windows по своему сочетанию и сама кладёт файл в папку
//! хозяина; Альфред картинку не читает и никуда не отправляет.

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use ::windows::Win32::Foundation::HWND;
use ::windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance,
    CoInitializeEx, CoTaskMemFree, CoUninitialize, IServiceProvider,
};
use ::windows::Win32::System::Ole::IOleWindow;
use ::windows::Win32::System::Variant::VARIANT;
use ::windows::Win32::UI::Input::KeyboardAndMouse::{VK_LWIN, VK_SNAPSHOT};
use ::windows::Win32::UI::Shell::{
    FOLDERID_Screenshots, IShellBrowser, IShellDispatch, IShellFolderViewDual, IShellWindows,
    IWebBrowser2, KF_FLAG_DEFAULT, PathCreateFromUrlW, SHGetKnownFolderPath, SID_STopLevelBrowser,
    Shell, ShellWindows,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetForegroundWindow, IsIconic, IsWindowVisible,
};
use ::windows::core::{HSTRING, Interface as _, PWSTR, w};

/// Сколько ждать, пока оболочка свернёт окна.
const DESK_WAIT: Duration = Duration::from_millis(1500);
/// Сколько ждать файл снимка: Windows пишет его после затемнения экрана.
const SHOT_WAIT: Duration = Duration::from_secs(4);
/// Сколько ждать ответа Проводника: зависшее окно не должно держать Альфреда.
const EXPLORER_WAIT: Duration = Duration::from_secs(2);
/// Больше выделенного не перечисляется: каждый файл это вопрос Проводнику.
const MAX_SELECTED: i32 = 400;
const STEP: Duration = Duration::from_millis(40);

/// Повторять проверку до срока.
fn until(limit: Duration, mut ready: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + limit;
    loop {
        if ready() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(STEP);
    }
}

/// Окно Проводника, его папка и сама вкладка.
type Open = (HWND, PathBuf, IWebBrowser2);

/// Поговорить с оболочкой в своём потоке: ей нужен однопоточный COM, а у потока хода он другой.
fn with_shell(
    act: impl FnOnce(&IShellDispatch) -> ::windows::core::Result<()> + Send + 'static,
) -> bool {
    std::thread::spawn(move || {
        // SAFETY: поток новый, COM в нём поднимается один раз и до конца потока.
        if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_err() {
            return false;
        }
        // SAFETY: COM поднят; класс и интерфейс из описания Windows, внешнего агрегата нет.
        let shell: ::windows::core::Result<IShellDispatch> = unsafe {
            CoCreateInstance(
                &Shell,
                None::<&::windows::core::IUnknown>,
                CLSCTX_INPROC_SERVER,
            )
        };
        let done = shell.and_then(|s| act(&s)).is_ok();
        // SAFETY: парный к успешному CoInitializeEx; объект оболочки уже отпущен.
        unsafe { CoUninitialize() };
        done
    })
    .join()
    .unwrap_or(false)
}

/// Впереди рабочий стол или панель задач: окна программ убраны.
fn desk_in_front() -> bool {
    super::windows::foreground_root()
        .and_then(|w| super::windows::window_class(w.handle))
        .is_some_and(|class| alfred_desktop::is_shell_surface(&class))
}

pub(super) fn minimize_all() -> bool {
    // SAFETY: живой объект оболочки, вызов без аргументов.
    with_shell(|s| unsafe { s.MinimizeAll() }) && until(DESK_WAIT, desk_in_front)
}

pub(super) fn restore_all() -> bool {
    // SAFETY: живой объект оболочки, вызов без аргументов.
    with_shell(|s| unsafe { s.UndoMinimizeALL() }) && until(DESK_WAIT, || !desk_in_front())
}

/// Папка «Снимки экрана»; хозяин мог её перенести, поэтому спрашиваем у Windows.
fn shots_folder() -> Option<PathBuf> {
    // SAFETY: номер папки постоянный; строку выделяет система, ниже она освобождается один раз.
    let raw = unsafe { SHGetKnownFolderPath(&FOLDERID_Screenshots, KF_FLAG_DEFAULT, None) }.ok()?;
    // SAFETY: система вернула строку с нулём на конце.
    let path = unsafe { raw.to_string() }.ok().map(PathBuf::from);
    // SAFETY: память от SHGetKnownFolderPath освобождает вызывающий.
    unsafe { CoTaskMemFree(Some(raw.as_ptr().cast())) };
    path
}

/// Появился ли в папке файл новее метки. Имена и содержимое не читаются.
fn new_file(folder: &std::path::Path, since: SystemTime) -> bool {
    std::fs::read_dir(folder).is_ok_and(|files| {
        files.flatten().any(|f| {
            f.metadata()
                .and_then(|m| m.created())
                .is_ok_and(|made| made >= since)
        })
    })
}

pub(super) fn screenshot() -> bool {
    // Папки до первого снимка может не быть: тогда её создаст сама Windows, путь известен заранее.
    let folder = shots_folder();
    let since = SystemTime::now();
    if super::windows::send_keys(&[VK_LWIN.0], VK_SNAPSHOT.0).is_err() {
        return false;
    }
    let landed = || {
        folder
            .clone()
            .or_else(shots_folder)
            .is_some_and(|f| new_file(&f, since))
    };
    until(SHOT_WAIT, landed)
}

/// Путь из адреса `file:///…`; у «Этого компьютера» и поиска папки на диске нет.
fn folder_of(url: &str) -> Option<PathBuf> {
    if !url.starts_with("file:") {
        return None;
    }
    let mut buf = [0u16; 2084];
    let mut len = u32::try_from(buf.len()).ok()?;
    // SAFETY: строка с нулём на конце живёт до конца вызова; буфер и его длина свои.
    unsafe {
        PathCreateFromUrlW(
            &HSTRING::from(url),
            PWSTR(buf.as_mut_ptr()),
            &raw mut len,
            0,
        )
    }
    .ok()?;
    let path = buf.get(..usize::try_from(len).ok()?)?;
    Some(PathBuf::from(String::from_utf16(path).ok()?))
}

/// Показывает ли окно именно эту вкладку: у Windows 11 вкладки одного окна идут отдельно, а
/// видимая лежит первой среди его детей. Без вкладок (Windows 10) окно одно.
fn tab_is_shown(window: HWND, tab: &IWebBrowser2) -> bool {
    // SAFETY: описатель окна только что дан Проводником; пропавшее окно даёт ошибку.
    let Ok(shown) = (unsafe { FindWindowExW(Some(window), None, w!("ShellTabWindowClass"), None) })
    else {
        return true;
    };
    let own = || -> ::windows::core::Result<HWND> {
        let services: IServiceProvider = tab.cast()?;
        // SAFETY: живые объекты Проводника, номер службы из описания Windows.
        unsafe {
            let browser: IShellBrowser = services.QueryService(&SID_STopLevelBrowser)?;
            browser.cast::<IOleWindow>()?.GetWindow()
        }
    };
    own().is_ok_and(|h| h == shown)
}

/// Окна Проводника с их папками. Зовётся в потоке с поднятым COM.
fn explorer_windows() -> ::windows::core::Result<Vec<Open>> {
    // SAFETY: COM поднят; класс и интерфейс из описания Windows.
    let all: IShellWindows = unsafe {
        CoCreateInstance(
            &ShellWindows,
            None::<&::windows::core::IUnknown>,
            CLSCTX_LOCAL_SERVER,
        )
    }?;
    let mut out = Vec::new();
    // SAFETY: живой объект списка окон.
    for i in 0..unsafe { all.Count() }? {
        // SAFETY: номер в пределах списка; закрытое тем временем окно даёт ошибку.
        let Ok(tab) =
            (unsafe { all.Item(&VARIANT::from(i)) }).and_then(|d| d.cast::<IWebBrowser2>())
        else {
            continue;
        };
        // SAFETY: живой объект окна, оба вызова только читают.
        let (Ok(raw), Ok(url)) = (unsafe { (tab.HWND(), tab.LocationURL()) }) else {
            continue;
        };
        let window = HWND(raw.0 as *mut core::ffi::c_void);
        // SAFETY: описатель окна; у пропавшего окна оба ответа отрицательны.
        let seen = unsafe { IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool() };
        if seen
            && let Some(folder) = folder_of(&String::from_utf16_lossy(&url))
            && tab_is_shown(window, &tab)
        {
            out.push((window, folder, tab));
        }
    }
    Ok(out)
}

/// Окно Проводника впереди всех.
fn explorer_leads() -> bool {
    super::windows::foreground_root()
        .and_then(|w| super::windows::window_class(w.handle))
        .is_some_and(|class| class.eq_ignore_ascii_case("CabinetWClass"))
}

/// Что выделено в этой вкладке. Больше `MAX_SELECTED` не перечисляется.
fn selected(tab: &IWebBrowser2) -> ::windows::core::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    // SAFETY: живые объекты Проводника, вызовы только читают; закрытая вкладка даёт ошибку.
    unsafe {
        let view: IShellFolderViewDual = tab.Document()?.cast()?;
        let items = view.SelectedItems()?;
        for i in 0..items.Count()?.min(MAX_SELECTED) {
            let path = items.Item(&VARIANT::from(i))?.Path()?;
            out.push(PathBuf::from(String::from_utf16_lossy(&path)));
        }
    }
    // У «Этого компьютера» и прочих не-файлов пути нет.
    out.retain(|p| p.is_absolute());
    Ok(out)
}

pub(crate) fn explorer_selected() -> Vec<PathBuf> {
    if !explorer_leads() {
        return Vec::new();
    }
    ask_explorer(|open, front| {
        let found = open.into_iter().find(|(w, ..)| *w == front);
        found
            .and_then(|(.., tab)| selected(&tab).ok())
            .unwrap_or_default()
    })
}

/// Папка окна Проводника, которое впереди всех; впереди другое - пусто.
pub(crate) fn explorer_front() -> Option<PathBuf> {
    // Впереди не Проводник: оболочку не спрашиваем и не ждём.
    if !explorer_leads() {
        return None;
    }
    ask_explorer(|open, front| {
        let found = open.into_iter().find(|(w, ..)| *w == front);
        found.map(|(_, folder, _)| folder).into_iter().collect()
    })
    .pop()
}

pub(crate) fn explorer_folders() -> Vec<PathBuf> {
    ask_explorer(
        |open, front| match open.iter().find(|(w, ..)| *w == front) {
            Some((_, folder, _)) => vec![folder.clone()],
            None => open.into_iter().map(|(_, folder, _)| folder).collect(),
        },
    )
}

/// Выбрать из окон Проводника (второе - какое окно впереди) нужные папки.
fn ask_explorer(pick: fn(Vec<Open>, HWND) -> Vec<PathBuf>) -> Vec<PathBuf> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // SAFETY: поток новый, COM в нём поднимается один раз и до конца потока.
        if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_err() {
            return;
        }
        let open = explorer_windows().unwrap_or_default();
        // SAFETY: вызов без аргументов.
        let front = unsafe { GetForegroundWindow() };
        let mut folders = pick(open, front);
        // SAFETY: парный к успешному CoInitializeEx; объекты Проводника отпустил `pick`.
        unsafe { CoUninitialize() };
        folders.sort();
        folders.dedup();
        // Не дождались: ответ уже никому не нужен.
        let _ = tx.send(folders);
    });
    rx.recv_timeout(EXPLORER_WAIT).unwrap_or_default()
}
