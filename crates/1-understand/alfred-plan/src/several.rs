//! Одна строка мозга, а шагов или строк текста в ней несколько: «key down 3», пункт списка под
//! `type`, `\n` внутри набора. Каждый шаг выходит отсюда обычной строкой протокола и проходит те же
//! проверки, что и написанный отдельно.

/// Больше нажатий из одной строки не выходит: дальше мозгу пора посмотреть на экран.
const MAX_PRESSES: usize = 20;

/// Имена папок и команды `LaTeX` на «n»: `\n` перед ними не новая строка («src\new», «\nabla»).
const NAMES: [&str; 20] = [
    "nabla",
    "name",
    "ne",
    "neg",
    "neq",
    "net",
    "new",
    "newcommand",
    "newline",
    "newpage",
    "next",
    "node",
    "nodes",
    "not",
    "note",
    "notes",
    "notin",
    "npm",
    "nu",
    "nuget",
];

/// Строки, на которые раскладывается `line`; почти всегда она сама.
pub(crate) fn steps(line: &str) -> Vec<Box<str>> {
    line.split_once(char::is_whitespace)
        .filter(|(word, _)| word.eq_ignore_ascii_case("key"))
        .and_then(|(_, keys)| presses(keys))
        .unwrap_or_else(|| vec![line.into()])
}

/// «down 3», «down x3», «end, enter»: по строке на каждое нажатие. `None`: клавиша одна или их
/// слишком много. Нет в списке хоть одной, значит, не нажимается ни одна.
fn presses(keys: &str) -> Option<Vec<Box<str>>> {
    let keys = keys
        .to_lowercase()
        .replace("page up", "pageup")
        .replace("page down", "pagedown");
    // «ctrl + a»: пробел у плюса клавиш не разделяет.
    let keys = keys.split('+').map(str::trim).collect::<Vec<_>>().join("+");
    let parts: Vec<&str> = keys
        .split([' ', ',', ';', '(', ')', '*', '×'])
        .filter(|p| !matches!(*p, "" | "x" | "time" | "times" | "then" | "and" | "arrow"))
        .collect();
    if parts.len() < 2 {
        return None;
    }
    let mut out: Vec<Box<str>> = Vec::new();
    for part in parts {
        let count = part.trim_matches('x').parse::<usize>().ok();
        match (count, out.last().cloned()) {
            (Some(n @ 1..=MAX_PRESSES), Some(last)) => {
                out.extend(std::iter::repeat_n(last, n - 1));
            }
            _ => out.push(crate::notation::key_line(part)?.into()),
        }
        if out.len() > MAX_PRESSES {
            return None;
        }
    }
    Some(out)
}

/// Пункт списка без маркера: «- хлеб», «1. Купить молоко». `None`: это не пункт («1.5 литра»,
/// «2026 год», «---»).
pub(crate) fn item(line: &str) -> Option<&str> {
    let digits = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let inside = if digits.len() < line.len() {
        digits.strip_prefix(['.', ')'])
    } else {
        line.strip_prefix("[ ]")
            .or_else(|| line.strip_prefix(['-', '*', '•', '–', '—', '☐']))
    }?;
    inside
        .starts_with(char::is_whitespace)
        .then(|| inside.trim_start())
}

/// Команда, которую мозг записал пунктом списка: «- copy», «1. open notepad». Команды пишутся
/// строчной латиницей, поэтому «- нажми Сохранить» и «- Open the door» это слова, а не команды.
pub(crate) fn command(inside: &str) -> Option<String> {
    let (word, rest) = inside
        .split_once(char::is_whitespace)
        .map_or((inside, ""), |(w, r)| (w, r.trim_start()));
    if !word.starts_with(|c: char| c.is_ascii_lowercase()) {
        return None;
    }
    match word {
        "launch" | "start" if !rest.is_empty() => Some(format!("open {rest}")),
        "quit" if !rest.is_empty() => Some(format!("close {rest}")),
        "copy" | "cut" | "paste" | "save" | "redo" if rest.is_empty() => {
            Some(format!("cmd {word}"))
        }
        "say" | "look" | "done" => Some(inside.to_owned()),
        _ => crate::is_command(inside).then(|| inside.to_owned()),
    }
}

