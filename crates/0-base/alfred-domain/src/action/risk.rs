//! Насколько опасно действие: можно ли его вернуть и тратит ли оно деньги.
//! Решает по слову в команде и по настоящей подписи найденной кнопки.

use serde::{Deserialize, Serialize};

use crate::Guard;

/// Можно ли вернуть всё как было. По возрастанию опасности.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Reversibility {
    /// Можно вернуть без потерь (открыть окно, свернуть, в Корзину).
    #[default]
    Reversible,
    /// Нельзя вернуть (отправить, оплатить, удалить безвозвратно).
    Irreversible,
    /// Тратит деньги (оплатить, купить, перевести). Спрашивает «да» на всех уровнях, даже в Free.
    SpendsMoney,
}

/// Слова, по которым имя кнопки считается тратой денег. Основы слов, регистр не важен.
const MONEY_WORDS: &[&str] = &[
    "оплат",
    "купи",
    "купл",
    "заказат",
    "оформить заказ",
    "подтвердить заказ",
    "подтвердить покупку",
    "перевести деньги",
    "перевод денег",
    "перевести средства",
    "пожертв",
    "pay",
    "buy",
    "checkout",
    "purchase",
    "place order",
    "place your order",
    "donate",
    "kaufen",
    "kauf abschließen",
    "bezahl",
    "jetzt zahlen",
    "zahlungspflichtig",
    "bestellen",
    "bestellung aufgeben",
    "bestellung abschließen",
    "überweisen",
    "spenden",
];

/// Слова отправки наружу: вернуть отправленное нельзя.
const SEND_WORDS: &[&str] = &[
    "отправ",
    "опубликов",
    "send",
    "submit",
    "publish",
    "post",
    "abschicken",
    "verschicken",
    "veröffentlich",
];

/// Слова удаления.
const DELETE_WORDS: &[&str] = &["удал", "delete", "lösch"];

/// Нарисованные значки, как их называет мозг по картинке: отправка и удаление без слов. «Корзины»
/// здесь нет: в магазине это покупки, и лишний вопрос там мешал бы.
const DRAWN_ICONS: &[&str] = &[
    "самолетик",
    "paper plane",
    "paper airplane",
    "papierflieger",
    "мусорн",
    "trash can",
    "trash icon",
    "mülleimer",
];

/// Слова команд, после которых теряется несохранённое или сделанное не вернуть.
const DESTRUCTIVE_WORDS: &[&str] = &[
    "не сохраняя",
    "без сохранения",
    "закрыть без",
    "purge",
    "wipe",
    "discard",
    "without saving",
    "don't save",
    "revert",
    "empty",
    "uninstall",
    "shut down",
    "выключить компьютер",
    "verwerf",
    "nicht speichern",
    "ohne speichern",
    "ohne zu speichern",
    "deinstall",
    "herunterfahren",
];

/// Слова очистки: в документе её возвращает «отменить» («Очистить формат», «Сбросить масштаб»).
const CLEARING_WORDS: &[&str] = &[
    "сотри",
    "стереть",
    "очист",
    "сброс",
    "сбрось",
    "выброс",
    "erase",
    "remove",
    "clear",
    "reset",
    "entfern",
    "leeren",
    "zurücksetz",
];

/// Начала слов: после очистки этого «отменить» уже не поможет.
const CLEARED_FOR_GOOD: &[&str] = &[
    "корзин",
    "истори",
    "журнал",
    "данн",
    "настройк",
    "заводск",
    "аккаунт",
    "учетн",
    "учётн",
    "парол",
    "диск",
    "устройств",
    "чат",
    "переписк",
    "том",
    "раздел",
    "накопит",
    "флеш",
    "флэш",
    "карту",
    "карты",
    "карта",
    "карте",
    "баз",
    "репозитор",
    "проект",
    "компьютер",
    "trash",
    "bin",
    "history",
    "data",
    "settings",
    "factory",
    "account",
    "password",
    "disk",
    "device",
    "chat",
    "volume",
    "partition",
    "drive",
    "card",
    "hard",
    "database",
    "repo",
    "project",
    "pc",
    "computer",
    "laufwerk",
    "papierkorb",
    "verlauf",
    "daten",
    "einstellung",
    "werks",
    "konto",
];

