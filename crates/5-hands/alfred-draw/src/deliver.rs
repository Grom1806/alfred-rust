//! Доставка рисунка в программу: какую её форму она принимает, вставка через буфер обмена
//! (`Ctrl+V`) и сохранение файлов хозяину.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use alfred_desktop::{Desktop, UiHands, WindowFrame};
use alfred_domain::{WindowCmd, WindowRef, is_browser};

use crate::raster::Image;

/// Подсказка, а не условие работы: какие программы заведомо берут SVG из буфера как слои. Незнакомая
/// программа не отвергается: ей кладётся картинка, а рисование кистью (см. `paint`) названий
/// программ не использует вовсе, только холст, палитру и подписи элементов. Часть id или имени exe →
/// название; `true` — векторная.
const APPS: [(&str, &str, bool); 18] = [
    ("figma", "Figma", true),
    ("illustrator", "Illustrator", true),
    ("inkscape", "Inkscape", true),
    ("powerpnt", "PowerPoint", true),
    ("powerpoint", "PowerPoint", true),
    ("affinity", "Affinity", true),
    ("canva", "Canva", true),
    ("penpot", "Penpot", true),
    ("mspaint", "Paint", false),
    ("photoshop", "Photoshop", false),
    ("gimp", "GIMP", false),
    ("krita", "Krita", false),
    ("winword", "Word", false),
    ("excel", "Excel", false),
    ("onenote", "OneNote", false),
    ("telegram", "Telegram", false),
    ("whatsapp", "WhatsApp", false),
    ("chrome", "Chrome", false),
];

/// Как программа принимает рисунок.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppKind {
    /// Название для ответа.
    pub name: String,
    /// SVG вставляется слоями.
    pub vector: bool,
    /// Картинка рядом с SVG (`PowerPoint`).
    pub image: bool,
}

/// Вид программы окна по имени exe и заголовку. Незнакомая принимает картинку.
#[must_use]
pub fn app_kind(exe: &str, title: &str) -> AppKind {
    let (exe, title) = (exe.to_lowercase(), title.to_lowercase());
    let stem = exe.trim_end_matches(".exe");
    // Веб-версия векторной программы узнаётся по заголовку вкладки.
    let browser = is_browser(stem);
    let web = browser
        .then(|| {
            APPS.iter()
                .find(|(key, _, vector)| *vector && title.contains(key))
        })
        .flatten();
    let found = web.or_else(|| APPS.iter().find(|(key, ..)| stem.contains(key)));
    let (name, vector) = match found {
        Some((_, name, vector)) => ((*name).to_owned(), *vector),
        None if stem == "paintdotnet" => ("Paint.NET".to_owned(), false),
        None => (stem.to_owned(), false),
    };
    AppKind {
        image: !vector || name == "PowerPoint",
        name,
        vector,
    }
}

/// Программы с листом, где рисуют кистью и фигурами: рисунок в них делается инструментами, а не
/// вставкой. Это только выбор первого пути: не вышло, и рисунок вставляется.
const EASELS: [&str; 5] = ["mspaint", "paintdotnet", "krita", "gimp", "photoshop"];

/// Имя запуска программы с листом по id или слову хозяина. `None`: рисуют не в ней.
#[must_use]
pub fn easel(app: &str) -> Option<&'static str> {
    let app = app.to_lowercase();
    EASELS.into_iter().find(|e| window_is_app(&app, e, ""))
}

/// Открывает ли программа каждый файл своим окном. Остальные кладут его вкладкой рядом с
/// документами хозяина: открытую такую программу не трогаем.
#[must_use]
pub fn own_window_each(program: &str) -> bool {
    program == EASELS[0]
}

/// Похоже ли окно на программу `app` (id из индекса или слово вроде `figma`): для веб-версий и
/// программ, которых индекс не знает.
#[must_use]
pub fn window_is_app(app: &str, exe: &str, title: &str) -> bool {
    let (app, exe, title) = (app.to_lowercase(), exe.to_lowercase(), title.to_lowercase());
    let exe = exe.trim_end_matches(".exe");
    let alias = match app.as_str() {
        "paint" => "mspaint",
        "word" => "winword",
        "powerpoint" => "powerpnt",
        other => other,
    };
    if exe.is_empty() {
        return false;
    }
    if exe == alias || (alias.len() >= 4 && exe.contains(alias)) {
        return true;
    }
    is_browser(exe)
        && APPS
            .iter()
            .any(|(key, ..)| app.contains(key) && title.contains(key))
}

