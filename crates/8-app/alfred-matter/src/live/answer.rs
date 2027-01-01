//! Ответ на листе: что в сказанном заголовок, что простой текст, а что пункты и шаги.
//!
//! Лист растёт вслед за речью, поэтому всё здесь решается по уже написанному: вид строки не должен
//! меняться, когда за ней приходят следующие.

use crate::scene::{Page, Row, RowKind, Tone};
use crate::script::breaks;

/// Длиннее этого на листе не показать.
const MOST: usize = 1000;
const MOST_LINES: usize = 20;
/// Длиннее этого заголовок не читается как заголовок.
const TITLE: usize = 90;

/// Лист со сказанным и его ширина; `None`, если показывать нечего.
pub(super) fn page_of(text: &str) -> Option<(Page, f32)> {
    sized(laid_out(text))
}

/// То же для слов собеседника. В разговоре заголовков нет: чаще всего он кончает вопросом, и
/// вопрос не должен быть мельче начала.
pub(super) fn spoken(text: &str) -> Option<(Page, f32)> {
    let text = tidy(text);
    let at = marks_from(&text);
    sized(Page {
        text: text[..at].trim_end().to_owned(),
        rows: rows_of(&text[at..]),
        tone: Tone::Spoken,
        grows: true,
        ..Page::default()
    })
}

fn sized(page: Page) -> Option<(Page, f32)> {
    if page.title.is_empty() && page.text.is_empty() && page.rows.is_empty() {
        return None;
    }
    let rows = page.rows.iter().map(|row| row.text.chars().count());
    let long = page.text.chars().count() + rows.sum::<usize>();
    // Длинный текст просит листа пошире, иначе он встаёт столбом.
    let wide = [(560, 600.0), (260, 480.0)];
    let wide = wide.into_iter().find(|(from, _)| long >= *from);
    Some((page, wide.map_or(380.0, |(_, wide)| wide)))
}

/// Разложить сказанное. Всё до первой отмеченной строки это заголовок и текст, дальше идут
/// оформленные строки.
fn laid_out(text: &str) -> Page {
    let text = tidy(text);
    // Первая строка «# …» это и есть заголовок листа.
    let first = text.lines().next().unwrap_or_default();
    if let Some(title) = heading(first) {
        return Page {
            title: title.to_owned(),
            rows: rows_of(&text[first.len()..]),
            grows: true,
            ..Page::default()
        };
    }
    let at = marks_from(&text);
    let mut page = opening(text[..at].trim_end());
    page.rows = rows_of(&text[at..]);
    page
}

/// Где начинается первая отмеченная строка; без неё это конец текста.
fn marks_from(text: &str) -> usize {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let bare = line.trim();
        // Значок в самом конце ещё ждёт своих слов: в простой текст он не попадает.
        let waits = at > 0 && at + line.len() == text.len() && is_bare(bare, 1);
        if waits || marked(bare, 1).is_some() {
            return at;
        }
        at += line.len();
    }
    text.len()
}

/// Оформленные строки. Номер шага принимается, только если он идёт по порядку: лист нумерует шаги
/// сам, и чужой номер он бы подменил.
fn rows_of(text: &str) -> Vec<Row> {
    let mut step = 1;
    let mut rows = Vec::new();
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let mut next = lines.next();
    while let Some(line) = next {
        next = lines.next();
        if next.is_none() && is_bare(line, step) {
            break;
        }
        let (kind, words) = marked(line, step).unwrap_or((RowKind::Text, line));
        match kind {
            RowKind::Head => step = 1,
            RowKind::Step => step += 1,
            _ => {}
        }
        rows.push(Row {
            kind,
            text: words.into(),
        });
    }
    rows
}

/// Чем отмечена строка и что в ней после отметки; `step`: какой номер шага сейчас по порядку.
fn marked(line: &str, step: usize) -> Option<(RowKind, &str)> {
    if let Some(title) = heading(line) {
        return Some((RowKind::Head, title));
    }
    if let Some(item) = line.strip_prefix("- ").or_else(|| line.strip_prefix("• ")) {
        return Some((RowKind::Item, item.trim_start()));
    }
    let rest = line.strip_prefix(&step.to_string())?;
    let rest = rest
        .strip_prefix(". ")
        .or_else(|| rest.strip_prefix(") "))?;
    Some((RowKind::Step, rest.trim_start()))
}

/// Слова заголовка после решёток.
fn heading(line: &str) -> Option<&str> {
    let title = line.trim_start_matches('#');
    let marks = line.len() - title.len();
    let title = title.strip_prefix(' ').filter(|_| (1..=3).contains(&marks));
    title.map(str::trim)
}

/// Одна отметка без слов.
fn is_bare(line: &str, step: usize) -> bool {
    let number = line.strip_suffix(['.', ')']);
    matches!(line, "-" | "•" | "#" | "##") || number == Some(step.to_string().as_str())
}

/// Начало листа: первая короткая мысль крупно, остальное обычно. Когда Альфред договаривает
/// дальше, уже написанное остаётся на местах.
fn opening(text: &str) -> Page {
    let at = first_thought(text).unwrap_or(text.len());
    let grows = true;
    if text[..at].chars().count() > TITLE {
        return Page {
            text: text.to_owned(),
            grows,
            ..Page::default()
        };
    }
    Page {
        title: bare(&text[..at]).to_owned(),
        text: text[at..].trim_start().to_owned(),
        grows,
        ..Page::default()
    }
}