/// Начала слов: части документа, удаление которых возвращает «отменить».
const PARTS_OF_DOCUMENT: &[&str] = &[
    "строк",
    "столб",
    "ячейк",
    "слайд",
    "фигур",
    "абзац",
    "формат",
    "фильтр",
    "границ",
    "разрыв",
    "row",
    "column",
    "cell",
    "slide",
    "shape",
    "paragraph",
    "background",
    "format",
    "filter",
    "border",
    "layer",
    "zeile",
    "spalte",
    "zelle",
    "folie",
    "absatz",
    "hintergrund",
    "ebene",
];
/// То же целыми словами: «слово», «словарь» и «фонд» начинаются так же.
const PARTS_WHOLE: &[&str] = &["фон", "слой", "слоя", "слои", "слоев", "слоёв"];
/// Начала слов рядом с ними.
const WHICH_PART: &[&str] = &[
    "выделен",
    "пуст",
    "эт",
    "selected",
    "blank",
    "the",
    "this",
    "leere",
];

/// Удаляется часть документа и ничего больше: «Удалить строку», «Delete selected rows». Любое
/// незнакомое слово («Удалить строку заказа») оставляет вопрос.
///
/// На сайте («удалить строку» в базе, «удалить фильтр» в почте) «отменить» обычно нет: там
/// решает [`site_risk`].
fn deletes_part(low: &str) -> bool {
    let mut part = false;
    low.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .all(|w| {
            let starts = |list: &[&str]| list.iter().any(|s| w.starts_with(s));
            let named = starts(PARTS_OF_DOCUMENT) || PARTS_WHOLE.contains(&w);
            part |= named;
            named || starts(DELETE_WORDS) || starts(WHICH_PART)
        })
        && part
}

/// К каким пунктам таблицы защиты относятся слова. Одна подпись бывает сразу о нескольких:
/// «Удалить и отправить». `site`: кнопка сайта, см. [`site_risk`].
pub(super) fn guards_of(words: &str, site: bool) -> Vec<Guard> {
    let low = words.to_lowercase();
    let low = HARMLESS.iter().fold(low, |s, w| without_word(&s, w));
    let has = |list: &[&str]| list.iter().any(|w| low.contains(w));
    [
        (Guard::Pay, has(MONEY_WORDS)),
        (Guard::Send, has(SEND_WORDS)),
        (
            Guard::Delete,
            has(DELETE_WORDS) && (site || !deletes_part(&low)) || clears_for_good(&low),
        ),
        (Guard::Lose, has(DESTRUCTIVE_WORDS)),
    ]
    .into_iter()
    .filter_map(|(guard, yes)| yes.then_some(guard))
    .collect()
}

/// Очистка того, что «отменить» не вернёт: «Erase volume», «Очистить историю».
fn clears_for_good(low: &str) -> bool {
    CLEARING_WORDS.iter().any(|w| low.contains(w)) && starts_word(low, CLEARED_FOR_GOOD)
}

/// Нужно ли на команду программы «да» хозяина: оплата, отправка, удаление насовсем, потеря
/// несохранённого. `words`: имя, фразы и пункты меню, каждое своей строкой. Мягче
/// [`command_risk`]: тот решает, что можно пробовать на уроке и без слова хозяина.
#[must_use]
pub fn deed_risk(words: &str) -> Reversibility {
    words
        .lines()
        .map(|line| {
            let low = line.to_lowercase();
            let has = |list: &[&str]| list.iter().any(|w| low.contains(w));
            let lost = has(DESTRUCTIVE_WORDS) || formats_disk(&low) || clears_for_good(&low);
            let named = classify_name(line);
            if lost {
                named.max(Reversibility::Irreversible)
            } else {
                named
            }
        })
        .max()
        .unwrap_or_default()
}

/// Как защита должна смотреть на команду программы с такими словами (имя, фразы, пункты меню):
/// правила нажатия плюс слова стирания и сброса. Строже правил нажатия, слабее никогда.
#[must_use]
pub fn command_risk(words: &str) -> Reversibility {
    match site_risk(words) {
        Reversibility::Reversible => {
            let low = words.to_lowercase();
            let has = |list: &[&str]| list.iter().any(|w| low.contains(w));
            if has(DESTRUCTIVE_WORDS) || has(CLEARING_WORDS) || formats_disk(&low) {
                Reversibility::Irreversible
            } else {
                Reversibility::Reversible
            }
        }
        other => other,
    }
}

