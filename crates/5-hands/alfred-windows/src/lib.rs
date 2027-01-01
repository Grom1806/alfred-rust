//! Настоящий рабочий стол Windows для типажа [`alfred_desktop::Desktop`].
//!
//! Устройство:
//! - [`catalog`] — чистая таблица «имя exe ↔ [`alfred_domain::AppId`] ↔ команда запуска»,
//!   работает везде и проверяется тестами на любой ОС;
//! - `sys` — единственный модуль с `unsafe`: тонкие обёртки над Win32 с RAII-закрытием
//!   дескрипторов (только Windows);
//! - [`WindowsDesktop`] — сама реализация `Desktop` (только Windows).
//!
//! Руки внутри программ (`hands`, UI Automation) идут через отдельные рабочие потоки с
//! пределом времени, чтобы модальный диалог не вешал ход; COM и `unsafe` — в `sys/uia.rs`.
//!
//! Правило хозяина: фокус меняет только его просьба, «переключись на …» (`FocusApp`) или «открой …»
//! ([`Coming`]: окно, которое открыла сама Windows, иначе осталось бы позади).
//! Единственный вызов, который выводит окно вперёд, — `bring_to_front` в `sys/windows/foreground.rs`
//! (при отказе системы, по команде хозяина или в уроке, он шлёт одно пустое событие мыши);
//! `SendInput` набирает текст (`Desktop::type_text`: Unicode-клавиши в окно впереди, порциями
//! по 64 символа, без буфера обмена и без смены фокуса) и водит мышью по холсту Paint
//! (`sys/draw_io.rs`, только внутри найденного холста и с остановкой при вмешательстве хозяина).
//! Закрытие — мягкая просьба `WM_CLOSE` (`PostMessageW`), процессы
//! никогда не завершаются силой; сворачивание и разворачивание — `ShowWindowAsync`, без
//! ожидания зависшей программы. Программы запускаются обычным `ShellExecuteExW`.
//! Место и размер чужого окна меняет только `sys/monitors.rs`, просьбами `SetWindowPos` без
//! ожидания; если окно провожают ([`Escort`]), оно ждёт провожатого и потом едет плавно, каждое
//! из двух меньше секунды.
//!
//! Звук (`audio`, `resample`): микрофон 16 кГц и динамик через WASAPI, событийно, без опроса.
//!
//! На других ОС крейт собирается, но [`WindowsDesktop`] отдаёт [`DesktopError::Unavailable`].
//!
//! Любая установленная программа ([`apps`]): индекс даёт каждой имя [`alfred_domain::AppId`],
//! `WindowsDesktop` запускает её через [`app_index::launch`] и узнаёт окна по имени процесса;
//! для программ Магазина свидетельство слабее (см. описание модуля `apps`).
//!
//! Окна программ Магазина (Калькулятор Win11) принадлежат общей рамке `ApplicationFrameHost.exe`:
//! чьё окно, решает процесс внутри рамки. У свёрнутого окна его нет: встроенную программу тогда не
//! узнать, а программу из индекса узнаём по заголовку.

#[cfg(windows)]
mod admin;
pub mod app_index;
pub mod apps;
pub mod audio;
#[cfg(any(windows, test))]
mod background;
#[cfg(any(windows, test))]
mod browser_run;
mod call_key;
mod canvas_text;
pub mod capture;
pub mod catalog;
#[cfg(any(windows, test))]
mod chord;
mod coming;
#[cfg(any(windows, test))]
mod command_line;
mod desktop;
pub mod draw;
mod echo;
mod escort;
#[cfg(any(windows, test))]
mod fields;
#[cfg(any(windows, test))]
mod glide;
mod hands;
mod how_to_open;
#[cfg_attr(not(windows), allow(dead_code))]
mod inject_math;
mod keys;
mod level;
#[cfg(any(windows, test))]
mod load;
mod machine;
pub mod office;
#[cfg(windows)]
mod os_voice;
mod owner;
#[cfg(windows)]
mod pocket_shelf;
#[cfg(windows)]
pub mod pointer_probe;
#[cfg(any(windows, test))]
mod pool;
#[cfg_attr(not(windows), allow(dead_code))]
mod raised;
pub mod resample;
pub mod responsive;
pub mod signals;
#[cfg(windows)]
mod sys;
#[cfg(any(windows, test))]
mod tree_gate;
#[cfg(any(windows, test))]
mod watch;

