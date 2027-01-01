//! Что в тексте ошибки закрывается перед мозгом: ключи и пароли, коды входа ([`codes`]), папка
//! пользователя и имена его файлов ([`files`]). Номера ошибок остаются, по ним и объясняют.

mod codes;
mod columns;
mod files;

/// Стоит на месте закрытого.
const HIDDEN: &str = "•••";
/// После этих слов и знака «:» или «=» стоит сам секрет.
const SECRETS: &[&str] = &[
    "парол",
    "passwor",
    "kennwor",
    "passwd",
    "pwd",
    "токен",
    "token",
    "secret",
    "секрет",
];
/// То же, но после них бывает и ветка реестра: секретом считается слово с цифрами.
const KEYS: &[&str] = &["серийн", "serial", "лиценз", "licen", "schlüssel"];
/// После этих слов сразу стоит само число. Короче оно бывает номером ножки или страницы.
const CARDS: &[(&str, std::ops::RangeInclusive<usize>)] = &[
    ("pin", 4..=8),
    ("пин", 4..=8),
    ("пинкод", 4..=8),
    ("pinкод", 4..=8),
    ("cvv", 3..=4),
    ("cvv2", 3..=4),
    ("cvc", 3..=4),
    ("cvc2", 3..=4),
];
/// На столько слов вперёд действует подпись: «Ключ продукта Windows: …».
const REACH: usize = 4;
/// Длиннее этого имени настройки не бывает.
const NAME: usize = 60;
/// Короче этого слово из букв и цифр сразу после «пароль» ещё не пароль: «пароль на A4».
const MIXED: usize = 6;
/// Короче этого случайной строкой не считаем: бывают имена библиотек.
const RANDOM: usize = 16;

/// Заголовок и текст окна без личного. Вместе, потому что «Ваш код» бывает заголовком, а само число
/// текстом.
pub(super) fn window(title: &str, text: &str) -> (String, String) {
    /// Знака из служебной области Юникода в окне нет.
    const EDGE: &str = "\n\u{E000}\n";
    let whole = veil(&format!("{title}{EDGE}{text}"));
    match whole.split_once(EDGE) {
        Some((title, text)) => (title.to_owned(), text.to_owned()),
        None => (veil(title), veil(text)),
    }
}

/// Текст без личного.
pub(super) fn veil(text: &str) -> String {
    without_secrets(&files::hide(text))
}

/// Текст без ключей, паролей и кодов входа; имена файлов остаются.
pub(super) fn without_secrets(text: &str) -> String {
    secrets(&codes::hide(text), true)
}

/// Текст документа без паролей и длинных ключей. «Ключевая ставка: 21 %» и «лицензия: 77-01» в нём
/// не секрет.
pub(super) fn without_passwords(text: &str) -> String {
    secrets(&columns::hide(&quoted(text)), false)
}

/// Настройки в json и xml: `"password":"qwerty"` и `<password>qwerty</password>` без пробелов
/// стоят одним словом с соседями.
fn quoted(text: &str) -> String {
    let named = |name: &str| {
        let low = name.to_lowercase();
        low.len() <= NAME && SECRETS.iter().any(|s| low.contains(s))
    };
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['"', '>']) {
        let (head, tail) = rest.split_at(at + 1);
        out.push_str(head);
        rest = tail;
        let end = if head.ends_with('>') {
            let tag = head.rsplit('<').next().unwrap_or_default();
            let name = tag.split([' ', '>']).next().unwrap_or_default();
            rest.find('<')
                .filter(|_| named(name) && !name.starts_with('/'))
        } else {
            let Some(close) = rest
                .find(['"', '\n'])
                .filter(|i| rest[*i..].starts_with('"'))
            else {
                continue;
            };
            let (name, after) = rest.split_at(close);
            let sign = after[1..]
                .trim_start()
                .strip_prefix(':')
                .map(str::trim_start);
            let Some(value) = sign.and_then(|s| s.strip_prefix('"')) else {
                continue;
            };
            if !named(name) {
                continue;
            }
            let from = rest.len() - value.len();
            out.push_str(&rest[..from]);
            rest = value;
            closing(value)
        };
        if let Some(end) = end.filter(|end| *end > 0) {
            out.push_str(HIDDEN);
            rest = &rest[end..];
        }
    }
    out.push_str(rest);
    out
}

