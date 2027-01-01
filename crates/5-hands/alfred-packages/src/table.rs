//! Таблица, которую печатает `winget search`.
//!
//! Заголовки переведены на язык Windows, поэтому столбцы узнаются по месту: строка заголовков
//! стоит прямо над чертой из дефисов. Старые версии обрезают длинные клетки многоточием.

use alfred_domain::PackSource;

/// Строка таблицы.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    /// Название программы.
    pub(crate) name: String,
    /// Номер пакета.
    pub(crate) id: String,
    /// Номер обрезан таблицей: видно лишь его начало.
    pub(crate) cut: bool,
    /// По какому слову нашлось, если не по имени и номеру: «Moniker: vlc».
    pub(crate) by: Option<String>,
}

/// «Издатель:» на языках, на которые переведён `winget` (`ShowLabelPublisher` в его `winget.resw`).
const PUBLISHER: &[&str] = &[
    "Publisher:",
    "Publisher :",
    "Издатель:",
    "Herausgeber:",
    "Editor:",
    "Editore:",
    "Fornecedor:",
    "公開元:",
    "게시자:",
    "发布者:",
    "發行者:",
];

/// Издатель со страницы `winget show`.
pub(crate) fn publisher(text: &str) -> Option<&str> {
    text.lines()
        .map(|l| l.rsplit('\r').next().unwrap_or(l))
        .find_map(|l| PUBLISHER.iter().find_map(|p| l.strip_prefix(p)))
        .map(str::trim)
        .filter(|name| !name.is_empty())
}

/// Похоже ли на номер пакета этого источника.
#[must_use]
pub fn is_id(id: &str, source: PackSource) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric();
    match source {
        PackSource::Winget => {
            id.len() <= 128
                && id.starts_with(plain)
                && id.contains('.')
                && id.chars().all(|c| plain(c) || "._+-".contains(c))
        }
        // Имя записи придумал установщик: лишь бы не сошло за ключ команды.
        PackSource::Listed => {
            !id.is_empty() && !id.starts_with('-') && !id.chars().any(char::is_control)
        }
        // Семейство пакета: `Имя_` и тринадцать знаков издателя.
        PackSource::Packaged => id.rsplit_once('_').is_some_and(|(name, by)| {
            name.starts_with(plain)
                && name.chars().all(|c| plain(c) || ".-".contains(c))
                && by.len() == 13
                && by.chars().all(plain)
        }),
        PackSource::Store => (10..=16).contains(&id.len()) && id.chars().all(plain),
    }
}

/// Сколько мест на экране занимает знак: иероглифы и слоги вдвое шире.
fn width(c: char) -> usize {
    match u32::from(c) {
        0x1100..=0x115F
        | 0x2E80..=0xA4CF
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE6F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1FAFF
        | 0x20000..=0x3FFFD => 2,
        _ => 1,
    }
}

/// Кусок строки между местами экрана `from` и `to`.
fn cell(line: &str, from: usize, to: usize) -> &str {
    let mut at = 0;
    let mut start = line.len();
    let mut end = line.len();
    for (i, c) in line.char_indices() {
        if at >= from && start == line.len() {
            start = i;
        }
        if at >= to {
            end = i;
            break;
        }
        at += width(c);
    }
    line.get(start..end).unwrap_or("").trim()
}

/// Места, с которых начинаются слова заголовка.
fn starts(header: &str) -> Vec<usize> {
    let (mut at, mut gap, mut out) = (0, true, Vec::new());
    for c in header.chars() {
        if gap && c != ' ' {
            out.push(at);
        }
        gap = c == ' ';
        at += width(c);
    }
    out
}

/// Строки таблицы; чего не понять, то пропускается.
pub(crate) fn rows(text: &str, source: PackSource) -> Vec<Row> {
    // Старые версии рисуют ожидание поверх строки: в силе то, что после последнего возврата.
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .map(|l| l.rsplit('\r').next().unwrap_or(l))
        .collect();
    let Some(rule) = lines
        .iter()
        .position(|l| l.len() > 9 && l.bytes().all(|b| b == b'-'))
    else {
        return Vec::new();
    };
    let columns = starts(rule.checked_sub(1).map_or("", |i| lines[i]));
    let [_, id, version, rest @ ..] = &columns[..] else {
        return Vec::new();
    };
    let by = rest.first().copied();
    lines[rule + 1..]
        .iter()
        .filter_map(|line| {
            let number = cell(line, *id, *version);
            let whole = number.trim_end_matches('…');
            let row = Row {
                name: cell(line, 0, *id).to_owned(),
                id: whole.to_owned(),
                cut: whole != number,
                by: by
                    .map(|at| cell(line, at, usize::MAX))
                    .filter(|s| s.contains(": "))
                    .map(str::to_owned),
            };
            (!row.name.is_empty() && is_id(&row.id, source)).then_some(row)
        })
        .collect()
}
