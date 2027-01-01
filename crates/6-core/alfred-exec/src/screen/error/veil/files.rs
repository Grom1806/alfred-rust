//! Личное в путях и названиях: папка пользователя и имя его документа.
//!
//! Имена программ, библиотек и всего из папок Windows остаются: по ним объясняют ошибку.

/// Документы, снимки, записи и архивы хозяина. Программы и настройки сюда не входят.
const PERSONAL: &[&str] = &[
    "doc", "docx", "docm", "rtf", "odt", "pdf", "xls", "xlsx", "xlsm", "xlsb", "csv", "ods", "ppt",
    "pptx", "pptm", "odp", "txt", "md", "jpg", "jpeg", "png", "heic", "gif", "bmp", "webp", "tif",
    "tiff", "mp3", "m4a", "wav", "ogg", "flac", "mp4", "mov", "mkv", "avi", "zip", "rar", "7z",
    "psd", "ai", "cdr", "dwg", "vsdx", "eml", "msg", "pst", "epub", "fb2",
];
/// Папки, где личного не бывает.
const SYSTEM: &[&str] = &["\\windows\\", "\\program files", "\\programdata\\"];
const HOMES: &[&str] = &[
    "\\users\\",
    "/users/",
    "\\documents and settings\\",
    "/home/",
];
/// Общие папки: имени хозяина в них нет.
const SHARED: &[&str] = &["public", "default", "all users"];
/// Чего в имени файла Windows не бывает, и кавычки.
const BREAKS: &[char] = &[
    '\n', ':', '*', '?', '"', '<', '>', '|', '«', '»', '“', '”', '„',
];

/// Слова самой ошибки вокруг имени файла, начала слов.
const TALK: &[&str] = &[
    "невозможн",
    "может",
    "могу",
    "возможно",
    "нельзя",
    "удалось",
    "удаётся",
    "удается",
    "удалени",
    "удалить",
    "попытк",
    "откры",
    "сохран",
    "запис",
    "прочит",
    "чтени",
    "найти",
    "найден",
    "загруз",
    "печат",
    "копиров",
    "скопир",
    "перемес",
    "переимен",
    "создат",
    "создан",
    "файл",
    "документ",
    "изображени",
    "архив",
    "доступ",
    "отказан",
    "ошибк",
    "недоступ",
    "повреж",
    "существ",
    "занят",
    "использ",
    "програм",
    "word",
    "excel",
    "powerpoint",
    "microsoft",
    "office",
    "acrobat",
    "reader",
    "windows",
    "cannot",
    "could",
    "unable",
    "failed",
    "error",
    "open",
    "save",
    "saving",
    "read",
    "write",
    "find",
    "found",
    "load",
    "delete",
    "access",
    "denied",
    "file",
    "document",
    "workbook",
    "while",
    "datei",
    "kann",
    "konnte",
    "nicht",
    "geöffnet",
    "fehler",
    "zugriff",
];
/// То же целыми словами.
const TALK_WORDS: &[&str] = &[
    "не", "при", "код", "в", "к", "из", "с", "для", "на", "и", "или", "уже", "can't", "couldn't",
    "can", "not", "to", "the", "is", "was", "code", "die", "der", "das", "auf",
];

/// Текст без имён папок пользователя и личных файлов.
pub(super) fn hide(text: &str) -> String {
    let lines: Vec<String> = text.split('\n').map(documents).collect();
    homes(&lines.join("\n"))
}

/// Слово говорит об ошибке, а не принадлежит имени.
fn talk(word: &str, after_talk: bool) -> bool {
    let low = word
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    TALK_WORDS.contains(&&*low)
        || TALK.iter().any(|s| low.starts_with(s))
        || low.starts_with("0x")
        // «Ошибка 1603 …»; «2024 отчёт» это уже имя.
        || after_talk && !low.is_empty() && low.bytes().all(|b| b.is_ascii_digit())
}

/// Строка, где вместо личного файла стоит «файл .docx».
fn documents(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut done = 0;
    for (dot, _) in line.match_indices('.') {
        let Some(ext) = personal(line, dot).filter(|_| dot >= done) else {
            continue;
        };
        let start = name_start(line, done, dot);
        let path = line[start..dot].to_lowercase().replace('/', "\\");
        if path.ends_with(['*', ' ']) || path.is_empty() || SYSTEM.iter().any(|s| path.contains(s))
        {
            continue;
        }
        out.push_str(&line[done..start]);
        // «при записи файла .zip»: слово уже сказано.
        let named = out.split_whitespace().next_back();
        if !named.is_some_and(|w| w.to_lowercase().starts_with("файл")) {
            out.push_str("файл ");
        }
        out.push('.');
        out.push_str(&ext);
        done = dot + 1 + ext.len();
    }
    out.push_str(&line[done..]);
    out
}