/// Что положить в буфер обмена.
#[derive(Debug, Clone, Copy)]
pub struct Content<'a> {
    /// Формат `image/svg+xml`.
    pub svg: Option<&'a str>,
    /// Обычный текст (Figma берёт SVG из него).
    pub text: Option<&'a str>,
    /// `PNG` и `CF_DIBV5`.
    pub image: Option<&'a Image>,
}

impl<'a> Content<'a> {
    /// Набор форматов под программу. SVG-текстом не попадает туда, где ждут картинку.
    #[must_use]
    pub fn for_app(kind: &AppKind, svg: &'a str, image: &'a Image) -> Self {
        Self {
            svg: kind.vector.then_some(svg),
            text: (kind.vector && !kind.image).then_some(svg),
            image: kind.image.then_some(image),
        }
    }
}

/// Буфер обмена.
pub trait Clip {
    /// Текст буфера, если там текст.
    fn get_text(&mut self) -> Option<String>;
    /// Заменить содержимое буфера.
    fn set(&mut self, content: &Content<'_>) -> bool;
    /// Положить обычный текст.
    fn set_text(&mut self, text: &str) -> bool;
    /// Номер версии буфера: меняется при каждой записи в него. `None` — реализация не умеет, тогда
    /// прежний текст возвращается без сверки.
    fn sequence(&mut self) -> Option<u32> {
        None
    }
}

/// Почему не вставилось.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteError {
    /// Окно не вышло вперёд.
    NoFocus,
    /// Буфер обмена занят или не принял данные.
    Clipboard,
    /// Клавиши не отправились.
    Keys,
}

/// Видна ли вставка в окне.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    /// В окне появилось заметное новое.
    Yes,
    /// Окно осталось прежним.
    No,
    /// Окно снимать нельзя (личное) или нечем, сравнить не с чем.
    Unknown,
}

/// Появилось ли в окне новое крупнее курсора, часов и загоревшейся кнопки: от половины процента
/// площади.
fn seen(before: Option<&WindowFrame>, after: Option<&WindowFrame>) -> Seen {
    let (Some(a), Some(b)) = (before, after) else {
        return Seen::Unknown;
    };
    if a.width != b.width || a.bgrx.len() != b.bgrx.len() || a.bgrx.is_empty() {
        return Seen::Unknown;
    }
    let (old, new) = (a.bgrx.as_chunks::<4>().0, b.bgrx.as_chunks::<4>().0);
    let all = old.len();
    let changed = old
        .iter()
        .zip(new)
        .filter(|(x, y)| x.iter().zip(*y).take(3).any(|(p, q)| p.abs_diff(*q) > 24))
        .count();
    if changed * 200 >= all {
        Seen::Yes
    } else {
        Seen::No
    }
}

/// Вставить в окно `window`: вывести вперёд, положить в буфер, `Ctrl+V`, вернуть прежний текст.
/// `Enter` не нажимается никогда: в чате картинка остаётся в окне отправки. Ответ говорит, видно ли
/// вставленное: отправленные клавиши ещё не вставка. `look` снимает окно; для личного отдаёт `None`.
///
/// # Errors
/// [`PasteError`], см. описания вариантов.
pub fn paste<D: Desktop + UiHands>(
    desktop: &D,
    clip: &mut dyn Clip,
    window: WindowRef,
    content: &Content<'_>,
    look: &dyn Fn(WindowRef) -> Option<WindowFrame>,
    pause: &mut dyn FnMut(Duration),
) -> Result<Seen, PasteError> {
    let _ = desktop.set_state(window, WindowCmd::Focus);
    let mut front = false;
    for _ in 0..30 {
        if desktop.foreground().ok().flatten() == Some(window) {
            front = true;
            break;
        }
        pause(Duration::from_millis(50));
    }
    if !front {
        return Err(PasteError::NoFocus);
    }
    let previous = clip.get_text().filter(|t| t.len() <= 256 * 1024);
    if !clip.set(content) {
        return Err(PasteError::Clipboard);
    }
    // Версия буфера сразу после нашей записи: если к концу ожидания она другая, хозяин успел
    // скопировать своё, и прежний текст поверх его копии класть нельзя.
    let ours = clip.sequence();
    pause(Duration::from_millis(150));
    let before = look(window);
    let sent = desktop.send_keys(window, "ctrl+v");
    // Программа читает буфер сама и не сразу: возвращать прежнее раньше нельзя.
    pause(Duration::from_millis(1500));
    let check = || seen(before.as_ref(), look(window).as_ref());
    let mut found = check();
    // Тяжёлой программе даём ещё немного, пока буфер наш.
    for _ in 0..3 {
        if found != Seen::No || sent.is_err() {
            break;
        }
        pause(Duration::from_millis(500));
        found = check();
    }
    // Прежнего текста нет (там была картинка или пусто) — возвращать нечего.
    if let Some(text) = previous
        && (ours.is_none() || clip.sequence() == ours)
    {
        let _ = clip.set_text(&text);
    }
    sent.map(|()| found).map_err(|_| PasteError::Keys)
}

