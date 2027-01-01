//! Рисование на настоящем рабочем столе: вставка готовой картинки или SVG в любую программу,
//! открытие картинки и мазки мышью в Paint (по прямой просьбе).
//!
//! Вся логика в `alfred-draw`; здесь окна, мышь, пиксели и буфер обмена Windows. Вне Windows
//! все вызовы отвечают [`DrawFail::Unavailable`].

use alfred_domain::AppId;
use alfred_draw::{DrawError, Image, Painted, PasteError};

use crate::WindowsDesktop;

#[cfg(windows)]
#[path = "draw/crafting.rs"]
mod crafting;

/// Почему не нарисовалось и не вставилось.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawFail {
    /// Не Windows.
    Unavailable,
    /// Paint не запустился или не показал окно.
    NoPaint,
    /// Ошибка рисования.
    Draw(DrawError),
    /// Ошибка вставки.
    Paste(PasteError),
}

/// Взгляд на снимок своего листа: картинка JPEG и номер круга, в ответ что дорисовать.
pub type Look<'a> = &'a dyn Fn(&[u8], usize) -> Option<alfred_draw::Picture>;

/// Просьба нарисовать объектами или только испытать инструменты.
#[derive(Clone, Copy)]
pub struct CraftOrder<'a> {
    /// Имя запуска программы с листом ([`alfred_draw::easel`]).
    pub program: &'a str,
    /// Рисунок. `None`: только опыты, лист потом закрывается.
    pub picture: Option<&'a alfred_draw::Picture>,
    /// Папка для листов.
    pub sheets: &'a std::path::Path,
    /// Папка карт и записей о программах.
    pub maps: &'a std::path::Path,
    /// Сколько времени отдать опытам. Ноль: опытов нет, лист один, запись только читается. Живая
    /// просьба идёт так: инструменты пробуют отдельно, а не при хозяине, который ждёт рисунок.
    pub learn: std::time::Duration,
    /// Увести окно на второй экран.
    pub aside: bool,
    /// Взгляд на снимок своего листа (JPEG, только в памяти) и номер круга: что дорисовать.
    pub review: Option<Look<'a>>,
    /// Кому показать лист после каждого опыта. В обычной работе никому: снимки не хранятся.
    pub show: Option<alfred_draw::craft::Show<'a>>,
}

/// Руки рисования над настоящим столом.
#[derive(Debug, Clone, Default)]
pub struct WinDraw {
    #[cfg_attr(not(windows), allow(dead_code))]
    desktop: WindowsDesktop,
}

impl WinDraw {
    /// Руки рисования над данным столом.
    #[must_use]
    pub const fn new(desktop: WindowsDesktop) -> Self {
        Self { desktop }
    }