/// Расширение личного файла после этой точки. «Отчёт.docx.exe» это программа.
fn personal(line: &str, dot: usize) -> Option<String> {
    let rest = &line[dot + 1..];
    let end = rest
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(rest.len());
    let (ext, after) = rest.split_at(end);
    let more = after
        .strip_prefix(['.', '\\', '/', '_', '-'])
        .is_some_and(|a| a.starts_with(char::is_alphanumeric))
        || after.starts_with(char::is_alphanumeric);
    let ext = ext.to_ascii_lowercase();
    (!more && PERSONAL.contains(&&*ext)).then_some(ext)
}

/// Где начинается имя или путь, который кончается точкой `dot`. Граница бывает не видна, и тогда
/// лучше закрыть лишнее слово, чем показать половину имени.
fn name_start(line: &str, done: usize, dot: usize) -> usize {
    let mut from = opened(line, done, dot);
    if let Some(at) = path_start(&line[from..dot]) {
        return from + at;
    }
    let part = &line[from..dot];
    let colon = part.rfind(": ").map(|i| i + 2);
    // «… закончено. Отчёт.docx», но не «Иванов И. И. отчёт.docx».
    let phrase = part.match_indices(". ").filter(|(i, _)| {
        let word = part[..*i].rsplit(char::is_whitespace).next();
        word.is_some_and(|w| w.chars().count() > 2)
    });
    let phrase = phrase.last().map(|(i, _)| i + 2);
    from += colon.max(phrase).unwrap_or(0);
    let mut said = false;
    loop {
        let rest = &line[from..dot];
        let skipped = rest.len() - rest.trim_start().len();
        from += skipped;
        let rest = rest.trim_start();
        match rest.find(char::is_whitespace) {
            Some(end) if talk(&rest[..end], said) => {
                said = true;
                from += end;
            }
            _ => return from,
        }
    }
}

/// Место сразу за последней кавычкой или скобкой, которая до `dot` не закрылась.
fn opened(line: &str, done: usize, dot: usize) -> usize {
    let mut open: Vec<(char, usize)> = Vec::new();
    for (i, c) in line[done..dot].char_indices() {
        let next = done + i + c.len_utf8();
        let closes = open.last().is_some_and(|(o, _)| *o == c);
        match c {
            '»' | '”' | ')' | ']' | '"' | '\'' if closes => {
                open.pop();
            }
            '«' => open.push(('»', next)),
            '“' | '„' => open.push(('”', next)),
            '(' => open.push((')', next)),
            '[' => open.push((']', next)),
            '"' => open.push(('"', next)),
            // Апостроф внутри слова («can't») кавычкой не бывает.
            '\'' if !line[..done + i].ends_with(char::is_alphanumeric) => {
                open.push(('\'', next));
            }
            // Кнопки окна перечислены через черту.
            '|' => open.push(('|', next)),
            _ => {}
        }
    }
    open.last().map_or(done, |(_, at)| *at)
}

/// Начало последнего полного пути: «C:\…», «\\сервер\…», «https://…».
fn path_start(part: &str) -> Option<usize> {
    let mut drives = part.char_indices().filter(|(i, c)| {
        let rest = &part[i + c.len_utf8()..];
        let first = !part[..*i].ends_with(char::is_alphanumeric);
        first && c.is_ascii_alphabetic() && (rest.starts_with(":\\") || rest.starts_with(":/"))
    });
    let drive = drives.next_back().map(|(i, _)| i);
    let link = part.find("://").map(|i| {
        let word = part[..i].rfind(|c: char| !c.is_ascii_alphanumeric());
        word.map_or(0, |w| {
            w + part[w..].chars().next().map_or(1, char::len_utf8)
        })
    });
    drive.max(link).or_else(|| part.find("\\\\"))
}

/// Точки на месте имени папки пользователя, целиком: «C:\Users\Иван Петров\».
fn homes(text: &str) -> String {
    let low = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    let next = |from: usize| {
        let found = HOMES
            .iter()
            .filter_map(|h| low[from..].find(h).map(|i| from + i + h.len()));
        found.min()
    };
    while let Some(from) = next(done) {
        let rest = &text[from..];
        let limit = rest.find(BREAKS).unwrap_or(rest.len());
        let len = rest[..limit]
            .find(['\\', '/'])
            .unwrap_or_else(|| bare_name(&rest[..limit]));
        out.push_str(&text[done..from]);
        if SHARED.contains(&&low[from..from + len]) {
            out.push_str(&rest[..len]);
        } else {
            out.push_str("•••");
        }
        done = from + len;
    }
    out.push_str(&text[done..]);
    out
}

/// Длина имени, за которым нет косой черты: до слов самой ошибки или знака препинания.
fn bare_name(rest: &str) -> usize {
    let mut end = 0;
    for piece in rest.split_inclusive(char::is_whitespace) {
        let word = piece.trim_end();
        if end > 0 && (talk(word, true) || !word.starts_with(char::is_alphanumeric)) {
            break;
        }
        end += piece.len();
        if word.ends_with(['.', ',', ';', ')', '!']) {
            break;
        }
    }
    rest[..end]
        .trim_end_matches(|c: char| c.is_whitespace() || ".,;)!".contains(c))
        .len()
}
