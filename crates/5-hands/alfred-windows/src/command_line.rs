//! Разбор команд запуска из реестра: какая программа запускается и с какими аргументами.
//! Только строки, без системы: проверяется тестами на любой ОС.

/// Программа и аргументы команды. Путь без кавычек может содержать пробелы: его конец — первое
/// `.exe`, за которым пробел или конец строки; без `.exe` программа — первое слово.
pub(crate) fn split(command: &str) -> Option<(&str, &str)> {
    let command = command.trim();
    let (program, args) = if let Some(rest) = command.strip_prefix('"') {
        rest.split_once('"')?
    } else {
        // Побайтовое приведение не сдвигает позиции, в отличие от `to_lowercase`.
        let lower = command.to_ascii_lowercase();
        let end = lower
            .match_indices(".exe")
            .map(|(at, ext)| at + ext.len())
            .find(|&end| lower[end..].chars().next().is_none_or(char::is_whitespace))
            // Кавычка раньше `.exe` значит, что это уже аргумент другой программы.
            .filter(|&end| !command[..end].contains('"'))
            .or_else(|| command.find(char::is_whitespace))
            .unwrap_or(command.len());
        command.split_at(end)
    };
    let program = program.trim();
    (!program.is_empty()).then_some((program, args.trim()))
}

/// Подставить `%ИМЯ%`. Неизвестное имя остаётся как есть: с ним путь просто не совпадёт.
pub(crate) fn expand(text: &str, var: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, tail)) = rest.split_once('%') {
        out.push_str(before);
        match tail.split_once('%') {
            Some((name, after)) if let Some(value) = var(name) => {
                out.push_str(&value);
                rest = after;
            }
            _ => {
                out.push('%');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Путь для сравнения: строчными, с обратными чертами, без приставки `\\?\`.
pub(crate) fn normalize(path: &str) -> String {
    let path = path.trim().replace('/', "\\").to_lowercase();
    match path.strip_prefix(r"\\?\") {
        Some(rest) => rest.to_owned(),
        None => path,
    }
}

/// Тот ли это файл. Оба пути уже после [`normalize`]. Полный путь сравнивается целиком, голое
/// имя (система найдёт его сама) — с именем файла; поиск подстроки спутал бы `word` и `password`.
pub(crate) fn same_program(program: &str, exe: &str) -> bool {
    if program.contains('\\') {
        return program == exe;
    }
    let name = exe.rsplit('\\').next().unwrap_or(exe);
    program == name || name.strip_suffix(".exe") == Some(program)
}

/// `глагол аргументы` без пути к программе.
pub(crate) fn switch(verb: &str, args: &str) -> Box<str> {
    let verb = verb.to_lowercase();
    if args.is_empty() {
        verb.into()
    } else {
        format!("{verb} {args}").into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"c:\program files\app\word.exe";

    fn runs(command: &str) -> bool {
        let var = |name: &str| (name == "ProgramFiles").then(|| r"C:\Program Files".to_owned());
        split(command)
            .is_some_and(|(program, _)| same_program(&normalize(&expand(program, var)), EXE))
    }

    #[test]
    fn recognises_only_this_program() {
        for good in [
            r#""C:\Program Files\App\WORD.EXE" /Automation"#,
            r"C:\Program Files\App\word.exe -Embedding",
            r#"%ProgramFiles%\App\word.exe "%1""#,
            r"\\?\C:/Program Files/App/word.exe",
            "word.exe %1",
            "word /n",
        ] {
            assert!(runs(good), "{good}");
        }
        for bad in [
            "password.exe",
            r"C:\Program Files\App\password.exe",
            r"C:\Other\word.exe",
            r#"cmd /c "C:\Program Files\App\word.exe""#,
            r"rundll32.exe C:\Program Files\App\word.exe",
            r#""C:\Program Files\App\word.exe"#,
            "",
        ] {
            assert!(!runs(bad), "{bad}");
        }
    }

    #[test]
    fn switch_keeps_arguments_without_program() {
        let (_, args) = split(r#""C:\a b\x.exe" /p "%1""#).unwrap_or_default();
        assert_eq!(&*switch("Print", args), r#"print /p "%1""#);
        assert_eq!(&*switch("open", ""), "open");
    }
}