/// Стирает ли команда диск: «Форматировать» без уточнения или вместе с диском. «Формат ячеек»,
/// «Формат по образцу» и «Information» это обычные команды.
fn formats_disk(low: &str) -> bool {
    const ALONE: &[&str] = &["форматировать", "отформатировать", "format", "formatieren"];
    const DISK: &[&str] = &[
        "диск",
        "том",
        "флеш",
        "карт",
        "sd",
        "card",
        "накопит",
        "раздел",
        "drive",
        "disk",
        "volume",
        "usb",
        "partition",
        "laufwerk",
        "datenträger",
    ];
    // «C:», буква диска отдельным словом.
    let letter = low.split_whitespace().any(|w| {
        let w = w.trim_matches(|c: char| !c.is_ascii_alphabetic() && c != ':');
        w.len() == 2 && w.starts_with(|c: char| c.is_ascii_alphabetic()) && w.ends_with(':')
    });
    ALONE.contains(&only_letters(low).as_str())
        || (starts_word(low, &["формат", "отформат", "format"])
            && (letter || starts_word(low, DISK)))
}

/// Начала слов, с которыми команда не идёт ни в текст для мозга, ни на учебный лист вдобавок к
/// [`command_risk`]: потерять работу, потратить или послать можно и без слова «удалить».
const KEPT_OUT: &[&str] = &[
    "сохран",
    "закры",
    "выход",
    "выйти",
    "печат",
    "замен",
    "перезапис",
    "удал",
    "корзин",
    "перезагруз",
    "перезапус",
    "установ",
    "позвон",
    "поделит",
    "отправ",
    "save",
    "close",
    "exit",
    "quit",
    "print",
    "replace",
    "overwrite",
    "restart",
    "reload",
    "reboot",
    "install",
    "uninstall",
    "unreg",
    "share",
    "call",
    "discard",
    "revert",
    "trash",
    "remove",
    "speicher",
    "schließ",
    "beenden",
    "druck",
    "ersetz",
    "überschreib",
    "neustart",
    "installier",
    "teilen",
    "anruf",
];

/// То же для выражений из нескольких слов.
const KEPT_OUT_PHRASES: &[&str] = &["отменить изменения", "sign out", "log out", "log off"];

/// Есть ли в подписи слово, с которого начинается одно из `starts`.
#[must_use]
pub fn starts_word(words: &str, starts: &[&str]) -> bool {
    words
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| starts.iter().any(|s| word.starts_with(s)))
}

/// Команда, которую программа не должна получить без слова хозяина: общий список для паспорта
/// программы и уроков.
#[must_use]
pub fn kept_out(words: &str) -> bool {
    let low = words.to_lowercase();
    command_risk(words) != Reversibility::Reversible
        || KEPT_OUT_PHRASES.iter().any(|w| low.contains(w))
        || starts_word(&low, KEPT_OUT)
}

/// Как защита должна смотреть на нажатие кнопки с таким именем.
///
/// Подстрока, а не целое слово: лучше лишний раз спросить «да», чем промахнуться
/// на «Оплатите» или «Отправить позже».
pub(super) fn classify_name(name: &str) -> Reversibility {
    let Some(low) = telling(name) else {
        return Reversibility::Reversible;
    };
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    if has(MONEY_WORDS) {
        Reversibility::SpendsMoney
    } else if has(SEND_WORDS) || (has(DELETE_WORDS) && !deletes_part(&low)) || clears_for_good(&low)
    {
        Reversibility::Irreversible
    } else {
        Reversibility::Reversible
    }
}

/// То же для места, которое программа не назвала: его описал мозг, и значок он зовёт по виду.
pub(super) fn drawn_risk(what: &str) -> Reversibility {
    let low = what.to_lowercase().replace('ё', "е");
    if DRAWN_ICONS.iter().any(|w| low.contains(w)) {
        classify_name(what).max(Reversibility::Irreversible)
    } else {
        classify_name(what)
    }
}

/// То же для кнопки сайта: удалённую там строку «отменить» не вернёт.
#[must_use]
pub fn site_risk(name: &str) -> Reversibility {
    let named = classify_name(name);
    if named == Reversibility::Reversible && deletes_part(&name.to_lowercase()) && deletes(name) {
        Reversibility::Irreversible
    } else {
        named
    }
}

