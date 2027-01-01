//! Чем открыть адрес в том же браузере, что впереди: сам его файл и его папка данных.
//!
//! Профиль внутри папки не называем. Процесс у браузера один на все профили, и в его строке запуска стоит
//! тот, с которого он начал, а не тот, что впереди. Без названного работающий браузер берёт последний
//! активный профиль, а это окно впереди.

/// Без этого флага адрес ушёл бы другому браузеру, со своей папкой данных.
const DATA: &str = "--user-data-dir=";
/// Браузером с этим флагом кто-то управляет, чаще всего сам Альфред: страницу хозяину показывать
/// не в нём.
const DRIVEN: &str = "--remote-debugging-";
/// «Firefox Setup 130.exe» зовётся как браузер, а запускать установщик ради страницы нельзя.
const INSTALLER: [&str; 3] = ["setup", "install", "update"];

/// Файл и доводы, с которыми работающий браузер `exe` откроет адрес у себя. `None`: это не браузер
/// или хозяин смотрит не в свой.
pub(crate) fn same_browser(exe: String, line: &str) -> Option<(String, Vec<String>)> {
    let args = arguments(line);
    let file = exe.rsplit('\\').next().unwrap_or(&exe).to_lowercase();
    if !alfred_domain::is_browser(&exe)
        || INSTALLER.iter().any(|w| file.contains(w))
        || args.iter().any(|a| a.starts_with(DRIVEN))
    {
        return None;
    }
    let own = args.into_iter().filter(|a| a.starts_with(DATA));
    Some((exe, own.collect()))
}

/// Довод, с которым браузер `exe` откроет адрес в новом окне, `private`: в частном. У семейства
/// Firefox черта одна, а частное окно каждый зовёт по-своему.
pub(crate) fn window_flag(exe: &str, private: bool) -> &'static str {
    const FIREFOX: [&str; 5] = ["firefox", "librewolf", "waterfox", "floorp", "zen"];
    let file = exe.rsplit('\\').next().unwrap_or(exe).to_lowercase();
    let is = |name: &str| file.starts_with(name);
    match (FIREFOX.iter().any(|f| is(f)), private) {
        (true, false) => "-new-window",
        (true, true) => "-private-window",
        (false, false) => "--new-window",
        (false, true) if is("msedge") => "--inprivate",
        (false, true) if is("opera") => "--private",
        (false, true) => "--incognito",
    }
}

/// Доводы из строки запуска по правилам самой Windows: кавычки держат пробелы, а косая черта
/// значит что-то только перед кавычкой.
fn arguments(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut word, mut quoted, mut begun, mut slashes) = (String::new(), false, false, 0usize);
    for c in line.chars() {
        if c == '\\' {
            slashes += 1;
            begun = true;
            continue;
        }
        if c == '"' {
            word.extend(std::iter::repeat_n('\\', slashes / 2));
            if slashes % 2 == 1 {
                word.push('"');
            } else {
                quoted = !quoted;
            }
            (slashes, begun) = (0, true);
            continue;
        }
        word.extend(std::iter::repeat_n('\\', slashes));
        slashes = 0;
        if c.is_whitespace() && !quoted {
            if begun {
                out.push(std::mem::take(&mut word));
            }
            begun = false;
        } else {
            word.push(c);
            begun = true;
        }
    }
    word.extend(std::iter::repeat_n('\\', slashes));
    if begun {
        out.push(word);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{same_browser, window_flag};

    const CHROME: &str = r"C:\Program Files\Google\Chrome\Application\chrome.exe";

    #[test]
    fn each_browser_has_its_own_private_window() {
        for (exe, plain, private) in [
            (CHROME, "--new-window", "--incognito"),
            (r"C:\e\msedge.exe", "--new-window", "--inprivate"),
            (r"C:\f\firefox.exe", "-new-window", "-private-window"),
        ] {
            assert_eq!(window_flag(exe, false), plain, "{exe}");
            assert_eq!(window_flag(exe, true), private, "{exe}");
        }
    }

    /// Адрес открывается в окне, на которое смотрит хозяин: ни профиль, с которого браузер начал, ни
    /// другие флаги того запуска с собой не берутся.
    #[test]
    fn the_address_goes_to_the_browser_in_front() {
        let run = |line: &str| same_browser(CHROME.to_owned(), line).map(|(_, args)| args);
        let plain = format!("\"{CHROME}\" --flag-switches-begin https://old.example/");
        assert_eq!(run(&plain), Some(vec![]));
        for line in [
            r#""chrome.exe" "--user-data-dir=C:\Мои данные\p\\" --profile-directory="Profile 2""#,
            r#"chrome.exe --user-data-dir="C:\Мои данные\p\\"   --no-first-run "--profile-directory=Profile 2""#,
        ] {
            let kept = r"--user-data-dir=C:\Мои данные\p\".to_owned();
            assert_eq!(run(line), Some(vec![kept]), "{line}");
        }
        assert_eq!(run("chrome.exe --remote-debugging-port=0"), None);
        for other in [r"C:\Windows\notepad.exe", r"C:\d\Firefox Setup 130.exe"] {
            assert_eq!(same_browser(other.to_owned(), "x"), None, "{other}");
        }
    }
}