#[cfg(windows)]
pub use app_index::LinkPlace;
pub use app_index::{AppEntry, AppIndex, Launch};
pub use apps::{AppTable, InstalledApp, Listing, WindowProbe, window_matches};
pub use audio::{AudioError, MicConfig, MicStream, PcmPlayer, PlayerConfig};
pub use call_key::{CallKeyError, listen_call_key};
pub use canvas_text::read_frame_text;
pub use capture::{Shot, capture_window, frame_jpeg, frame_shot};
pub use coming::{Coming, Opens};
pub use desktop::WindowsDesktop;
pub use draw::{CraftOrder, DrawFail, WinDraw, open_image};
pub use escort::{Carried, Escort, Grip};
pub use how_to_open::Way;
#[cfg(windows)]
pub use how_to_open::{Question, open_with, way_for};
pub use keys::{KeyError, Secret, old_alfred_key};
#[cfg(windows)]
pub use keys::{forget_key, keep_key, own_key};
pub use level::on_level;
#[cfg(windows)]
pub use os_voice::OsVoice;
#[cfg(windows)]
pub use sys::console::{hidden_line, on_close};

/// Лежит ли файл на сетевом диске. Вне Windows — нет.
#[must_use]
pub fn on_network(path: &std::path::Path) -> bool {
    #[cfg(windows)]
    {
        sys::drive::on_network(path)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        false
    }
}

/// Имена методов (`Тип.Метод`) и констант из библиотеки типов программы `exe`, без её запуска.
/// Пусто: библиотеки нет.
#[must_use]
pub fn object_names(exe: &std::path::Path) -> Vec<String> {
    #[cfg(windows)]
    {
        sys::typelib::object_names(exe)
    }
    #[cfg(not(windows))]
    {
        let _ = exe;
        Vec::new()
    }
}
/// Что реестр знает о программе `exe`: объекты автоматизации, ключи запуска, типы файлов. Только
/// чтение, программа не запускается. Вне Windows пусто.
#[must_use]
pub fn program_facts(exe: &std::path::Path) -> alfred_desktop::ProgramFacts {
    #[cfg(windows)]
    {
        sys::program_facts::program_facts(exe)
    }
    #[cfg(not(windows))]
    {
        let _ = exe;
        alfred_desktop::ProgramFacts::default()
    }
}
pub use machine::{MachineState, display_required, last_input_tick, machine_state, screen_locked};
pub use office::{
    OfficeFail, OfficeJob, OfficeLessons, excel_answer, excel_map, office_bench,
    office_cursor_free, office_deck_map, office_document_map, office_installed, office_save,
    office_save_itself, office_shows, office_warm, restore_office, review_office, run_office,
};
pub use owner::{OwnerSign, OwnerWatch, SheetGuard, owner_came, owner_sign, watch_owner};
#[cfg(windows)]
pub use pocket_shelf::WindowsShelf;
pub use responsive::{Pacer, RepeatGap, Responsiveness, Verdict};
#[cfg(windows)]
pub use responsive::{Watch, WatchReport, pace, responds, wait_until_responsive};

/// Снимки окон `UI Automation` с запуска: сколько построено и сколько микросекунд это заняло.
#[cfg(windows)]
#[must_use]
pub fn snapshot_stats() -> (u64, u64) {
    sys::snapshot_stats()
}

/// Кто рассказал об окне: обычный путь `UI Automation` или сама программа через MSAA, и сколько.
/// Одна строка для замера `--bench-ui`: только виды и числа, без имён и текста окна.
///
/// # Errors
/// Окно не прочиталось: его нет, программа молчит или чтение запрещено.
#[cfg(windows)]
pub fn window_sources(
    window: alfred_domain::WindowRef,
) -> Result<String, alfred_desktop::DesktopError> {
    hands::window_sources(window)
}

/// Одно ли и то же видно при разных чтениях окна и сколько каждое стоит. Одна строка для замера
/// `--bench-ui`: только числа, поэтому годится и для личных программ.
///
/// # Errors
/// Окно не прочиталось: его нет, программа молчит или чтение запрещено.
#[cfg(windows)]
pub fn window_reads(
    window: alfred_domain::WindowRef,
) -> Result<String, alfred_desktop::DesktopError> {
    hands::window_reads(window)
}

