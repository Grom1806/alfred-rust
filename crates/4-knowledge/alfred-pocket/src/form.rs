//! Какое данное хозяина просит поле формы: по подписи, на русском, немецком и английском.
//!
//! Одно незнакомое слово в подписи, и поле остаётся хозяину или мозгу: «Name des Empfängers» и «Имя на
//! карте» это не его имя для этой строки, а ошибиться молча хуже, чем не вписать.

use crate::{Mine, Part};

/// О чём говорит слово подписи.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Word {
    Mail,
    Phone,
    First,
    Last,
    /// «Name»: имя с фамилией, а рядом с «Vorname» одна фамилия.
    Name,
    /// «Имя»: рядом с «Фамилия» и без неё это одно имя.
    Given,
    Full,
    LastFirst,
    Birth,
    PostCode,
    Street,
    StreetHouse,
    House,
    City,
    Country,
    Address,
    /// Меняет что-то, только если стоит без своего слова: «повторите» без почты, «регион» без страны.
    With(Beside),
}

/// С каким словом рядом слово-спутник ничего не меняет.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Beside {
    Mail,
    Phone,
    Country,
    House,
    /// Вид даты: «TT», «MM», «JJJJ».
    Birth,
}

/// Слова и словосочетания подписей, длинные раньше коротких: «номер дома» это не «номер» и «дом».
/// Регистр, «ё» и «ß» уже приведены.
const WORDS: &[(&str, Word)] = &[
    // Почта.
    ("адрес электронной почты", Word::Mail),
    ("адрес эл почты", Word::Mail),
    ("электронная почта", Word::Mail),
    ("электронной почты", Word::Mail),
    ("электронную почту", Word::Mail),
    ("электронный адрес", Word::Mail),
    ("эл почта", Word::Mail),
    ("эл почты", Word::Mail),
    ("e mail adresse", Word::Mail),
    ("e mail address", Word::Mail),
    ("email adresse", Word::Mail),
    ("email address", Word::Mail),
    ("mail adresse", Word::Mail),
    ("e mail", Word::Mail),
    ("е mail", Word::Mail),
    ("email", Word::Mail),
    ("mail", Word::Mail),
    ("mailadresse", Word::Mail),
    ("emailadresse", Word::Mail),
    ("почта", Word::Mail),
    ("почту", Word::Mail),
    ("почты", Word::Mail),
    ("имейл", Word::Mail),
    ("емейл", Word::Mail),
    // Телефон.
    ("мобильный номер", Word::Phone),
    ("мобильный телефон", Word::Phone),
    ("контактный телефон", Word::Phone),
    ("номер телефона", Word::Phone),
    ("mobile phone number", Word::Phone),
    ("mobile phone", Word::Phone),
    ("mobile number", Word::Phone),
    ("phone number", Word::Phone),
    ("telephone number", Word::Phone),
    ("contact number", Word::Phone),
    ("cell phone", Word::Phone),
    ("telefon nummer", Word::Phone),
    ("telefon nr", Word::Phone),
    ("tel nr", Word::Phone),
    ("телефон", Word::Phone),
    ("телефона", Word::Phone),
    ("тел", Word::Phone),
    ("phone", Word::Phone),
    ("telephone", Word::Phone),
    ("mobile", Word::Phone),
    ("tel", Word::Phone),
    ("telefon", Word::Phone),
    ("telefonnummer", Word::Phone),
    ("telefonnr", Word::Phone),
    ("rufnummer", Word::Phone),
    ("mobil", Word::Phone),
    ("mobiltelefon", Word::Phone),
    ("mobilnummer", Word::Phone),
    ("mobilfunknummer", Word::Phone),
    ("handy", Word::Phone),
    ("handynummer", Word::Phone),
    // Имя.
    ("фамилия имя отчество", Word::LastFirst),
    ("фамилия и имя", Word::LastFirst),
    ("фамилия имя", Word::LastFirst),
    ("фио", Word::LastFirst),
    ("ф и о", Word::LastFirst),
    ("nachname vorname", Word::LastFirst),
    ("name vorname", Word::LastFirst),
    ("last name first name", Word::LastFirst),
    ("имя и фамилия", Word::Full),
    ("имя фамилия", Word::Full),
    ("полное имя", Word::Full),
    ("vor und nachname", Word::Full),
    ("vor und zuname", Word::Full),
    ("vorname und nachname", Word::Full),
    ("vorname nachname", Word::Full),
    ("vorname und name", Word::Full),
    ("vorname name", Word::Full),
    ("vollständiger name", Word::Full),
    ("first and last name", Word::Full),
    ("first name and last name", Word::Full),
    ("first name last name", Word::Full),
    ("full name", Word::Full),
    ("first name", Word::First),
    ("given name", Word::First),
    ("firstname", Word::First),
    ("forename", Word::First),
    ("vorname", Word::First),
    ("last name", Word::Last),
    ("family name", Word::Last),
    ("lastname", Word::Last),
    ("surname", Word::Last),
    ("nachname", Word::Last),
    ("familienname", Word::Last),
    ("zuname", Word::Last),
    ("фамилия", Word::Last),
    ("фамилию", Word::Last),
    ("имя", Word::Given),
    ("name", Word::Name),
    // Рождение.
    ("дата рождения", Word::Birth),
    ("дату рождения", Word::Birth),
    ("день рождения", Word::Birth),
    ("date of birth", Word::Birth),
    ("birth date", Word::Birth),
    ("birthdate", Word::Birth),
    ("birthday", Word::Birth),
    ("dob", Word::Birth),
    ("geburtsdatum", Word::Birth),
    ("geburtstag", Word::Birth),
    // Адрес.
    ("почтовый индекс", Word::PostCode),
    ("индекс", Word::PostCode),
    ("postal code", Word::PostCode),
    ("post code", Word::PostCode),
    ("postcode", Word::PostCode),
    ("zip code", Word::PostCode),
    ("zipcode", Word::PostCode),
    ("zip", Word::PostCode),
    ("postleitzahl plz", Word::PostCode),
    ("postleitzahl", Word::PostCode),
    ("plz", Word::PostCode),
    ("street address", Word::StreetHouse),
    ("номер дома", Word::House),
    ("house number", Word::House),
    ("house no", Word::House),
    ("haus nr", Word::House),
    ("hausnummer", Word::House),
    ("hausnr", Word::House),
    ("дом", Word::House),
    ("nr", Word::House),
    ("улица", Word::Street),
    ("улицу", Word::Street),
    ("street", Word::Street),
    ("strasse", Word::Street),
    ("str", Word::Street),
    ("населенный пункт", Word::City),
    ("город", Word::City),
    ("city", Word::City),
    ("town", Word::City),
    ("stadt", Word::City),
    ("wohnort", Word::City),
    ("ort", Word::City),
    ("страна", Word::Country),
    ("страну", Word::Country),
    ("country", Word::Country),
    ("land", Word::Country),
    ("address line 1", Word::Address),
    ("address 1", Word::Address),
    ("адрес доставки", Word::Address),
    ("адрес", Word::Address),
    ("address", Word::Address),
    ("adresse", Word::Address),
    ("anschrift", Word::Address),
    ("lieferadresse", Word::Address),
    ("rechnungsadresse", Word::Address),
    ("postanschrift", Word::Address),
    // Спутники.
    ("bitte wiederholen", Word::With(Beside::Mail)),
    ("повторите", Word::With(Beside::Mail)),
    ("еще раз", Word::With(Beside::Mail)),
    ("подтвердите", Word::With(Beside::Mail)),
    ("confirm", Word::With(Beside::Mail)),
    ("repeat", Word::With(Beside::Mail)),
    ("again", Word::With(Beside::Mail)),
    ("wiederholen", Word::With(Beside::Mail)),
    ("bestätigen", Word::With(Beside::Mail)),
    ("mit vorwahl", Word::With(Beside::Phone)),
    ("для связи", Word::With(Beside::Phone)),
    ("für rückfragen", Word::With(Beside::Phone)),
    ("регион", Word::With(Beside::Country)),
    ("region", Word::With(Beside::Country)),
    ("квартира", Word::With(Beside::House)),
    ("кв", Word::With(Beside::House)),
    ("корпус", Word::With(Beside::House)),
    ("tt", Word::With(Beside::Birth)),
    ("mm", Word::With(Beside::Birth)),
    ("jjjj", Word::With(Beside::Birth)),
    ("dd", Word::With(Beside::Birth)),
    ("yyyy", Word::With(Beside::Birth)),
    ("дд", Word::With(Beside::Birth)),
    ("мм", Word::With(Beside::Birth)),
    ("гггг", Word::With(Beside::Birth)),
];