/// Текст для набора: `\n` мозга становится новой строкой, а в пути, в `LaTeX` и внутри строки кода
/// остаётся как написан. `told`: здесь протокол всегда обещал новую строку, и в сомнении это она.
pub(crate) fn real_lines(text: &str, told: bool) -> String {
    let (typed, sure, unclear) = convert(text, told);
    // «docs\nina» и «hello\nworld» с виду одинаковы. Один такой остаётся знаками, а рядом с другими
    // новыми строками и он новая строка.
    if told || unclear == 0 || sure + unclear < 2 {
        return typed;
    }
    convert(text, true).0
}

/// Текст с новыми строками, сколько их в нём точно и сколько мест, где этого не видно; `unsure`:
/// что делать с такими.
fn convert(text: &str, unsure: bool) -> (String, usize, usize) {
    let mut out = String::with_capacity(text.len());
    let (mut sure, mut unclear) = (0, 0);
    let mut rest = text;
    while let Some((piece, after)) = rest.split_once("\\n") {
        out.push_str(piece);
        let verdict = breaks(&out, after);
        sure += usize::from(verdict == Some(true));
        unclear += usize::from(verdict.is_none());
        out.push_str(if verdict.unwrap_or(unsure) {
            "\n"
        } else {
            "\\n"
        });
        rest = after;
    }
    out.push_str(rest);
    (out, sure, unclear)
}

/// Новая ли строка начинается между `before` и `after`. `None`: по ним не видно.
fn breaks(before: &str, after: &str) -> Option<bool> {
    if before.ends_with('\\') || in_code(before, after) {
        return Some(false);
    }
    if !after.starts_with(|c: char| c.is_ascii_lowercase()) {
        return Some(true);
    }
    let end = after.find(|c: char| !c.is_ascii_alphanumeric() && c != '-');
    let word = &after[..end.unwrap_or(after.len())];
    if has_path(before) || NAMES.iter().any(|name| name[1..] == *word) {
        return Some(false);
    }
    // «Müller,\nich» это новая строка, «src\navbar» может быть и путём.
    (!before.ends_with(|c: char| c.is_ascii_alphanumeric())).then_some(true)
}

/// Начат ли в последней строке `before` полный путь: «C:\Program Files», «\\server», «%TEMP%».
fn has_path(before: &str) -> bool {
    let line = before.rsplit('\n').next().unwrap_or_default();
    line.split(|c: char| c.is_whitespace() || "\"'`«“(=".contains(c))
        .any(|word| {
            let root = word.split('\\').next().unwrap_or_default();
            let drive = root
                .strip_suffix(':')
                .is_some_and(|d| d.len() == 1 && d.starts_with(|c: char| c.is_ascii_alphabetic()));
            let variable = root.len() > 2 && root.starts_with('%') && root.ends_with('%');
            drive || variable || word.starts_with("\\\\") || matches!(root, "." | ".." | "~")
        })
}