/// Имя файла из темы: буквы и цифры через дефис, не длиннее 40 символов.
fn slug(topic: &str) -> String {
    let words: Vec<&str> = topic
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let slug: String = words.join("-").to_lowercase().chars().take(40).collect();
    if slug.is_empty() {
        "risunok".to_owned()
    } else {
        slug
    }
}

/// Сохранить `<тема>-<время>.png` и `.svg` в папку `dir`; вернуть путь PNG. Чужое не
/// перезаписывается.
///
/// # Errors
/// Ошибка файловой системы.
pub fn save(dir: &Path, topic: &str, time: u64, svg: &str, png: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let new = |path: &Path| {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
    };
    let stem = format!("{}-{time}", slug(topic));
    for n in 0..20 {
        let name = if n == 0 {
            stem.clone()
        } else {
            format!("{stem}-{n}")
        };
        let path = dir.join(format!("{name}.png"));
        match new(&path) {
            Ok(mut file) => {
                file.write_all(png)?;
                new(&dir.join(format!("{name}.svg")))?.write_all(svg.as_bytes())?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paste_is_seen_only_when_the_window_really_changed() {
        let frame = |new: usize| WindowFrame {
            rect: alfred_desktop::UiRect {
                left: 0,
                top: 0,
                right: 100,
                bottom: 100,
            },
            width: 100,
            bgrx: (0..100 * 100)
                .flat_map(|i| [if i < new { 0 } else { 255 }; 4])
                .collect(),
        };
        let empty = frame(0);
        assert_eq!(seen(Some(&empty), Some(&frame(2000))), Seen::Yes);
        // Мигнул курсор: вставкой это не считается.
        assert_eq!(seen(Some(&empty), Some(&frame(20))), Seen::No);
        assert_eq!(seen(None, Some(&empty)), Seen::Unknown);
    }

    #[test]
    fn each_app_kind_gets_its_own_clipboard_formats() {
        let image = Image {
            width: 1,
            height: 1,
            png: Vec::new(),
            rgba: vec![0; 4],
        };
        let formats = |exe: &str, title: &str| {
            let kind = app_kind(exe, title);
            let c = Content::for_app(&kind, "<svg/>", &image);
            (
                kind.name,
                c.svg.is_some(),
                c.text.is_some(),
                c.image.is_some(),
            )
        };
        let got = |n: &str, s, t, i| (n.to_owned(), s, t, i);
        assert_eq!(formats("figma.exe", ""), got("Figma", true, true, false));
        assert_eq!(
            formats("chrome.exe", "Design – Figma"),
            got("Figma", true, true, false)
        );
        assert_eq!(
            formats("powerpnt.exe", ""),
            got("PowerPoint", true, false, true)
        );
        assert_eq!(formats("winword.exe", ""), got("Word", false, false, true));
        assert_eq!(
            formats("chrome.exe", "Почта"),
            got("Chrome", false, false, true)
        );
        // Незнакомая программа (и терминал) получает только картинку, без текста.
        assert_eq!(formats("cmd.exe", "figma"), got("cmd", false, false, true));
        assert!(window_is_app("figma", "chrome.exe", "x - Figma"));
        assert!(window_is_app("word", "winword.exe", ""));
        assert!(!window_is_app("figma", "chrome.exe", "Почта"));
    }
}
