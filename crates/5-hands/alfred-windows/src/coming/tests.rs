//! Какое окно открыла Windows. Номер окна в проверках это и есть его дескриптор.

use super::{Mark, Shown};

fn shown(all: &[(u64, &str, &str)]) -> Vec<Shown> {
    let one = |&(handle, title, exe): &(u64, &str, &str)| Shown {
        handle,
        title: title.to_owned(),
        exe: exe.to_owned(),
        personal: ["chrome.exe", "telegram.exe"].contains(&exe),
    };
    all.iter().map(one).collect()
}

fn mark(exe: &str, file: &str) -> Mark {
    let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    Mark {
        exe: some(exe),
        file: some(file),
    }
}

const PAD: (u64, &str, &str) = (1, "Письмо - Блокнот", "notepad.exe");
const CHROME: (u64, &str, &str) = (2, "Мост - Google Chrome", "chrome.exe");
const CHAT: (u64, &str, &str) = (3, "Telegram (1)", "telegram.exe");

/// Окно новое или сменило вкладку: его видно сразу, ждать не надо.
#[test]
fn the_window_that_came_is_found_at_once() {
    let had = shown(&[PAD, CHROME]);
    let chrome = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
    for (exe, file, new) in [
        // Вкладка в работающем браузере, новое окно браузера.
        (chrome, "", (2, "Река - Google Chrome", "chrome.exe")),
        (chrome, "", (7, "Река - Google Chrome", "chrome.exe")),
        // Папка, настройки, файл, картинка в просмотрщике, пакет программ с пускателем.
        (
            "explorer.exe",
            "",
            (7, "Загрузки – Проводник", "explorer.exe"),
        ),
        (
            "SystemSettings.exe",
            "",
            (7, "Параметры", "systemsettings.exe"),
        ),
        (
            "notepad.exe",
            "план.txt",
            (7, "план – Блокнот", "notepad.exe"),
        ),
        ("soffice.exe", "план.odt", (7, "LibreOffice", "soffice.bin")),
        ("", "план.txt", (7, "план.txt - Code", "code.exe")),
        // PDF в браузере: вкладку он называет по документу, а не по файлу.
        (chrome, "счёт.pdf", (2, "Rechnung 12", "chrome.exe")),
    ] {
        let mut now = vec![PAD, new];
        if new.0 != CHROME.0 {
            now.push(CHROME);
        }
        let found = mark(exe, file).window(&had, &shown(&now), false);
        assert_eq!(found, Some(new.0), "{exe} {file} {new:?}");
    }
}

/// Чужие окна меняются и сами: ни сразу, ни потом они не выводятся.
#[test]
fn other_windows_are_never_taken_for_the_opened_one() {
    let had = shown(&[PAD, CHROME]);
    let other = [
        (1, "*Письмо - Блокнот", "notepad.exe"),
        (2, "(1) Мост - Google Chrome", "chrome.exe"),
        CHAT,
    ];
    for (exe, file) in [
        ("msedge.exe", ""),
        ("explorer.exe", ""),
        ("winword.exe", "план.docx"),
        ("", "план.docx"),
    ] {
        for late in [false, true] {
            let found = mark(exe, file).window(&had, &shown(&other), late);
            assert_eq!(found, None, "{exe} {file} поздно: {late}");
        }
    }
    // Другой документ той же программы, пока открывается наш.
    let word = shown(&[PAD, (5, "Отчёт - Word", "winword.exe")]);
    let saved = shown(&[PAD, (5, "Отчёт 2 - Word", "winword.exe")]);
    let plan = mark("winword.exe", "план.docx");
    assert_eq!(plan.window(&word, &saved, true), None);
}

/// Ничего не сменилось: открыли то, что уже открыто. Окно берётся, только если оно одно такое.
#[test]
fn what_was_already_open_is_found_after_a_while() {
    let two = (4, "Река - Google Chrome", "chrome.exe");
    let plan = (5, "план.docx - Word", "winword.exe");
    let photo = (6, "Фотографии", "photos.exe");
    for (exe, file, had, new, found) in [
        ("chrome.exe", "", vec![PAD, CHROME], None, Some(2)),
        ("chrome.exe", "", vec![PAD, CHROME, two], None, None),
        ("winword.exe", "план.docx", vec![PAD, plan], None, Some(5)),
        // Windows назвала одну программу, а файл показала другая, без его имени.
        ("", "фото.jpg", vec![PAD], Some(photo), Some(6)),
        ("", "фото.jpg", vec![PAD], Some(CHAT), None),
    ] {
        let now: Vec<_> = had.iter().copied().chain(new).collect();
        let mark = mark(exe, file);
        let look = |late| mark.window(&shown(&had), &shown(&now), late);
        assert_eq!((look(false), look(true)), (None, found), "{exe} {file}");
    }
}