/// Сделать процесс `PerMonitorV2`-осведомлённым о DPI: один раз, в самом начале, до первого
/// обращения к окнам. Повтор безопасен. Вне Windows ничего не делает и отвечает `true`.
#[must_use]
pub fn make_process_dpi_aware() -> bool {
    #[cfg(windows)]
    {
        sys::make_process_dpi_aware()
    }
    #[cfg(not(windows))]
    {
        true
    }
}

/// Адрес `http(s)://…` без пробелов и управляющих знаков: только такое уходит оболочке.
fn is_web_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    ["http://", "https://"]
        .iter()
        .any(|p| lower.len() > p.len() && lower.starts_with(p))
        && !url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '"')
}

/// Привязать свой служебный процесс `pid` к жизни Альфреда: упал он, система завершит и его.
/// Только для процессов, которые мы запустили и которые сами ничего не запускают.
#[cfg(windows)]
#[must_use]
pub fn die_with_me(pid: u32) -> bool {
    sys::die_with_me(pid)
}

/// То же для своего процесса, который может запустить что-то ещё: завершится только он сам, а его
/// дети (обновление программы, служба хозяина) живут дальше.
#[cfg(windows)]
#[must_use]
pub fn die_with_me_alone(pid: u32) -> bool {
    sys::die_with_me_alone(pid)
}

/// Больше `bytes` памяти этому процессу система не даст: на раздутом файле упадёт он один. Только
/// для служебного процесса на одно дело.
#[cfg(windows)]
pub fn bound_memory(bytes: usize) -> bool {
    sys::bound_memory(bytes)
}

/// Отдать системе память своего процесса `pid`, которой он сейчас не пользуется. Страницы остаются
/// в кэше Windows и возвращаются по первому обращению, пока место не понадобилось другим.
#[cfg(windows)]
pub fn give_back_memory(pid: u32) -> bool {
    sys::give_back_memory(pid)
}

/// Сколько процессорного времени процесс `pid` потратил с запуска; `None`: его нет.
#[cfg(windows)]
#[must_use]
pub fn cpu_spent(pid: u32) -> Option<std::time::Duration> {
    sys::cpu_spent(pid)
}

/// Ярлык `name` в автозагрузке или на рабочем столе хозяина: `Some((exe, аргументы, рабочая папка))` ставит или
/// обновляет его, `None` убирает. `true`: стало так, как просили.
#[cfg(windows)]
#[must_use]
pub fn put_link(
    place: LinkPlace,
    name: &str,
    link: Option<(&std::path::Path, &str, &std::path::Path)>,
) -> bool {
    app_index::put_link(place, name, link)
}

