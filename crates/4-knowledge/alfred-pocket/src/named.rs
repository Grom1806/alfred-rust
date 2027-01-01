//! Какие свои данные назвал хозяин: «мой адрес», «номер телефона», «все мои данные».

use crate::Part;

/// Начала слов и данные, о которых они говорят. После начала бывает только окончание: «почти» и
/// «страница» не о почте и не о стране.
const WORDS: [(&str, &[Part]); 14] = [
    ("имя", &[Part::FirstName]),
    ("имен", &[Part::FirstName]),
    ("фамили", &[Part::LastName]),
    ("адрес", ADDRESS),
    ("улиц", &[Part::Street]),
    ("дом", &[Part::House]),
    ("индекс", &[Part::PostCode]),
    ("город", &[Part::City]),
    ("стран", &[Part::Country]),
    ("телефон", &[Part::Phone]),
    ("почт", &[Part::Email]),
    ("email", &[Part::Email]),
    ("рождени", &[Part::BirthDate]),
    ("данны", &Part::ALL),
];
/// Окончания этих слов.
const ENDINGS: [&str; 17] = [
    "", "а", "ам", "ами", "е", "ем", "и", "ой", "ом", "ей", "у", "ы", "ю", "я", "х", "м", "ми",
];
const ADDRESS: &[Part] = &[
    Part::Street,
    Part::House,
    Part::PostCode,
    Part::City,
    Part::Country,
];
/// Слова рядом с ними, которые ничего не меняют. Целиком: по началу «и» подошёл бы «Иван», а чужой
/// адрес стёр бы свой.
const BESIDE: &str = " мой моя мое мои моего моей моему моим моими моих моем мою \
    свой своя свое свои своего своей своему своим своими своих своем свою \
    весь вся все всю всех всеми номер номера почтовый почтового электронная электронной \
    электронную электронный домашний домашнего домашнем дата дату дате даты день дне дня \
    и о об про ";

impl Part {
    /// Данные, которые названы этими словами. Пусто, если в них есть хоть одно постороннее: «адрес
    /// Анны» и «мой адрес Садовая» не о том, что лежит в кармане.
    #[must_use]
    pub fn named_in(text: &str) -> Vec<Self> {
        let text = text.to_lowercase().replace('ё', "е");
        let words = text.split(|c: char| !c.is_alphanumeric());
        let mut parts: Vec<Self> = Vec::new();
        for word in words.filter(|word| !word.is_empty()) {
            if let Some((_, named)) = WORDS.iter().find(|(start, _)| {
                let rest = word.strip_prefix(start);
                rest.is_some_and(|rest| ENDINGS.contains(&rest)) && word != "почти"
            }) {
                parts.extend(*named);
            } else if !BESIDE.contains(&format!(" {word} ")) {
                return Vec::new();
            }
        }
        // «Забудь про дом» и «забудь про город» скорее о записанном в память, чем об адресе.
        let is_bare = text.split_whitespace().count() == 1;
        if is_bare && matches!(parts[..], [Self::House | Self::City | Self::Country]) {
            return Vec::new();
        }
        // «Адрес почты» это одна почта.
        if parts.contains(&Self::Email) && text.contains("адрес") {
            parts.retain(|part| !ADDRESS.contains(part));
        }
        let mut named = Self::ALL.to_vec();
        named.retain(|part| parts.contains(part));
        named
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn his_data_are_told_by_his_own_words() {
        for (said, parts) in [
            ("мой адрес", ADDRESS),
            ("Мой номер телефона", &[Part::Phone]),
            ("адрес моей электронной почты", &[Part::Email]),
            ("имя и фамилию", &[Part::FirstName, Part::LastName]),
            ("мою дату рождения", &[Part::BirthDate]),
            ("все мои данные", &Part::ALL),
            ("адрес Анны", &[]),
            ("адрес Ивана", &[]),
            ("телефон отца", &[]),
            ("день рождения Ольги", &[]),
            ("почти всё", &[]),
            ("страницу", &[]),
            ("дом", &[]),
            ("мой город", &[Part::City]),
            ("мой почтовый индекс", &[Part::PostCode]),
            ("данными", &Part::ALL),
            ("мой домашний телефон", &[Part::Phone]),
            ("что мой город Берлин", &[]),
            ("всё", &[]),
        ] {
            assert_eq!(Part::named_in(said), parts, "{said}");
        }
    }
}
