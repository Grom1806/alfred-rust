//! Что говорит заголовок окна об открытом в нём файле.

/// Назван ли в заголовке окна этот файл: «отчёт.docx - Word», «*отчёт – Блокнот». Отдельное слово
/// внутри чужого заголовка («Отчёт за март») не считается. В переписке и браузере имя нужно с
/// расширением: «Отчёт» там бывает и собеседником.
#[must_use]
pub fn names_file(title: &str, file: &str, personal: bool) -> bool {
    // Все тире одинаковы: программы отделяют имя файла от своего названия по-разному.
    let plain = |s: &str| {
        s.trim()
            .to_lowercase()
            .replace('ё', "е")
            .replace(['—', '–'], "-")
    };
    let (title, file) = (plain(title), plain(file));
    let stem = file.rsplit_once('.').map(|(stem, _)| stem);
    let full = (stem.is_some() || !personal).then_some(&*file);
    let short = stem.filter(|_| !personal);
    [full, short]
        .into_iter()
        .flatten()
        .filter(|name| !name.is_empty())
        .any(|name| {
            title.match_indices(name).any(|(at, _)| {
                let before = title[..at].trim_end();
                let after = title[at + name.len()..].trim_start();
                (before.is_empty() || before.ends_with(['*', '●', '\\', '/', '-', ':', '[', '"']))
                    && (after.is_empty() || after.starts_with(['*', '-', ':', '[', ']', '(', '"']))
            })
        })
}