/// Где кончается первая мысль: на переводе строки или на точке после целого слова, но не «т. д.».
fn first_thought(text: &str) -> Option<usize> {
    let line = text.find('\n');
    let mut word = 0;
    let mut marks = text.char_indices().peekable();
    let sentence = std::iter::from_fn(|| {
        let (at, mark) = marks.next()?;
        let next = marks.peek().map(|(_, next)| *next);
        let ends = match mark {
            '.' => word > 2,
            '!' | '?' | '…' => true,
            _ => false,
        };
        word = if mark.is_alphanumeric() { word + 1 } else { 0 };
        Some((ends && next.is_some_and(char::is_whitespace)).then_some(at + mark.len_utf8()))
    })
    .flatten()
    .next();
    [line, sentence].into_iter().flatten().min()
}

/// Заголовку точка в конце не нужна.
fn bare(title: &str) -> &str {
    let title = title.trim_end();
    title
        .strip_suffix('.')
        .filter(|rest| !rest.ends_with('.'))
        .unwrap_or(title)
}

/// Убрать невидимые знаки и пустые строки подряд, обрезать лишнее по целому слову.
fn tidy(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let lines = text.split(breaks).map(|line| {
        let seen = line.chars().map(|c| if c == '\t' { ' ' } else { c });
        seen.filter(|c| !c.is_control()).collect::<String>()
    });
    let mut out = String::new();
    let mut count = 0;
    for line in lines.map(|line| line.trim_end().to_owned()) {
        if line.is_empty() && (out.is_empty() || out.ends_with("\n\n")) {
            continue;
        }
        if count == MOST_LINES {
            out.push('…');
            break;
        }
        count += 1;
        out.push_str(&line);
        out.push('\n');
    }
    let out = out.trim_end();
    let Some((most, _)) = out.char_indices().nth(MOST - 1) else {
        return out.to_owned();
    };
    if out[most..].chars().count() == 1 {
        return out.to_owned();
    }
    let cut = out[..most].rfind(char::is_whitespace).unwrap_or(most);
    format!("{}…", out[..cut].trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_opens_with_the_first_thought() {
        let page = |text: &str| {
            let page = laid_out(text);
            (page.title, page.text)
        };
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(page("Готово."), pair("Готово", ""));
        assert_eq!(page("Удалить три файла?"), pair("Удалить три файла?", ""));
        let long = "Нашёл договор. ".to_owned() + &"Он лежит в «Загрузках» с декабря. ".repeat(4);
        assert_eq!(page(&long).0, "Нашёл договор");
        assert!(page(&long).1.starts_with("Он лежит"));
        // «т. д.» мысль не кончает, а без короткого начала заголовка нет вовсе.
        let list = "Цены, сроки и т. д. ".repeat(9);
        assert_eq!(page(&list).0, "");
        assert_eq!(page("Раз\nдва"), pair("Раз", "два"));
        // Собеседник говорит ровно.
        let said = "Понимаю. С чего всё началось?";
        let talk = spoken(said).map(|(page, _)| (page.title, page.text));
        assert_eq!(talk, Some(pair("", said)));
    }

    #[test]
    fn a_page_never_outgrows_the_screen() {
        let words = "слово ".repeat(400);
        let cut = tidy(&words);
        assert!(cut.chars().count() <= MOST && cut.ends_with("слово…"));
        assert!(tidy(&"а\n".repeat(100)).lines().count() <= MOST_LINES + 1);
        assert_eq!(tidy("\u{7}а\t\u{0}б\n\n\n\nв\n"), "а б\n\nв");
    }

    #[test]
    fn marked_lines_become_rows_and_the_start_never_changes() {
        use RowKind::{Head, Item, Step, Text};
        let answer = "Вот что нашёл.\n\n# План\n1. Открой папку.\n2) Удали **лишнее**.\n- отчёт\n\
                      • счёт\n5. не по порядку\n3. Закрой.";
        let page = laid_out(answer);
        assert_eq!(
            (page.title.as_str(), page.text.as_str()),
            ("Вот что нашёл", "")
        );
        let kinds: Vec<_> = page.rows.iter().map(|row| row.kind).collect();
        assert_eq!(kinds, [Head, Step, Step, Item, Item, Text, Step]);
        assert_eq!(&*page.rows[2].text, "Удали **лишнее**.");
        // Пока ответ растёт по строке, прежнее не меняется, и одинокий значок не мелькает.
        let lines: Vec<_> = answer.split('\n').collect();
        for count in 1..=lines.len() {
            let start = lines[..count].join("\n");
            for tail in ["", "\n-"] {
                let was = laid_out(&format!("{start}{tail}"));
                assert_eq!(was.title, page.title, "{start}{tail}");
                assert!(page.rows.starts_with(&was.rows), "{start}{tail}");
            }
        }
        // Номер по порядку тоже ждёт своих слов.
        assert_eq!(laid_out("Шаги:\n1.").text, "");
        assert_eq!(laid_out("Шаги:\n1. Раз\n2.").rows.len(), 1);
        // Без значков лист тот же, что и был: без единой оформленной строки.
        let plain = laid_out("Готово. Файлов - 3, в 2024. Всё.\n5 минут назад.");
        assert!(plain.rows.is_empty() && plain.text.ends_with("назад."));
        assert_eq!(laid_out("# Итог\nвсё").title, "Итог");
    }
}