    /// Нарисовать картинку слоями в Paint: запустить Paint (новое окно), найти холст, измерить
    /// кисти и провести мазки (не больше `max_strokes`). Paint открывается на своём листе из
    /// `sheets`: белое поле и полоска красок, цвета берутся с неё пипеткой. `shots` — папка для снимков холста на трети работы.
    ///
    /// # Errors
    /// [`DrawFail`], см. описания вариантов; остановка хозяином приходит как
    /// `Draw(DrawError::Stopped(..))`.
    pub fn paint(
        &self,
        image: &Image,
        sheets: &std::path::Path,
        shots: Option<&std::path::Path>,
        max_strokes: Option<usize>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Painted, DrawFail> {
        #[cfg(windows)]
        {
            use alfred_draw::{DrawOptions, draw_with};
            // Не вышло приготовить лист: рисуем на пустом цветами палитры программы.
            let dabs = alfred_draw::Dabs::mix(image);
            let sheet = dabs.as_ref().and_then(|d| save_sheet(sheets, d));
            let window = launch_new(PAINT, sheet.as_deref(), cancelled).ok_or(DrawFail::NoPaint)?;
            eprintln!("свой Paint: pid {} ручка {}", window.pid, window.handle);
            let mut mouse = crate::sys::draw_io::Mouse::new(window, cancelled);
            if let Some(dir) = shots {
                mouse = mouse.with_shots(dir.to_path_buf());
            }
            // Сторож ответа окна на всё время работы: раз в 100 мс.
            let watch = crate::responsive::Watch::start(window.handle);
            let options = DrawOptions {
                dabs: dabs.filter(|_| sheet.is_some()),
                trace: Some(|line| eprintln!("рисование: {line}")),
            };
            let done = draw_with(
                &self.desktop,
                &mut mouse,
                window,
                image,
                max_strokes,
                &options,
                cancelled,
            )
            .map_err(DrawFail::Draw);
            eprintln!("сторож окна: {:?}", watch.stop());
            done
        }
        #[cfg(not(windows))]
        {
            let _ = (image, sheets, shots, max_strokes, cancelled);
            Err(DrawFail::Unavailable)
        }
    }

    /// Рисунок объектами в новом окне программы, на своём листе: опыты с незнакомыми
    /// инструментами, если им отдано время, рисунок, правки по снимку. Лист, испорченный опытом,
    /// закрывается, и открывается новый.
    ///
    /// # Errors
    /// [`DrawFail`]; остановка хозяином приходит как `Draw(DrawError::Stopped(..))`.
    pub fn craft(
        &self,
        order: &CraftOrder<'_>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<alfred_draw::Outcome, DrawFail> {
        #[cfg(windows)]
        {
            crafting::craft(&self.desktop, order, cancelled)
        }
        #[cfg(not(windows))]
        {
            let _ = (order, cancelled);
            Err(DrawFail::Unavailable)
        }
    }

    /// Разбор поиска палитры в своём новом окне Paint: ничего не рисуется и не нажимается.
    /// Печатает в stderr pid и ручку окна. Окно остаётся открытым.
    ///
    /// # Errors
    /// [`DrawFail::NoPaint`], если нового окна нет.
    pub fn palette_diag(&self, cancelled: &dyn Fn() -> bool) -> Result<String, DrawFail> {
        #[cfg(windows)]
        {
            use alfred_desktop::{Desktop as _, UiHands as _, UiQuery};
            use alfred_draw::Screen as _;
            let window = launch_new(PAINT, None, cancelled).ok_or(DrawFail::NoPaint)?;
            eprintln!("свой Paint: pid {} ручка {}", window.pid, window.handle);
            let mut mouse = crate::sys::draw_io::Mouse::new(window, cancelled);
            let _ = self
                .desktop
                .set_state(window, alfred_domain::WindowCmd::Focus);
            // Интерфейс собирается не сразу: ждём заведомо дольше обычного.
            let watch = crate::responsive::Watch::start(window.handle);
            std::thread::sleep(std::time::Duration::from_millis(4000));
            let win = mouse.window_rect(window).ok_or(DrawFail::NoPaint)?;
            let els = self
                .desktop
                .find(window, &UiQuery::new("", None))
                .unwrap_or_default();
            let mut text = alfred_draw::palette_report(&mut mouse, &els, win);
            {
                use std::fmt::Write as _;
                let _ = writeln!(text, "сторож окна: {:?}", watch.stop());
            }
            Ok(text)
        }
        #[cfg(not(windows))]
        {
            let _ = cancelled;
            Err(DrawFail::Unavailable)
        }
    }

    /// Вставить рисунок в программу `app`: окно впереди, если оно её, иначе первое из её окон.
    /// Paint, если его нет, запускается. Формы буфера выбираются по программе окна.
    /// `Ok(None)` — программа не открыта. Возвращает название программы и видно ли вставленное.
    ///
    /// # Errors
    /// [`DrawFail`], см. описания вариантов.
    pub fn deliver(
        &self,
        app: &AppId,
        svg: &str,
        image: &Image,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<(String, alfred_draw::Seen)>, DrawFail> {
        #[cfg(windows)]
        {
            let mut window = find_app_window(&self.desktop, app);
            if window.is_none() && app.as_str() == "paint" {
                window = launch_new(PAINT, None, cancelled);
                // Новому окну нужно время, чтобы принять вставку.
                std::thread::sleep(std::time::Duration::from_millis(1200));
            }
            let Some(window) = window else {
                return Ok(None);
            };
            if cancelled() {
                return Ok(None);
            }
            let exe = crate::sys::exe_file(window.pid).unwrap_or_default();
            let title = crate::sys::window_title(window.handle);
            let kind = alfred_draw::app_kind(&exe, &title);
            // Переписка, почта, банки и браузеры не снимаются никогда: там вставку не проверить.
            let look = |w: alfred_domain::WindowRef| {
                use alfred_desktop::WindowEyes as _;
                (alfred_app_maps::may_capture(&exe)
                    && !alfred_app_maps::surely_private(&crate::sys::window_title(w.handle)))
                .then(|| self.desktop.frame(w))
                .flatten()
            };
            let content = alfred_draw::Content::for_app(&kind, svg, image);
            let mut clip = crate::sys::draw_io::Clipboard;
            let mut pause = std::thread::sleep;
            let seen = alfred_draw::paste(
                &self.desktop,
                &mut clip,
                window,
                &content,
                &look,
                &mut pause,
            )
            .map_err(DrawFail::Paste)?;
            // У незнакомой программы вместо названия имя файла: «soffice.bin» хозяину не говорим.
            let named = exe
                .trim_end_matches(".exe")
                .eq_ignore_ascii_case(&kind.name);
            let name = named.then(|| self.desktop.app_name(app)).flatten();
            Ok(Some((name.map_or(kind.name, String::from), seen)))
        }
        #[cfg(not(windows))]
        {
            let _ = (app, svg, image, cancelled);
            Err(DrawFail::Unavailable)
        }
    }
}

/// Открыть сохранённую картинку программой по умолчанию. Только существующий `.png`.
#[must_use]
pub fn open_image(path: &std::path::Path) -> bool {
    let png = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("png"));
    let Some(text) = path.to_str().filter(|_| png && path.is_file()) else {
        return false;
    };
    #[cfg(windows)]
    {
        let coming = crate::Coming::before(crate::Opens::File(path));
        let opened = crate::sys::open_url(text);
        if opened {
            coming.bring();
        }
        opened
    }
    #[cfg(not(windows))]
    {
        let _ = text;
        false
    }
}

/// Окна программы `program`: по имени файла процесса без расширения.
#[cfg(windows)]
fn windows_of(program: &str) -> Vec<alfred_domain::WindowRef> {
    let mut all = Vec::new();
    crate::sys::top_level_windows(&mut all);
    all.retain(|w| {
        crate::sys::exe_file(w.pid).is_some_and(|exe| {
            exe.to_lowercase()
                .strip_suffix(".exe")
                .is_some_and(|stem| stem == program)
        })
    });
    all
}

/// Записать лист с красками новым файлом: чужой файл не перезаписывается.
#[cfg(windows)]
fn save_sheet(dir: &std::path::Path, dabs: &alfred_draw::Dabs) -> Option<std::path::PathBuf> {
    use std::io::Write as _;
    let png = dabs.sheet().png()?;
    std::fs::create_dir_all(dir).ok()?;
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis();
    let path = dir.join(format!("рисунок-{time}.png"));
    let mut file = std::fs::File::create_new(&path).ok()?;
    if file.write_all(&png).is_err() {
        // Недописанный лист никому не нужен; файл создали только что мы сами.
        drop(file);
        let _ = std::fs::remove_file(&path);
        return None;
    }
    Some(path)
}

/// Paint: пробная программа с листом.
#[cfg(windows)]
const PAINT: &str = "mspaint";

/// Запустить программу и дождаться её нового окна (до 10 с). Нового нет — `None`: уже открытое
/// окно хозяина не берётся никогда.
#[cfg(windows)]
fn launch_new(
    program: &str,
    sheet: Option<&std::path::Path>,
    cancelled: &dyn Fn() -> bool,
) -> Option<alfred_domain::WindowRef> {
    let before = windows_of(program);
    if !before.is_empty() && !alfred_draw::own_window_each(program) {
        return None;
    }
    // Оболочка может не вернуть процесс (запуск ушёл в уже работающую программу): это не отказ.
    let _ = crate::sys::launch_with(program, sheet);
    for _ in 0..100 {
        if cancelled() {
            return None;
        }
        let now = windows_of(program);
        if let Some(w) = now.iter().find(|w| !before.contains(w)) {
            return Some(*w);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    // Нового окна нет за 10 с: чужое окно хозяина не берём.
    None
}

/// Окно программы: впереди, если оно её, иначе по таблице стола, иначе по exe и заголовку.
#[cfg(windows)]
fn find_app_window(desktop: &WindowsDesktop, app: &AppId) -> Option<alfred_domain::WindowRef> {
    use alfred_desktop::Desktop;
    let mut own = desktop.find_app(app).unwrap_or_default();
    if own.is_empty() {
        crate::sys::top_level_windows(&mut own);
        own.retain(|w| {
            alfred_draw::window_is_app(
                app.as_str(),
                &crate::sys::exe_file(w.pid).unwrap_or_default(),
                &crate::sys::window_title(w.handle),
            )
        });
    }
    match desktop.foreground() {
        Ok(Some(front)) if own.contains(&front) => Some(front),
        _ => own.into_iter().next(),
    }
}