/// Где кончается строка json; `\"` внутри неё не конец.
fn closing(value: &str) -> Option<usize> {
    let mut slash = false;
    value.char_indices().find_map(|(at, c)| {
        let end = c == '"' && !slash;
        slash = c == '\\' && !slash;
        end.then_some(at)
    })
}

/// Точки на месте паролей, а с `keys` и на месте коротких ключей и серийных номеров.
fn secrets(text: &str, keys: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut secret, mut key) = (0, 0);
    let (mut signed, mut dash) = (false, false);
    let mut card = None;
    for piece in text.split_inclusive(char::is_whitespace) {
        let word = piece.trim_end();
        let low = word.to_lowercase();
        let digit = word.contains(|c: char| c.is_ascii_digit());
        // «Пароль qwerty12» без двоеточия: в самом пароле буквы и цифры вместе.
        let mixed = digit && word.contains(char::is_alphabetic) && word.chars().count() >= MIXED;
        // «Пароль - qwerty»: тире вместо двоеточия. «Пароль - это …» уже определение.
        if secret == REACH && matches!(word, "-" | "–" | "—") {
            (signed, dash) = (true, true);
            out.push_str(piece);
            continue;
        }
        if std::mem::take(&mut dash) && low == "это" {
            (secret, signed) = (0, false);
        }
        let number = word.trim_matches(|c: char| !c.is_alphanumeric());
        let on_card = card
            .as_ref()
            .is_some_and(|size: &std::ops::RangeInclusive<usize>| {
                size.contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit())
            });
        if !matches!(word, "" | "-" | "–" | "—" | ":" | "=" | "код" | "code") {
            card = card_word(&low);
        }
        let hide = on_card
            || (secret > 0 && (signed || mixed) && !word.is_empty())
            || (key > 0 && signed && digit && !word.contains('\\') && !low.starts_with("0x"));
        if hide {
            out.push_str(HIDDEN);
            out.push_str(&piece[word.len()..]);
            (secret, key, signed) = (0, 0, false);
            continue;
        }
        out.push_str(&plain_word(word, keys));
        out.push_str(&piece[word.len()..]);
        (secret, key) = (left(secret), left(key));
        for (count, named) in [
            (&mut secret, SECRETS.iter().any(|s| low.contains(s))),
            (&mut key, keys && of_key(&low)),
        ] {
            if named {
                *count = REACH;
                signed = false;
            }
        }
        signed |= word.ends_with([':', '=']);
        // Конец предложения: подпись кончилась вместе с ним.
        if word.ends_with(['.', '!', '?']) {
            (secret, key, signed) = (0, 0, false);
        }
    }
    out
}

/// Слово о коде карты: сколько знаков в числе после него.
fn card_word(low: &str) -> Option<std::ops::RangeInclusive<usize>> {
    let name: String = low.chars().filter(|c| c.is_alphanumeric()).collect();
    let found = CARDS.iter().find(|(card, _)| *card == name);
    found.map(|(_, size)| size.clone())
}

/// Слово о ключе: «ключ», «API-ключ», «apikey», но не «исключение», «включить» и «keyboard».
fn of_key(low: &str) -> bool {
    KEYS.iter().any(|s| low.contains(s))
        || low.split(|c: char| !c.is_alphanumeric()).any(|part| {
            part.starts_with("ключ")
                || part.ends_with("key")
                || part.ends_with("keys")
                || matches!(part, "pin" | "пин")
        })
}

const fn left(n: usize) -> usize {
    n.saturating_sub(1)
}

/// Слово без ключей внутри и параметров ссылки.
fn plain_word(word: &str, keys: bool) -> String {
    let word = match word.split_once("://") {
        Some((_, rest)) if rest.contains('?') => {
            let cut = word.find('?').unwrap_or(word.len());
            format!("{}?•••", &word[..cut])
        }
        _ => word.to_owned(),
    };
    let word = joined(&word, keys);
    let core = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    if product_key(core) {
        return word.replace(core, "•••");
    }
    let mut out = word.clone();
    for part in word.split(|c: char| !c.is_ascii_alphanumeric()) {
        if random(part) {
            out = out.replace(part, "•••");
        }
    }
    out
}

/// `password=qwerty` одним словом.
fn joined(word: &str, keys: bool) -> String {
    let Some((name, value)) = word.split_once(['=', ':']) else {
        return word.to_owned();
    };
    let low = name.to_lowercase();
    let digit = value.contains(|c: char| c.is_ascii_digit());
    let hide = SECRETS.iter().any(|s| low.contains(s))
        || keys && digit && !value.contains('\\') && !value.starts_with("0x") && of_key(&low);
    if hide && !value.is_empty() {
        format!("{name}=•••")
    } else {
        word.to_owned()
    }
}

