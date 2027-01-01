//! Чистка личного из строк журнала: токены бота, почта, длинные числа (номера чатов, телефоны).
//! Тексты сообщений в журнал не пишутся вовсе; это второй рубеж на случай, если строка пришла
//! из чужой ошибки.

/// Слово, из которого состоят токены, почта и номера.
fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, ':' | '_' | '@' | '.' | '+' | '-')
}

fn classify(w: &str) -> Option<&'static str> {
    if w.contains('@') && w.contains('.') {
        return Some("<почта>");
    }
    if let Some((id, rest)) = w.split_once(':')
        && !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_digit())
        && rest.len() >= 20
    {
        return Some("<токен>");
    }
    let digits = w.bytes().filter(u8::is_ascii_digit).count();
    (digits >= 7).then_some("<число>")
}

/// Строка без личного.
#[must_use]
pub fn redact(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if !word.is_empty() {
            out.push_str(classify(word).unwrap_or(word));
            word.clear();
        }
    };
    for c in s.chars() {
        if is_word(c) {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// Начинается ли в позиции `i` путь: `C:\`, `C:/`, `\\сервер`, `file://`, `/home/`, `/Users/`.
fn path_starts(s: &str, i: usize) -> bool {
    let b = s.as_bytes();
    // Перед путём не бывает буквы или цифры: так «https://» остаётся ссылкой, а любой другой знак
    // (кавычка, скобка, «=») пути не прячет.
    if s[..i]
        .chars()
        .next_back()
        .is_some_and(char::is_alphanumeric)
    {
        return false;
    }
    let rest = &s[i..];
    let low = rest
        .get(..8)
        .map_or_else(String::new, str::to_ascii_lowercase);
    (b.len() >= i + 3
        && b[i].is_ascii_alphabetic()
        && b[i + 1] == b':'
        && matches!(b[i + 2], b'\\' | b'/'))
        || rest.starts_with("\\\\")
        || low.starts_with("file://")
        || low.starts_with("/users/")
        || low.starts_with("/home/")
}

/// Конец пути, начатого в `start`: путь может содержать пробелы (папка «Иван Петров»), поэтому он
/// идёт до слова с расширением (имя файла), до кавычки или скобки, иначе до конца строки.
fn path_end(line: &str, start: usize) -> usize {
    let mut word_start = start;
    for (off, c) in line[start..].char_indices() {
        let at = start + off;
        if matches!(c, '"' | '»' | '>' | ')' | ']' | '|') {
            return at;
        }
        if c == ' ' {
            if has_extension(&line[word_start..at]) {
                return at;
            }
            word_start = at + 1;
        }
    }
    line.len()
}

/// Слово оканчивается расширением файла: `.pdf`, `.docx,`.
fn has_extension(w: &str) -> bool {
    let w = w.trim_end_matches(['.', ',', ';', ':', '!', '?']);
    w.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty()
            && !stem.ends_with(['\\', '/'])
            && (1..=5).contains(&ext.len())
            && ext.chars().all(|c| c.is_ascii_alphanumeric())
    })
}

/// Последнее имя пути. Папка сразу после `Users` или `home` названа именем человека, поэтому
/// вместо неё общие слова.
fn last_name(path: &str) -> &str {
    let mut parts = path.rsplit(['\\', '/']).filter(|p| !p.is_empty());
    let last = parts.next().unwrap_or("");
    if parts
        .next()
        .is_some_and(|p| p.eq_ignore_ascii_case("users") || p.eq_ignore_ascii_case("home"))
    {
        "папка пользователя"
    } else {
        last
    }
}

/// Пути в тексте ответа заменяются именами файлов: полный путь выдал бы имя пользователя и
/// устройство папок. Путь берётся целиком, с пробелами в названиях папок и с `file:///`.
#[must_use]
pub fn names_only(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut first = true;
    for line in s.split('\n') {
        if !first {
            out.push('\n');
        }
        first = false;
        let mut i = 0;
        while i < line.len() {
            if line.is_char_boundary(i) && path_starts(line, i) {
                let end = path_end(line, i);
                let span = line[i..end].trim_end_matches(['.', ',', ';', ':', '!', '?']);
                out.push_str(last_name(span));
                i += span.len();
            } else {
                let c = line[i..].chars().next().map_or(1, char::len_utf8);
                out.push_str(&line[i..i + c]);
                i += c;
            }
        }
    }
    out
}

/// Всё, что можно отправлять в чат: пути сокращены до имён, личное закрыто.
#[must_use]
pub fn reply_safe(s: &str) -> String {
    redact(&names_only(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_keep_file_names_not_paths_and_hide_token() {
        let s = reply_safe(
            "Нашёл C:\\Users\\ivan\\Documents\\отчёт.pdf и D:/tmp/x.txt, токен 123456789:AAH_abcdefghijklmnopqrstuvwxyz",
        );
        assert!(s.contains("отчёт.pdf") && s.contains("x.txt"), "{s}");
        assert!(
            !s.contains("ivan") && !s.contains("Users") && !s.contains("AAH"),
            "{s}"
        );
        assert_eq!(
            reply_safe("Готово.\nВторая строка"),
            "Готово.\nВторая строка"
        );
        assert_eq!(
            reply_safe("https://example.com/a/b"),
            "https://example.com/a/b"
        );
    }

    #[test]
    fn whole_path_with_spaces_and_file_urls_is_cut_to_the_name() {
        let s = names_only("Лежит в C:\\Users\\Иван Петров\\Мои документы\\отчёт за год.pdf, всё.");
        assert_eq!(s, "Лежит в отчёт за год.pdf, всё.", "{s}");
        let s = names_only("файл file:///C:/Users/Ivan%20Petrov/Desktop/a.txt открыт");
        assert_eq!(s, "файл a.txt открыт", "{s}");
        let s = names_only("папка \"C:\\Users\\Anna Lee\\Pictures\" пуста");
        assert_eq!(s, "папка \"Pictures\" пуста", "{s}");
        let s = names_only("\\\\server\\share\\Мой папка\\f.docx");
        assert_eq!(s, "f.docx", "{s}");
        let s = names_only("Открыл «C:\\Users\\Иван Петров\\Documents\\отчёт.pdf»");
        assert_eq!(s, "Открыл «отчёт.pdf»");
        assert_eq!(names_only("dir=`/home/ivan/a.txt`"), "dir=`a.txt`");
        assert_eq!(names_only("C:\\Users\\ivan"), "папка пользователя");
        for bad in ["Ivan", "Петров", "Users", "Anna"] {
            assert!(
                !names_only("C:\\Users\\Ivan\\Петров Иван\\x").contains(bad),
                "{bad}"
            );
        }
    }

    #[test]
    fn masks_token_mail_and_long_numbers_only() {
        let s = redact(
            "ошибка 123456789:AAH_abcdefghijklmnopqrstuvwxyz у a.b@mail.com чат 987654321, код 502, 2026-12-21",
        );
        assert!(!s.contains("AAH") && !s.contains("mail.com") && !s.contains("987654321"));
        assert!(s.contains("код 502"));
        assert!(s.contains("<токен>") && s.contains("<почта>") && s.contains("<число>"));
    }
}
