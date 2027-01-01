//! Окна стола: какие программы стоят, что видно в их окнах и что открывается по ходу дела.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use alfred_desktop::{
    Desktop, FakeDesktop, FakeRoom, LaunchScript, PageTab, UiElement, UiRect, UiRole,
};
use alfred_domain::{AppId, WindowCmd, WindowRef};
use alfred_turn::AppListing;

use super::Scene;
use super::folders::{self, Folders};

/// Что видно на странице, которую открыли по ходу дела.
pub(super) const OPENED: &str =
    "Страница открыта. Здесь ответ на то, что искали: 12 градусов, ясно.";

/// Ссылки выдачи, если это она: без них исполнитель ждал бы её весь срок, а «открой первый» было бы
/// не о чем. Что именно нашлось, стол не выдумывает.
fn results(url: &str) -> Vec<(String, String)> {
    if !alfred_web::is_search_page(url) {
        return Vec::new();
    }
    let is_video = url.contains("youtube.");
    [("Первый", 1), ("Второй", 2), ("Третий", 3)]
        .map(|(name, n)| {
            let address = if is_video {
                format!("https://www.youtube.com/watch?v=result{n}")
            } else {
                format!("https://result{n}.example.org/")
            };
            (format!("{name} результат"), address)
        })
        .into()
}

/// Программа, которая «стоит» на столе.
struct App {
    id: &'static str,
    shown: &'static str,
    exe: &'static str,
    title: &'static str,
    words: &'static [&'static str],
}

const fn app(
    id: &'static str,
    shown: &'static str,
    exe: &'static str,
    title: &'static str,
    words: &'static [&'static str],
) -> App {
    App {
        id,
        shown,
        exe,
        title,
        words,
    }
}

/// Первые пять код знает и сам, об остальных узнаёт из списка программ, как на ПК.
const BUILT_IN: usize = 5;
const APPS: [App; 13] = [
    app(
        "notepad",
        "Блокнот",
        "notepad.exe",
        "Без имени – Блокнот",
        &[],
    ),
    app(
        "calculator",
        "Калькулятор",
        "CalculatorApp.exe",
        "Калькулятор",
        &[],
    ),
    app(
        "chrome",
        "Chrome",
        "chrome.exe",
        "Новая вкладка - Google Chrome",
        &[],
    ),
    app(
        "explorer",
        "Проводник",
        "explorer.exe",
        "Главная - Проводник",
        &[],
    ),
    app("telegram", "Telegram", "Telegram.exe", "Telegram", &[]),
    app(
        "excel",
        "Excel",
        "EXCEL.EXE",
        "Книга1 - Excel",
        &["эксель", "excel"],
    ),
    app(
        "powerpoint",
        "PowerPoint",
        "POWERPNT.EXE",
        "Презентация1 - PowerPoint",
        &["повер поинт", "powerpoint"],
    ),
    app(
        "word",
        "Word",
        "WINWORD.EXE",
        "Документ1 - Word",
        &["ворд", "word"],
    ),
    app(
        "paint",
        "Paint",
        "mspaint.exe",
        "Безымянный - Paint",
        &["паинт", "пейнт", "paint"],
    ),
    app(
        "discord",
        "Discord",
        "Discord.exe",
        "Друзья - Discord",
        &["дискорд", "discord"],
    ),
    app(
        "chatgpt",
        "ChatGPT",
        "ChatGPT.exe",
        "ChatGPT",
        &["чат гпт", "чат джипити", "chatgpt"],
    ),
    app(
        "teams",
        "Microsoft Teams",
        "ms-teams.exe",
        "Microsoft Teams",
        &["тимс", "teams"],
    ),
    app(
        "whatsapp",
        "WhatsApp",
        "WhatsApp.exe",
        "WhatsApp",
        &["ватсап", "вотсап", "whatsapp"],
    ),
];

/// Программы, о которых код узнаёт из списка установленных.
pub(in crate::bench) fn listed() -> Vec<AppListing> {
    let listing = |app: &App| {
        let words = app.words.iter().map(|w| Box::from(*w)).collect();
        Some((AppId::new(app.id)?, app.shown.into(), words, false))
    };
    APPS[BUILT_IN..].iter().filter_map(listing).collect()
}

/// Окна стола. Копия это тот же стол.
#[derive(Clone)]
pub(in crate::bench) struct Stage {
    desk: FakeDesktop,
    room: Arc<FakeRoom>,
    /// Файлы открытых листов Блокнота: имя в заголовке и путь.
    sheets: Arc<Mutex<Vec<(String, PathBuf)>>>,
    /// Виды файлов, на которые Windows спрашивает, чем их открыть.
    unopened: Arc<Mutex<Vec<String>>>,
}