/// Ключ продукта: `XXXXX-XXXXX-XXXXX-XXXXX-XXXXX` и похожие.
fn product_key(word: &str) -> bool {
    let groups: Vec<&str> = word.split('-').collect();
    let size = groups[0].len();
    groups.len() >= 3
        && (4..=8).contains(&size)
        && groups.iter().all(|g| {
            g.len() == size
                && g.chars()
                    .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
        })
        && word.contains(|c: char| c.is_ascii_digit())
}

/// Случайная строка: буквы и цифры вперемешку. «`MicrosoftVisualC2015Runtime`» ею не считается.
fn random(part: &str) -> bool {
    let kinds: Vec<bool> = part.chars().map(|c| c.is_ascii_digit()).collect();
    part.len() >= RANDOM && kinds.windows(2).filter(|w| w[0] != w[1]).count() >= 4
}

#[cfg(test)]
mod tests {
    use super::{HIDDEN, veil, window, without_passwords};

    #[test]
    fn secrets_are_hidden_and_error_codes_stay() {
        for (text, secret) in [
            (
                "Ключ продукта Windows: W269N-WFGWX-YVC9B-4J6C9-T83GX не подошёл",
                "W269N",
            ),
            ("Неверный ключ: ab12", "ab12"),
            ("Пароль от сети: qwerty не принят", "qwerty"),
            ("login failed password=hunter2", "hunter2"),
            ("Код подтверждения 482913 устарел", "482913"),
            ("401 for sk-ant-api03-a8Zk2Lm9Qp4Xw7Rt1", "a8Zk2Lm9"),
            ("GET https://a.ru/x?session=1f2e failed", "1f2e"),
            ("Нет доступа к C:\\Users\\ivan\\save.dat", "ivan"),
        ] {
            let out = veil(text);
            assert!(!out.contains(secret) && out.contains("•••"), "{out}");
        }
        for text in [
            "Код ошибки: 1603, 0x80070643",
            "Не найдена api-ms-win-crt-runtime-l1-1-0.dll или MSVCP140_ATOMIC_WAIT.dll",
            "Ключ реестра: HKEY_LOCAL_MACHINE\\SOFTWARE\\App2 не открыт",
            "D:\\Игры\\GTA5.exe\nповреждён",
        ] {
            assert_eq!(veil(text), text);
        }
    }

    /// В документе прячется пароль, а числа и слова рядом с «ключом» и «кодом» остаются.
    #[test]
    fn a_document_keeps_its_numbers_without_passwords() {
        let text = "Пароль от сети: qwerty7\nКлючевая ставка: 21 %\nКод | Цена\n482913 | 500";
        let out = without_passwords(text);
        assert_eq!(out, text.replace("qwerty7", "•••"));
        let key = without_passwords("ключ sk-ant-api03-a8Zk2Lm9Qp4Xw7Rt1");
        assert!(!key.contains("a8Zk2Lm9"), "{key}");
    }

