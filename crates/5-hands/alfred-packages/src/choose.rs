//! Какой из найденных пакетов назвал хозяин.

use crate::table::Row;

/// Сколько названий перечислить, когда подходит несколько.
pub(crate) const NAMES: usize = 4;

/// Самое длинное название в ответе, знаков: оно чужое и звучит вслух.
const NAME_CHARS: usize = 48;

/// Что нашлось по имени.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// Ничего.
    Nothing,
    /// Ровно одна подходящая.
    One(alfred_domain::Package),
    /// Одна, но кто её выпустил, Магазин не сказал: подделку было бы не отличить.
    Nameless(Box<str>),
    /// Подходит несколько: сколько всего и первые, с издателем и номером.
    Several(usize, Vec<Box<str>>),
}

/// Только буквы и цифры, без регистра: «7-Zip», «7 zip» и «7zip» это одно имя.
pub(crate) fn fold(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Название для ответа: одной строкой и не длиннее [`NAME_CHARS`].
pub(crate) fn shown(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    words
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(NAME_CHARS)
        .collect()
}

/// Точное ли имя у строки: название, номер, его конец или короткое имя пакета. Метки (`Tag`) не в
/// счёт: их у чужих программ сколько угодно.
fn exact(row: &Row, asked: &str) -> bool {
    let tail = row.id.split_once('.').map_or("", |(_, t)| t);
    let short = row.by.as_deref().and_then(|b| b.strip_prefix("Moniker: "));
    fold(&row.name) == asked
        || !row.cut && (fold(tail) == asked || fold(&row.id) == asked)
        || short.is_some_and(|word| fold(word) == asked)
}

/// Строки с точным именем, все: тёзку известной программы может завести кто угодно, поэтому
/// выбирает хозяин, а не счёт совпадений. Полный номер называет ровно один пакет. `whole`: годится
/// только название целиком, в Магазине много подделок под известные имена.
pub(crate) fn sure<'a>(rows: &'a [Row], asked: &str, whole: bool) -> Vec<&'a Row> {
    let by_id = |r: &&Row| !r.cut && r.id.eq_ignore_ascii_case(asked.trim());
    if let Some(row) = rows.iter().find(by_id) {
        return vec![row];
    }
    let asked = fold(asked);
    rows.iter()
        .filter(|r| {
            if whole {
                fold(&r.name) == asked
            } else {
                exact(r, &asked)
            }
        })
        .collect()
}

/// Похожие строки: чьё название начинается с просьбы, а без таких все.
pub(crate) fn close<'a>(rows: &'a [Row], asked: &str) -> Vec<&'a Row> {
    let asked = fold(asked);
    let begins: Vec<&Row> = rows
        .iter()
        .filter(|r| fold(&r.name).starts_with(&asked))
        .collect();
    if begins.is_empty() {
        rows.iter().collect()
    } else {
        begins
    }
}

/// Программа одной строкой для вопроса «какую?»: тёзок различают издатель и номер.
pub(crate) fn label(row: &Row, publisher: Option<&str>) -> Box<str> {
    let by = publisher.map_or_else(
        || "издатель неизвестен".to_owned(),
        |p| format!("издатель {}", shown(p)),
    );
    let dots = if row.cut { "…" } else { "" };
    format!("{}, {by}, пакет {}{dots}", shown(&row.name), row.id).into()
}

/// Издатель пакета каталога winget: им начинается номер.
pub(crate) fn owner(id: &str) -> Option<&str> {
    id.split_once('.').map(|(who, _)| who)
}

/// Стоит ли программа с таким названием. Записи Windows дописывают к имени версию и разрядность:
/// «7-Zip 24.08 (x64)» это та же 7-Zip, а «Visual Studio Code» не Visual Studio.
#[must_use]
pub fn already<'a>(name: &str, installed: impl IntoIterator<Item = &'a str>) -> bool {
    let words = |s: &str| -> Vec<String> { s.split_whitespace().map(str::to_lowercase).collect() };
    let asked = words(name);
    installed.into_iter().any(|entry| {
        let entry = words(entry);
        !asked.is_empty()
            && entry.starts_with(&asked)
            && entry.get(asked.len()).is_none_or(|w| {
                w.starts_with(|c: char| c.is_ascii_digit() || c == '(')
                    || ["version", "версия", "x64", "v"].contains(&w.as_str())
            })
    })
}

#[cfg(test)]
mod tests {
    use alfred_domain::PackSource;

    use super::{already, close, label, owner, sure};
    use crate::table::{publisher, rows};

    // Так печатает winget 1.12 на русской Windows: ожидание, обрезанные имена, столбец совпадения.
    const VLC: &str = "\r   - \r   \\ \rИмя                  ИД                    Версия  Совпадение\r\n\
-----------------------------------------------------------------\r\n\
VLC media player     VideoLAN.VLC          3.0.21  Moniker: vlc\r\n\
VLC Skin Editor      VideoLAN.VLCSkinEdit… 0.8.5\r\n\
VLC UWP 播放器       VideoLAN.VLC.UWP      3.0     Tag: vlc\r\n";

    #[test]
    fn the_named_package_is_chosen_and_doubt_is_asked_about() {
        let vlc = rows(VLC, PackSource::Winget);
        let ids: Vec<&str> = vlc.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(
            ids,
            ["VideoLAN.VLC", "VideoLAN.VLCSkinEdit", "VideoLAN.VLC.UWP"]
        );
        assert!(vlc[1].cut);
        let one = sure(&vlc, "vlc", false);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].id, "VideoLAN.VLC");
        // Точного нет: называем все, а не берём первую.
        assert_eq!(sure(&vlc, "vl", false).len(), 0);
        assert_eq!(close(&vlc, "vl").len(), 3);
        // В Магазине похожее имя не годится.
        assert_eq!(sure(&vlc, "vlc", true).len(), 0);
        assert_eq!(rows("No package found.", PackSource::Winget).len(), 0);
    }

    // Тёзка с большим числом совпадений не побеждает настоящую программу.
    #[test]
    fn a_namesake_is_named_with_its_publisher_and_never_chosen() {
        let fox = "Name            Id              Version Match\n\
------------------------------------------------\n\
Firefox         FakeCo.Firefox  1.0\n\
Mozilla Firefox Mozilla.Firefox 146.0   Moniker: firefox\n";
        let fox = rows(fox, PackSource::Winget);
        let both = sure(&fox, "firefox", false);
        let said: Vec<_> = both.iter().map(|r| label(r, owner(&r.id))).collect();
        assert_eq!(
            said.iter().map(AsRef::as_ref).collect::<Vec<&str>>(),
            [
                "Firefox, издатель FakeCo, пакет FakeCo.Firefox",
                "Mozilla Firefox, издатель Mozilla, пакет Mozilla.Firefox"
            ]
        );
        // Названный номером уже один.
        assert_eq!(sure(&fox, "mozilla.firefox", false).len(), 1);
        let page = "\r - \rНайдено Roblox [9NBLGGGZM6WM]\nВерсия: Unknown\nИздатель: ROBLOX\n\
Описание:\n  Издатель: чужой\n";
        assert_eq!(publisher(page), Some("ROBLOX"));
        assert_eq!(publisher("Found X [1]\nAuthor: a\n"), None);
    }

    #[test]
    fn an_installed_program_is_known_by_its_whole_name() {
        assert!(already("7-Zip", ["7-Zip 24.08 (x64)"]));
        assert!(already("Telegram Desktop", ["Telegram Desktop"]));
        assert!(!already("Visual Studio", ["Visual Studio Code"]));
        assert!(!already("", ["x"]));
    }
}