/// Внутри ли строки кода это место: `print("а\nб")`. Речь в кавычках и апостроф в слове («don't»)
/// сюда не входят: строка кода открывается после скобки, «=», «+» или запятой в скобках.
fn in_code(before: &str, after: &str) -> bool {
    const QUOTES: [char; 3] = ['"', '\'', '`'];
    // `case '\n':`, `"\n".join`: кавычки открылись и закрылись вокруг одного переноса. В речи до
    // закрытой кавычки стоят слова: `"да"\n"нет"`.
    let alone = |q: char| {
        let lead = before.strip_suffix(q).filter(|_| after.starts_with(q));
        lead.is_some_and(|l| l.is_empty() || l.ends_with([' ', '(', '[', '{', '=', '+', ',']))
    };
    if QUOTES.into_iter().any(alone) {
        return true;
    }
    let mut open = None;
    let mut depth = 0_usize;
    for (at, c) in before.char_indices() {
        let lead = &before[..at];
        match (open, c) {
            (Some(q), _) => {
                if c == q && !lead.ends_with('\\') {
                    open = None;
                }
            }
            (None, '(' | '[' | '{') => depth += 1,
            (None, ')' | ']' | '}') => depth = depth.saturating_sub(1),
            (None, _) if QUOTES.contains(&c) => {
                // f"…" и r'…': буква перед кавычкой тоже часть строки.
                let lead = lead.trim_end_matches(['f', 'r', 'b', 'u']).trim_end();
                let starts = lead.ends_with(['(', '[', '{', '=', '+'])
                    || depth > 0 && lead.ends_with([',', ':']);
                open = starts.then_some(c);
            }
            _ => {}
        }
    }
    open.is_some_and(|q| after.contains(q))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_may_press_several_keys() {
        for (line, want) in [
            ("key down 3", &["key down"; 3][..]),
            ("key Down x3", &["key down"; 3]),
            ("key down (3 times)", &["key down"; 3]),
            ("key page down 2 times", &["key pagedown"; 2]),
            ("key down 1", &["key down"]),
            ("key end, enter", &["key end", "key enter"]),
            ("key ctrl + a, ctrl + c", &["key ctrl+a", "cmd copy"]),
            ("key down 20", &["key down"; 20]),
            // Одна клавиша, слишком много, не клавиши: строка как была.
            ("key ctrl + end", &["key ctrl + end"]),
            ("key down 21", &["key down 21"]),
            ("key 3", &["key 3"]),
            // Запрещённая рядом с разрешённой: не нажимается ничего.
            ("key ctrl+a, delete", &["key ctrl+a", "key delete"]),
            ("key ctrl+w 2", &["key ctrl+w 2"]),
            ("key alt+f9, enter", &["key alt+f9, enter"]),
            ("type down 3", &["type down 3"]),
        ] {
            let got = steps(line);
            assert_eq!(got.iter().map(|s| &**s).collect::<Vec<_>>(), want, "{line}");
        }
    }

    #[test]
    fn a_command_in_a_list_is_not_its_item() {
        for (line, want) in [
            ("- copy", Some("cmd copy")),
            ("- save", Some("cmd save")),
            ("- launch notepad", Some("open notepad")),
            ("1. press Сохранить", Some("press Сохранить")),
            ("- done", Some("done")),
            ("- нажми Сохранить", None),
            ("- copy keys", None),
            ("2) Open the door", None),
        ] {
            assert_eq!(item(line).and_then(command).as_deref(), want, "{line}");
        }
        for text in ["1.5 литра", "2026 год", "---", "-5", "Готово!"] {
            assert_eq!(item(text), None, "{text}");
        }
    }

    #[test]
    fn a_written_line_break_is_real_only_where_a_line_begins() {
        for (said, typed) in [
            ("Дела:\\n1. Хлеб\\n- сыр", "Дела:\n1. Хлеб\n- сыр"),
            ("привет\\nкак дела", "привет\nкак дела"),
            ("Hallo Müller,\\nich komme", "Hallo Müller,\nich komme"),
            (
                "der Hund\\ndie Katze\\ndas Haus",
                "der Hund\ndie Katze\ndas Haus",
            ),
            ("don't stop,\\nit's fine", "don't stop,\nit's fine"),
            ("Он сказал: \"Да,\\nиду\"", "Он сказал: \"Да,\nиду\""),
            ("\"да\"\\n\"нет\"", "\"да\"\n\"нет\""),
            ("путь C:\\Temp\\nдальше", "путь C:\\Temp\nдальше"),
        ] {
            assert_eq!(real_lines(said, false), typed, "{said}");
        }
        // Пути, формулы и строки кода не рвутся, и в файле тоже.
        for text in [
            "docs\\notes.txt",
            "src\\new",
            "C:\\new",
            "C:\\Program Files\\nodejs",
            "\\\\server\\nas",
            "\\nabla f = 0",
            "print(f\"Итого\\n{x}\")",
            "case '\\n':",
        ] {
            assert_eq!(real_lines(text, false), text);
            assert_eq!(real_lines(text, true), text);
        }
        // Одиночный между латинскими буквами с виду тоже путь, а в файле это новая строка.
        assert_eq!(real_lines("hello\\nworld", false), "hello\\nworld");
        assert_eq!(real_lines("hello\\nworld", true), "hello\nworld");
    }
}