/// Удаляет ли кнопка с такой подписью часть документа: решает, сайт это или программа.
pub(super) fn part_goes(name: &str) -> bool {
    classify_name(name) != site_risk(name)
}

/// Есть ли в подписи слово удаления.
#[must_use]
pub fn deletes(name: &str) -> bool {
    let low = name.to_lowercase();
    DELETE_WORDS.iter().any(|w| low.contains(w))
}

/// Папки и программы, чьё имя целиком похоже на команду: открыть их ничего не меняет.
const PLACES: &[&str] = &[
    "отправленные",
    "удаленные",
    "недавно удаленные",
    "удаленный рабочий стол",
    "подключение к удаленному рабочему столу",
    "deleted items",
    "recently deleted",
    "gelöschte elemente",
    "gelöschte objekte",
    "posteingang",
    "postausgang",
    "postfach",
];

/// Слова подписи через пробел, без чисел и знаков: «Удалённые (3)» это «удалённые».
fn only_letters(low: &str) -> String {
    low.split(|c: char| !c.is_alphabetic())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Безобидные слова, в которых спрятано слово опасности: «Posts» (раздел), «Postal», «Sendung
/// verfolgen» (где посылка), «Weiter einkaufen» (назад в магазин).
/// Вырезаются из подписи до проверки; всё остальное ищется подстрокой, «Resend», `PayPal` и
/// «btnSend» остаются опасными.
const HARMLESS: &[&str] = &[
    "posts",
    "postal",
    "postcode",
    "poster",
    "posteingang",
    "postausgang",
    "postfach",
    "postleitzahl",
    "sendung",
    "sendungen",
    "sendungsverfolgung",
    "einkaufen",
    // Порядок фигур на листе, а не письмо.
    "отправить назад",
    "отправить на задний план",
    "переместить назад",
    "send to back",
    "send backward",
];

/// Убрать слово целиком: с обеих сторон край строки или не буква и не цифра. Слитное имя
/// (`PostSubmit`) не режется.
fn without_word(text: &str, word: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(word) {
        let end = i + word.len();
        let before = rest[..i]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let after = rest[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        out.push_str(&rest[..i]);
        out.push_str(if before && after { " " } else { word });
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Подпись, по которой судим об опасности: без безобидных слов. `None`: это папка или программа.
fn telling(name: &str) -> Option<String> {
    let low = name.to_lowercase();
    if PLACES.contains(&only_letters(&low).replace('ё', "е").as_str()) {
        return None;
    }
    Some(HARMLESS.iter().fold(low, |s, w| without_word(&s, w)))
}

/// Отправляет ли кнопка что-то наружу или тратит деньги: такая бывает кнопкой по умолчанию.
#[must_use]
pub fn submits(name: &str) -> bool {
    let mut risky = MONEY_WORDS.iter().chain(SEND_WORDS);
    telling(name).is_some_and(|low| risky.any(|w| low.contains(w)))
}

/// Подпись ссылки длиннее этого (в знаках): заголовок статьи или письма, а не команда.
const LINK_TITLE: usize = 40;

/// Причина отказа: найденная кнопка опаснее того, о чём просили. Имени кнопки здесь нет.
pub const RISKY_FOUND: &str = "найденная кнопка опаснее названной";

/// Опасность найденного элемента по его настоящей подписи. Защита решала по сказанному слову, а
/// элемент ищется по части имени и по звучанию: «подтвердить» находит «Подтвердить и оплатить».
/// Поэтому перед нажатием настоящая подпись сверяется с тем, о чём спросили. Длинная подпись
/// ссылки не в счёт: «Как оплатить налоги» лишь открывает страницу.
#[must_use]
pub fn found_risk(name: &str, link: bool) -> Reversibility {
    if link && name.chars().count() > LINK_TITLE {
        Reversibility::Reversible
    } else {
        classify_name(name)
    }
}

/// [`found_risk`] для кнопки сайта.
#[must_use]
pub fn found_on_site(name: &str, link: bool) -> Reversibility {
    let risk = found_risk(name, link);
    if link && risk == Reversibility::Reversible && name.chars().count() > LINK_TITLE {
        risk
    } else {
        risk.max(site_risk(name))
    }
}