impl Stage {
    /// Стол без окон, на котором стоят все программы.
    pub(super) fn new() -> Self {
        let desk = FakeDesktop::new();
        desk.live();
        for own in &APPS {
            if let Some(id) = AppId::new(own.id) {
                desk.install(id.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
                desk.dress(id, own.title, own.exe);
            }
        }
        let room = Arc::new(FakeRoom::new(desk.clone()));
        let sheets: Arc<Mutex<Vec<(String, PathBuf)>>> = Arc::default();
        let paths = Arc::clone(&sheets);
        room.on_save(move |name, text| {
            let paths = paths.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((_, path)) = paths.iter().rfind(|(own, _)| own == name)
                && let Err(e) = fs::write(path, text)
            {
                eprintln!("think: лист не сохранён: {}", e.kind());
            }
        });
        Self {
            desk,
            room,
            sheets,
            unopened: Arc::default(),
        }
    }

    pub(in crate::bench) fn desk(&self) -> FakeDesktop {
        self.desk.clone()
    }

    pub(super) fn room(&self) -> Arc<FakeRoom> {
        Arc::clone(&self.room)
    }

    /// Записать, чего стол не умеет.
    pub(in crate::bench) fn cannot(&self, what: &str) {
        self.room.cannot(what);
    }

    pub(super) fn lacks(&self) -> Vec<String> {
        self.room.lacks()
    }

    /// Поставить окно, с которого начинается сцена.
    pub(super) fn lay(&self, scene: &Scene, files: Option<&Folders>) {
        self.unopened
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone_from(&scene.unopened);
        let Some(window) = self.window(&scene.app, &scene.title, &scene.exe) else {
            return;
        };
        let text = scene.map.trim_end();
        match &*scene.app {
            "notepad" => {
                let path = files.and_then(|f| f.sheet(&scene.title));
                let name = path.as_deref().and_then(Path::file_name);
                let name = name.map_or("Без имени".into(), |n| n.to_string_lossy());
                self.room.put_sheet(window, &name, text, true);
                if let Some(path) = &path {
                    self.keep(&name, path);
                }
            }
            "explorer" => {
                if let Some(files) = files {
                    self.show_folder(window, &files.shown(&scene.title));
                }
            }
            _ if alfred_domain::is_browser(&scene.exe.to_lowercase()) => {
                self.room.put_tabs(window, tabs(scene));
            }
            // Чат и почта в своей программе тоже отдают написанное в окне.
            _ if !scene.page.is_empty() => self.room.put_document(window, scene.page.trim_end()),
            // Таблица текстом не отдаётся и на ПК.
            "excel" => {}
            _ if !text.is_empty() => self.room.put_document(window, text),
            _ => {}
        }
        for (n, name) in (1..).zip(&scene.buttons) {
            let mut button = UiElement::new([1, n].into(), name, UiRole::Button, true);
            let top = 80 + 40 * n;
            button.rect = Some(UiRect {
                left: 20,
                top,
                right: 400,
                bottom: top + 30,
            });
            self.room.add(window, button);
        }
    }

    fn window(&self, app: &str, title: &str, exe: &str) -> Option<WindowRef> {
        let window = self.desk.add_window(AppId::new(app)?);
        self.desk
            .set_title(window, title)
            .set_exe(window, exe)
            .set_foreground(window);
        Some(window)
    }

    /// Новое окно стоящей программы, впереди всех.
    fn open(&self, id: &str, title: &str) -> Option<WindowRef> {
        let own = APPS.iter().find(|own| own.id == id)?;
        self.window(id, title, own.exe)
    }

    /// Уже открытое окно программы, и теперь оно впереди.
    fn front(&self, id: &str) -> Option<WindowRef> {
        let all = self.desk.find_app(&AppId::new(id)?).ok()?;
        let window = *all.first()?;
        self.desk.set_state(window, WindowCmd::Focus).ok()?;
        Some(window)
    }

    fn keep(&self, name: &str, path: &Path) {
        let mut sheets = self.sheets.lock().unwrap_or_else(PoisonError::into_inner);
        sheets.push((name.to_owned(), path.to_owned()));
    }

    fn show_folder(&self, window: WindowRef, folder: &Path) {
        folders::saw(self.desk(), window, folder);
        let folder = folder.to_owned();
        self.room.put_rows(window, move || {
            let names = fs::read_dir(&folder).into_iter().flatten().flatten();
            let mut names: Vec<_> = names
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        });
    }

    /// Открыть файл или папку в той программе, что открыла бы их на ПК.
    pub(super) fn open_file(&self, path: &Path) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if path.is_dir() {
            if let Some(window) = self.open("explorer", &format!("{name} - Проводник")) {
                self.show_folder(window, path);
            }
            return;
        }
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let ext = ext.to_lowercase();
        // 25.12 на ПК хозяина: оболочка ответила «открыла», а впереди встал вопрос Windows. Рука здесь
        // тоже не узнаёт об этом сама, видно только по окнам.
        let unopened = self.unopened.lock();
        if unopened
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&ext)
        {
            // Заголовка у него нет, поэтому перебор окон по заголовкам его не найдёт.
            self.window("openwith", "", "OpenWith.exe");
            return;
        }
        let opened = match &*ext {
            "txt" | "md" | "log" | "ini" | "json" | "srt" => {
                let window = self.open("notepad", &format!("{name} – Блокнот"));
                if let Some(window) = window {
                    let text = fs::read_to_string(path).unwrap_or_default();
                    self.room.put_sheet(window, &name, &text, false);
                    self.keep(&name, path);
                }
                window
            }
            "doc" | "docx" | "rtf" => self.open("word", &format!("{name} - Word")),
            "xls" | "xlsx" | "csv" => self.open("excel", &format!("{name} - Excel")),
            "ppt" | "pptx" => self.open("powerpoint", &format!("{name} - PowerPoint")),
            "pdf" => {
                self.open_page(&format!("file:///{name}"), &name);
                return;
            }
            "jpg" | "jpeg" | "png" | "heic" | "webp" | "gif" | "bmp" => {
                self.window("photos", &format!("{name} - Фотографии"), "Photos.exe")
            }
            _ => None,
        };
        if opened.is_none() {
            self.cannot(&format!("открыть файл .{ext}"));
        }
    }

    /// Открыть страницу новой вкладкой Chrome, а без него новым окном.
    pub(super) fn open_page(&self, url: &str, title: &str) {
        let tab = PageTab {
            title: title.to_owned(),
            address: url.trim_start_matches("https://").to_owned(),
            text: if url.is_empty() { "" } else { OPENED }.to_owned(),
            links: results(url),
        };
        if let Some(window) = self.front("chrome") {
            self.room.open_tab(window, tab);
        } else if let Some(window) = self.open("chrome", title) {
            self.room.put_tabs(window, vec![tab]);
        }
    }

    /// Программа рисования закончила: её документ впереди, и `text` видно взглядом. Возвращает
    /// заголовок окна, в которое легла работа: верная правка в чужой книге это тоже срыв.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(in crate::bench) fn drawn(&self, id: &str, is_new: bool, text: &str) -> Option<String> {
        let open = if is_new { None } else { self.front(id) };
        let blank = APPS.iter().find(|own| own.id == id);
        let window = open.or_else(|| self.open(id, blank?.title));
        match window {
            // Таблица и холст текстом не отдаются и на ПК.
            Some(window) if !matches!(id, "excel" | "paint") => {
                self.room.put_document(window, text);
                // Слайды видны и списком сбоку, под своими именами.
                let slides = text.lines().filter(|line| line.starts_with("Слайд "));
                for (n, name) in (1..).zip(slides) {
                    let slide = UiElement::new([4, n].into(), name, UiRole::ListItem, true);
                    self.room.add(window, slide);
                }
            }
            Some(_) => {}
            None => self.cannot("показать нарисованное"),
        }
        self.desk.window_title(window?).ok()?.map(String::from)
    }
}

/// Вкладки сцены: открытая и соседние. Соседняя есть всегда: единственную вкладку Альфред не
/// закрывает, а у хозяина в Chrome их много.
fn tabs(scene: &Scene) -> Vec<PageTab> {
    let title = &scene.title;
    let name = title.rsplit_once(" - ").map_or(&**title, |(name, _)| name);
    let mut tabs = vec![PageTab {
        title: name.to_owned(),
        address: scene.address.clone(),
        text: scene.page.trim_end().to_owned(),
        links: results(&scene.address),
    }];
    let more = scene.tabs.iter().cloned();
    tabs.extend(more.map(|[title, address, text]| PageTab {
        links: results(&address),
        title,
        address,
        text,
    }));
    if tabs.len() == 1 {
        tabs.push(PageTab::blank());
    }
    tabs
}