    /// Пароли в столбце, рядом с подписью и в csv из браузера; остальные ячейки целы.
    #[test]
    fn a_column_of_passwords_is_hidden() {
        for (text, out) in [
            (
                "Столбцы: Сайт | Пароль | Вход\n2. Почта | кот и пёс | ivan\n3. Банк |  | anna",
                "Столбцы: Сайт | Пароль | Вход\n2. Почта | ••• | ivan\n3. Банк |  | anna",
            ),
            (
                "1. Пароль | Сайт\n2. лето | почта\n\n2. лето | море",
                "1. Пароль | •••\n2. ••• | почта\n\n2. лето | море",
            ),
            ("Логин | ivan\nПароль | лето", "Логин | ivan\nПароль | •••"),
            (
                "name,url,username,password\na,b.de,ivan,qwerty\n\"c, d\",e.de,anna,leto",
                "name,url,username,password\na,b.de,ivan,•••\n\"c, d\",e.de,•••,•••",
            ),
            ("Пароль от сети qwerty12", "Пароль от сети •••"),
        ] {
            assert_eq!(without_passwords(text), *out);
        }
        let plain = "Пароль меняют раз в 90 дней, на Windows 11 тоже, и пишут на A4";
        assert_eq!(without_passwords(plain), plain);
        // Слово «пароль» внутри самого пароля, строка из одной ячейки, пустая строка, json и xml.
        for (text, shut) in [
            (
                "1. Сайт | Пароль | Вход\n2. Почта | Password123! | ivan",
                "Password123",
            ),
            ("1. Сайт | Пароль\n2. Заметка\n3. Банк | лето", "лето"),
            (
                "url,username,password\nb.de,ivan,Password1\n\nc.de,anna,leto",
                "leto",
            ),
            ("url;login;Passwort\nb.de;ivan;password1", "password1"),
            (r#"{"user":"ivan","password":"qwe\"rty","a":1}"#, "rty"),
            ("<password>qwerty</password>", "qwerty"),
        ] {
            let out = without_passwords(text);
            assert!(out.contains(HIDDEN) && !out.contains(shut), "{out}");
        }
        let plain = r#"{"user":"ivan","token_count":7,"note":"как сменить пароль"}"#;
        assert_eq!(without_passwords(plain), plain);
    }

    #[test]
    fn a_password_after_a_dash_and_the_code_of_a_card_are_hidden() {
        for (text, out) in [
            ("Пароль - qwerty", "Пароль - •••"),
            ("Kennwort — Sommer", "Kennwort — •••"),
            ("PIN: 4412, дальше текст", "PIN: ••• дальше текст"),
            ("Пин-код — 4412", "Пин-код — •••"),
            ("CVV 123", "CVV •••"),
        ] {
            assert_eq!(without_passwords(text), out);
        }
        for text in [
            "Пароль - это набор знаков",
            "PIN 13 на плате это светодиод, PIN 5 питание",
            "Pinguine 2024",
        ] {
            assert_eq!(without_passwords(text), text);
        }
    }

    #[test]
    fn a_login_code_is_hidden_and_an_error_number_is_not() {
        for text in [
            "Ваш код: 482913",
            "Ваш код:\n4829",
            "Введите код 482 913 из СМС",
            "Код 482-913 никому не сообщайте",
            "482913 is your verification code",
            "Your Google code: G-482913",
            "Ошибка входа. Ваш код 482913 устарел",
            "Security code: 4F7K2Q",
            "PIN 4829 неверный",
        ] {
            let out = veil(text);
            let left = out.chars().filter(char::is_ascii_digit).count();
            assert!(left == 0 && out.contains("•••"), "{out}");
        }
        for text in [
            "Ошибка 1603",
            "Код: 1603",
            "Код исключения: 0xc0000005",
            "Код ошибки: 80070005, 0x80070005",
            "Ваш компьютер не обновлён. Код: 1603",
            "Installer returned code 1618. Exit code 1603",
            "Ошибка входа 1326. Код события 100021",
            "Сборка 10.0.19041 от 2026-12-24, порт 8080",
        ] {
            assert_eq!(veil(text), text);
        }
        let (title, text) = window("Ваш код", "482913");
        assert_eq!((&*title, &*text), ("Ваш код", "•••"));
    }

    #[test]
    fn the_owner_and_the_file_are_not_named() {
        for (text, out) in [
            (
                "Нет доступа к C:\\Users\\Иван Петров\\AppData\\app.dll",
                "Нет доступа к C:\\Users\\•••\\AppData\\app.dll",
            ),
            (
                "Папка C:\\Users\\Иван Петров не найдена, ошибка 3",
                "Папка C:\\Users\\••• не найдена, ошибка 3",
            ),
            (
                "Не удалось открыть Договор Иванова об открытии счёта.docx: код 0x80070005",
                "Не удалось открыть файл .docx: код 0x80070005",
            ),
            (
                "Файл «C:\\Users\\Иван Петров\\Развод\\иск (1).PDF» занят",
                "Файл «файл .pdf» занят",
            ),
            (
                "Excel не может открыть файл 'Зарплаты.xlsx'",
                "Excel не может открыть файл 'файл .xlsx'",
            ),
            ("Отчёт Иванова И. И..xlsx - Excel", "файл .xlsx - Excel"),
            (
                "Ошибка 1603 при записи файла план.zip",
                "Ошибка 1603 при записи файла .zip",
            ),
        ] {
            assert_eq!(veil(text), out);
        }
        for text in [
            "Не найден C:\\Windows\\System32\\license.rtf",
            "Программа Отчёт.docx.exe остановлена, модуль ntdll.dll",
            "Формат .docx или *.pdf не поддерживается",
            "C:\\Users\\Public\\Desktop недоступен",
        ] {
            assert_eq!(veil(text), text);
        }
    }
}