/// Сведения о компьютере одной строкой (процессор, память, видеокарта, Windows, диски, заряд).
/// Обычно это миллисекунды, но спящий диск ждут до 0,7 с. `None` вне Windows.
#[must_use]
pub fn machine_line() -> Option<String> {
    #[cfg(windows)]
    {
        Some(sys::machine_line())
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Какие программы сейчас больше всего грузят процессор и память, словами для хозяина. Ждёт
/// чуть больше половины секунды. Вместе с фразой идут её числа. `None` — прочитать не вышло или это не Windows.
#[must_use]
pub fn load_line() -> Option<alfred_domain::LoadReport> {
    #[cfg(windows)]
    {
        sys::load_line()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Снять своё выключение или перезагрузку, пока идут последние секунды. Вне Windows нечего.
#[must_use]
pub fn call_off_power() -> bool {
    #[cfg(windows)]
    {
        sys::call_off_power()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Системное место или питание: страница настроек, Корзина, диспетчер задач, блокировка, сон,
/// выход, перезагрузка, выключение. Только из закрытого списка [`alfred_domain::SystemOp`].
/// `true`: система приняла просьбу. Вне Windows всегда `false`. Необратимое сюда доходит лишь
/// после «да» по правилам защиты; выключение и перезагрузка идут с отсрочкой в десять секунд.
#[must_use]
pub fn run_system_op(op: alfred_domain::SystemOp) -> bool {
    #[cfg(windows)]
    {
        sys::run_system_op(op)
    }
    #[cfg(not(windows))]
    {
        let _ = op;
        false
    }
}

/// Папки, открытые в Проводнике. Впереди окно Проводника - только его папка (видимая вкладка);
/// иначе папки всех несвёрнутых окон, без повторов. Вне Windows пусто.
#[must_use]
pub fn explorer_folders() -> Vec<std::path::PathBuf> {
    #[cfg(windows)]
    {
        sys::explorer_folders()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Папка окна Проводника, которое сейчас впереди: туда хозяин смотрит.
#[must_use]
pub fn explorer_front() -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    {
        sys::explorer_front()
    }
    #[cfg(not(windows))]
    None
}

/// Файлы и папки, выделенные в окне Проводника, которое сейчас впереди.
#[must_use]
pub fn explorer_selected() -> Vec<std::path::PathBuf> {
    #[cfg(windows)]
    {
        sys::explorer_selected()
    }
    #[cfg(not(windows))]
    Vec::new()
}

/// Открыть проверенный адрес `http(s)://…` в браузере хозяина: в том, на который он смотрит, а если
/// впереди другое, в браузере по умолчанию. Работающий браузер открывает вкладку в своём окне.
/// `true`: адрес принят (страница может ещё грузиться). Вне Windows всегда `false`. Адрес
/// вызывающий обязан проверить заранее.
#[must_use]
pub fn open_in_owner_browser(url: &str) -> bool {
    // Оболочка «открывает» что угодно: голое имя вроде `notepad` даёт окно «Выберите приложение».
    if !is_web_url(url) {
        return false;
    }
    #[cfg(windows)]
    {
        if sys::open_url_in_front(url) {
            return true;
        }
        let coming = Coming::before(Opens::Site);
        let opened = sys::open_url(url);
        if opened {
            coming.bring();
        }
        opened
    }
    #[cfg(not(windows))]
    {
        let _ = url;
        false
    }
}

/// Вкладка в браузере, который назвал хозяин: `exe` это его файл. Без адреса вкладка пустая. `true`:
/// браузер запустился или принял адрес. Адрес вызывающий обязан проверить заранее.
#[must_use]
pub fn open_in_browser(exe: &std::path::Path, url: Option<&str>) -> bool {
    if url.is_some_and(|u| !is_web_url(u)) {
        return false;
    }
    #[cfg(windows)]
    {
        let coming = Coming::before(Opens::Site);
        let opened = sys::open_url_with(exe, url.unwrap_or("about:blank"));
        if opened {
            coming.bring();
        }
        opened
    }
    #[cfg(not(windows))]
    {
        let _ = exe;
        false
    }
}

/// То же, но в новом окне; `private`: в частном («инкогнито»). `false`: окна не будет, и обычной
/// вкладкой адрес не открывается.
#[must_use]
pub fn open_in_new_window(url: &str, private: bool) -> bool {
    if !is_web_url(url) {
        return false;
    }
    #[cfg(windows)]
    {
        if sys::open_url_in_window(url, private, true) {
            return true;
        }
        let coming = Coming::before(Opens::Site);
        let opened = sys::open_url_in_window(url, private, false);
        if opened {
            coming.bring();
        }
        opened
    }
    #[cfg(not(windows))]
    {
        let _ = private;
        false
    }
}

/// Слежение за окном впереди без опроса (Windows): `notify` зовётся в потоке слежения на каждую
/// смену окна впереди и отвечает, жив ли получатель (ложь завершает поток). Поток спит в цикле
/// сообщений до события. Ложь в ответе — система подписку не дала.
#[cfg(windows)]
#[must_use]
pub fn watch_foreground(notify: impl Fn() -> bool + Send + 'static) -> bool {
    sys::watch_foreground(notify)
}

#[cfg(test)]
mod shell_guard_tests {
    use super::is_web_url;

    #[test]
    fn only_web_addresses_reach_the_shell() {
        assert!(is_web_url("https://www.youtube.com/"));
        assert!(is_web_url("HTTP://example.com/a?b=1"));
        for bad in [
            "notepad",
            "notepad.exe",
            r"C:\Windows\notepad",
            "file:///c:/x",
            "shell:AppsFolder",
            "https://",
            "https://a b",
        ] {
            assert!(!is_web_url(bad), "{bad}");
        }
    }
}