/// Слова, которые ничего не меняют.
const QUIET: &str = " ваш ваша ваше ваши вашу мой моя мое мои свой свою свое введите укажите впишите \
    напишите обязательно обязательное необязательно поле и или для доставки \
    your enter please type in the a required optional mandatory field and or for delivery shipping \
    ihr ihre ihren bitte eingeben angeben geben sie erforderlich pflichtfeld feld und oder ";

/// Слова подписи: строчные, без знаков, «ё» и «ß» приведены.
fn words(label: &str) -> Vec<String> {
    let low = label.to_lowercase().replace('ё', "е").replace('ß', "ss");
    let split = low.split(|c: char| !c.is_alphanumeric());
    split.filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

/// О чём говорят слова подписи по порядку. `None`: есть незнакомое.
fn meaning(words: &[String]) -> Option<Vec<Word>> {
    let mut found = Vec::new();
    let mut rest = words;
    while let Some(word) = rest.first() {
        let fits = |phrase: &str| {
            let phrase: Vec<&str> = phrase.split(' ').collect();
            let same = rest.len() >= phrase.len() && phrase.iter().zip(rest).all(|(p, w)| p == w);
            same.then_some(phrase.len())
        };
        // Самое длинное из подходящих: «адрес электронной почты» раньше, чем «адрес».
        let best = WORDS.iter().filter_map(|(p, w)| Some((fits(p)?, *w)));
        if let Some((len, word)) = best.max_by_key(|(len, _)| *len) {
            found.push(word);
            rest = &rest[len..];
        } else if QUIET.contains(&format!(" {word} ")) {
            rest = &rest[1..];
        } else {
            return None;
        }
    }
    Some(found)
}

/// Вид даты в подписи не тот, в каком её пишут у нас: месяц или год впереди.
fn turned_date(words: &[String]) -> bool {
    let at = |marks: &[&str]| words.iter().position(|w| marks.contains(&&**w));
    let day = at(&["tt", "dd", "дд"]);
    let first = [at(&["mm", "мм"]), at(&["jjjj", "yyyy", "гггг"])];
    first
        .into_iter()
        .flatten()
        .any(|m| day.is_none_or(|d| m < d))
}

/// Пример вместо подписи: «name@example.com», «+49 170 1234567».
fn shown_by_example(label: &str) -> Option<Mine> {
    let label = label.trim();
    let mail = |w: &str| {
        w.split_once('@')
            .is_some_and(|(name, host)| !name.is_empty() && host.contains('.'))
    };
    if mail(label) && !label.contains(char::is_whitespace) {
        return Some(Mine::One(Part::Email));
    }
    let phone = label.starts_with('+') && !label.chars().any(char::is_alphabetic);
    phone.then_some(Mine::One(Part::Phone))
}

/// Что просит одно поле, пока соседей не видно.
fn alone(label: &str) -> Option<Vec<Word>> {
    let words = words(label);
    let mut found = meaning(&words)?;
    let beside = |w: Beside, found: &[Word]| match w {
        Beside::Mail => found.contains(&Word::Mail),
        Beside::Phone => found.contains(&Word::Phone),
        Beside::Country => found.contains(&Word::Country),
        Beside::House => found.contains(&Word::House),
        Beside::Birth => found.contains(&Word::Birth) && !turned_date(&words),
    };
    let lost = found
        .iter()
        .any(|w| matches!(w, Word::With(b) if !beside(*b, &found)));
    found.retain(|w| !matches!(w, Word::With(_)));
    found.dedup();
    (!lost && !found.is_empty()).then_some(found)
}

/// Что просят поля одной формы, в порядке подписей. `None`: не о хозяине или непонятно.
///
/// Поля смотрятся вместе: «Name» рядом с «Vorname» это фамилия, а «Адрес» рядом с «Город» это улица
/// с домом.
#[must_use]
pub fn form_asks(labels: &[&str]) -> Vec<Option<Mine>> {
    use Word as W;

    let found: Vec<Option<Vec<Word>>> = labels.iter().map(|l| alone(l)).collect();
    let has = |words: &[Word]| {
        let mut fields = found.iter().flatten();
        fields.any(|f| f.iter().any(|w| words.contains(w)))
    };
    let one = |part| Some(Mine::One(part));
    let asks = |field: &[Word]| match field {
        // «E-Mail oder Telefon»: почта подойдёт.
        [W::Mail] | [W::Mail, W::Phone] | [W::Phone, W::Mail] => one(Part::Email),
        [W::Phone] => one(Part::Phone),
        [W::First | W::Given] => one(Part::FirstName),
        [W::Last] => one(Part::LastName),
        [W::Name] if has(&[W::First]) => one(Part::LastName),
        [W::Name] if has(&[W::Last]) => one(Part::FirstName),
        [W::Name | W::Full] => Some(Mine::FullName),
        [W::LastFirst] => Some(Mine::LastFirst),
        [W::Birth] => one(Part::BirthDate),
        [W::PostCode] => one(Part::PostCode),
        [W::PostCode, W::City] => Some(Mine::PostCity),
        [W::Street] if has(&[W::House]) => one(Part::Street),
        [W::Street | W::StreetHouse] | [W::Street, W::House] => Some(Mine::StreetHouse),
        [W::House] => one(Part::House),
        [W::City] => one(Part::City),
        [W::Country] => one(Part::Country),
        [W::Address] if has(&[W::PostCode, W::City]) => Some(Mine::StreetHouse),
        [W::Address] => Some(Mine::Address),
        _ => None,
    };
    labels
        .iter()
        .zip(&found)
        .map(|(label, field)| shown_by_example(label).or_else(|| asks(field.as_deref()?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: Option<Mine> = Some(Mine::One(Part::FirstName));
    const LAST: Option<Mine> = Some(Mine::One(Part::LastName));
    const MAIL: Option<Mine> = Some(Mine::One(Part::Email));
    const PHONE: Option<Mine> = Some(Mine::One(Part::Phone));
    const CITY: Option<Mine> = Some(Mine::One(Part::City));
    const POST: Option<Mine> = Some(Mine::One(Part::PostCode));
    const COUNTRY: Option<Mine> = Some(Mine::One(Part::Country));
    const BIRTH: Option<Mine> = Some(Mine::One(Part::BirthDate));
    const STREET: Option<Mine> = Some(Mine::StreetHouse);

    fn check(form: &[(&str, Option<Mine>)]) {
        let labels: Vec<&str> = form.iter().map(|(l, _)| *l).collect();
        for ((label, want), got) in form.iter().zip(form_asks(&labels)) {
            assert_eq!(got, *want, "{label}");
        }
    }

    #[test]
    fn whole_forms_are_understood() {
        // Немецкий магазин.
        check(&[
            ("Anrede", None),
            ("Vorname *", FIRST),
            ("Name *", LAST),
            ("Firma (optional)", None),
            ("Straße, Nr. *", STREET),
            ("Adresszusatz", None),
            ("PLZ *", POST),
            ("Ort *", CITY),
            ("Land/Region", COUNTRY),
            ("E-Mail-Adresse", MAIL),
            ("E-Mail-Adresse wiederholen", MAIL),
            ("Telefonnummer mit Vorwahl (optional)", PHONE),
            ("Geburtsdatum (TT.MM.JJJJ)", BIRTH),
            ("Gutscheincode", None),
        ]);
        // Русский: имя одно, а улица и дом порознь.
        check(&[
            ("Имя", FIRST),
            ("Фамилия", LAST),
            ("Отчество", None),
            ("Номер телефона", PHONE),
            ("Электронная почта", MAIL),
            ("Населённый пункт", CITY),
            ("Улица", Some(Mine::One(Part::Street))),
            ("Дом, корпус", Some(Mine::One(Part::House))),
            ("Квартира", None),
            ("Почтовый индекс", POST),
            ("Комментарий к заказу", None),
        ]);
        // Английский.
        check(&[
            ("First name", FIRST),
            ("Last name", LAST),
            ("Address line 1", STREET),
            ("Address line 2", None),
            ("Town/City", CITY),
            ("ZIP code", POST),
            ("Country or region", COUNTRY),
            ("Email address", MAIL),
            ("Confirm email", MAIL),
            ("Mobile phone number", PHONE),
            ("Date of birth (MM/DD/YYYY)", None),
            ("Date of birth (DD/MM/YYYY)", BIRTH),
        ]);
    }

    #[test]
    fn one_field_is_understood_by_itself() {
        for (label, want) in [
            ("Name", Some(Mine::FullName)),
            ("Your name", Some(Mine::FullName)),
            ("Ваше имя", FIRST),
            ("ФИО", Some(Mine::LastFirst)),
            ("Vor- und Nachname", Some(Mine::FullName)),
            ("Name, Vorname", Some(Mine::LastFirst)),
            ("Адрес", Some(Mine::Address)),
            ("Адрес доставки", Some(Mine::Address)),
            ("Адрес электронной почты", MAIL),
            ("E-Mail oder Telefonnummer", MAIL),
            ("PLZ, Ort", Some(Mine::PostCity)),
            ("Straße und Hausnummer", STREET),
            ("Введите ваш e-mail", MAIL),
            ("name@example.com", MAIL),
            ("+7 (___) ___-__-__", PHONE),
        ] {
            assert_eq!(form_asks(&[label]), [want], "{label}");
        }
    }

    #[test]
    fn what_is_not_his_or_not_clear_is_left() {
        for label in [
            "",
            "Пароль",
            "Passwort wiederholen",
            "Повторите",
            "Код из письма",
            "Имя на карте",
            "Name on card",
            "Kartennummer",
            "IBAN",
            "CVC",
            "Имя пользователя",
            "Username",
            "Benutzername",
            "Company name",
            "Name des Empfängers",
            "Имя получателя",
            "Телефон родителей",
            "Geburtsort",
            "Место рождения",
            "Geburtsname",
            "Country code",
            "Promo code",
            "Suche",
            "Поиск по городу",
            "Nachricht",
            "Сообщение",
            "Order number",
            "IP address",
            "Monat",
            "Region",
        ] {
            assert_eq!(form_asks(&[label]), [None], "{label}");
        }
    }
}
