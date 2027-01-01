//! Какие из лежащих рядом документов назвал хозяин: «собери из записок», «посмотри в счетах», «сравни
//! сметы». Судим по именам, и одинаково у настоящей службы и у подделки.

use alfred_fuzzy::{begins_with_name, fullest, holds_name, leads_with, telling_words};
use alfred_intent::{Need, Source};

/// Документы из `near`, без которых источник `source` пуст; рядом с каждым его имя без расширения.
/// `told`: папку, где они лежат, хозяин назвал сам.
#[must_use]
pub fn named_by_source<'a, T>(
    source: &Source<'_>,
    near: &'a [(String, T)],
    told: bool,
) -> Vec<&'a T> {
    let (said, sure) = (source.said, source.need >= Need::Looked);
    if source.folder || said.is_empty() {
        // «Из записок в папке поездка»: нужно всё, что там лежит.
        let all = near.iter().filter(|_| source.need == Need::Made);
        return all.map(|(_, one)| one).collect();
    }
    // Одного слова мало, пока он не сам послал в файл или в папку: «сколько в шахматах пешек».
    let whole = |name: &str| match holds_name(said, name)? {
        1 => ((sure || told) && lists(said, name)).then_some(1),
        count => Some(count),
    };
    let named: Vec<(usize, &(String, T))> = (near.iter())
        .filter_map(|one| Some((whole(&one.0)?, one)))
        .collect();
    // Назван «договор аренды», и просто «договор» тут ни при чём.
    let inside = |count: usize, name: &str| {
        let mut others = named.iter().filter(|(more, _)| *more > count);
        others.any(|(_, (other, _))| holds_name(other, name).is_some())
    };
    if !named.is_empty() {
        let own = named.iter().filter(|(count, one)| !inside(*count, &one.0));
        return own.map(|(_, (_, one))| one).collect();
    }
    let same = fullest(near, |(name, _)| one_of(said, name));
    let enough = sure || same.len() > 1;
    same.into_iter()
        .filter(|_| enough)
        .map(|(_, one)| one)
        .collect()
}

/// Документ из `near`, которого хозяин назвал одним первым словом: «в записке там же» и «Записка
/// учительницы». Из нескольких таких ни один.
#[must_use]
pub fn known_by_first_word<'a, T>(said: &str, near: &'a [(String, T)]) -> Option<&'a T> {
    let mut same = fullest(near, |(name, _)| leads_with(said, name));
    same.pop().filter(|_| same.is_empty()).map(|(_, one)| one)
}

/// Назван ли файл `name` сам по себе или в ряду: «сравни прайс с каталогом», «вулканы и реки». Слово из
/// середины сказанного это ещё не имя.
fn lists(said: &str, name: &str) -> bool {
    let row = said.split(" и ").flat_map(|part| part.split(" с "));
    row.into_iter()
        .any(|one| begins_with_name(one, name).is_some())
}

/// Сколько слов имени `name` сказано, если звали одного из таких: «в счетах» и «Счёт за свет». `None`:
/// не его, «список покупок» это не «Список гостей».
fn one_of(said: &str, name: &str) -> Option<usize> {
    let count = leads_with(said, name)?;
    // «Прайс прошлого года» и «прайс 2025»: что за год, решит мозг.
    let dated = |w: &String| w.chars().any(char::is_numeric);
    let (said, name) = (telling_words(said), telling_words(name));
    let other = count == 1 && said.len() > 1 && name.len() > 1 && !name.iter().any(dated);
    (!other).then_some(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(need: Need, said: &str, names: &[&str]) -> Vec<String> {
        let near: Vec<(String, String)> = names
            .iter()
            .map(|n| ((*n).to_owned(), (*n).to_owned()))
            .collect();
        let source = Source {
            said,
            need,
            folder: false,
        };
        named_by_source(&source, &near, false)
            .into_iter()
            .cloned()
            .collect()
    }

    #[test]
    fn a_note_is_known_by_its_first_word_only_when_it_is_alone() {
        let near = |names: &[&str]| -> Vec<(String, String)> {
            let both = |n: &&str| ((*n).to_owned(), (*n).to_owned());
            names.iter().map(both).collect()
        };
        let one = near(&["Записка учительницы", "Доклад"]);
        let found = known_by_first_word("записке там же а статья открыта", &one);
        assert_eq!(found.map(|n| &**n), Some("Записка учительницы"));
        assert_eq!(known_by_first_word("там же а статья открыта", &one), None);
        let two = near(&["Записка учительницы", "Записка мастера"]);
        assert_eq!(known_by_first_word("записке там же", &two), None);
    }

    #[test]
    fn several_files_are_known_by_what_he_called_them() {
        let home = [
            "Счёт за свет",
            "Счёт за интернет",
            "смета кухня",
            "договор",
            "договор аренды",
            "Список гостей",
            "прайс 2025",
            "прайс 2026",
            "вулканы",
        ];
        for (need, said, names) in [
            (Need::Looked, "счетах", &home[..2]),
            (Need::Looked, "счёте за свет", &home[..1]),
            // Один такой: в вопросе обо всём на свете этого мало.
            (Need::Looked, "смету", &home[2..3]),
            (Need::Asked, "смете", &[]),
            (Need::Asked, "счетов", &home[..2]),
            (Need::Looked, "договоре аренды", &home[4..5]),
            (Need::Looked, "списке покупок", &[]),
            (Need::Looked, "прайс прошлого года с новым", &home[6..8]),
            (Need::Made, "про вулканы и реки", &home[8..]),
            (Need::Made, "образцу про вулканы", &[]),
            (Need::Asked, "вулканах", &[]),
            (Need::Made, "", &home[..]),
            (Need::Looked, "", &[]),
        ] {
            assert_eq!(found(need, said, &home), names, "{need:?} {said}");
        }
    }
}
