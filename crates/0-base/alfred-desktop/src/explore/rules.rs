//! Правила обхода: опасные и прошлые имена, ключ раздела, что считать листом.

use super::{Info, Sub, UiRole, normalize};

/// Слова, с которых начинаются опасные имена: удаление, деньги, отправка, выход, форматирование.
pub(super) const DANGER: &[&str] = &[
    "удал",
    "стер",
    "очист",
    "оплат",
    "купи",
    "покуп",
    "отправ",
    "выход",
    "выйти",
    "выключ",
    "перезагруз",
    "форматир",
    "delet",
    "remov",
    "erase",
    "clear",
    "pay",
    "buy",
    "purchas",
    "send",
    "exit",
    "shutdown",
    "restart",
    "formatt",
    "formatier",
    "lösch",
    "entfern",
    "leeren",
    "kaufen",
    "bezahl",
    "bestell",
    "beenden",
    "abmeld",
    "herunterfahr",
    "neustart",
    "deinstall",
    "uninstall",
    "logout",
];
/// Опасные сочетания из нескольких слов.
pub(super) const DANGER_PHRASES: &[&str] = &[
    "sign out",
    "log out",
    "sign off",
    // «Формат» без диска это оформление: меню с ним раскрывать можно и нужно.
    "format disk",
    "format drive",
    "format volume",
    "format partition",
];

/// Опасно ли даже раскрывать пункт с таким именем.
pub fn danger_name(name: &str) -> bool {
    let n = normalize(name);
    n.split(' ')
        .any(|w| DANGER.iter().any(|d| w.starts_with(d)))
        || DANGER_PHRASES.iter().any(|p| n.contains(p))
}

/// Начала слов, которыми называют закрытие окна или документа.
pub(super) const CLOSING: &[&str] = &["закры", "close", "schließ", "schliess"];
/// Слова кнопки или вкладки, за которой открывается страница файла.
pub(super) const FILE_PAGE: &[&str] = &["файл", "file", "datei"];
pub(super) const FILE_PAGE_EXTRA: &[&str] = &["вкладка", "tab", "registerkarte"];
/// Так Windows называет строку системного меню окна.
pub(super) const SYSTEM_MENU: &str = "SystemMenuBar";

/// Чего обход не раскрывает и не выбирает вовсе: закрытие, страница файла (кнопка или вкладка на
/// весь экран с «Закрыть» и документами; обычное меню «Файл» раскрывается) и системное меню окна.
/// Для изучения программы это не нужно, а окно от этого пропадает.
pub(super) fn leaves(i: &Info) -> bool {
    let name = normalize(&i.name);
    let words = || {
        name.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
    };
    let closes = words().any(|w| CLOSING.iter().any(|c| w.starts_with(c)));
    let id = i.automation_id.as_deref().unwrap_or("");
    let file_page = matches!(i.role, UiRole::Button | UiRole::Tab | UiRole::Other)
        && (id.contains("FileTab")
            || words().any(|w| FILE_PAGE.contains(&w))
                && words().all(|w| FILE_PAGE.contains(&w) || FILE_PAGE_EXTRA.contains(&w)));
    closes || file_page || id == SYSTEM_MENU
}

/// Стоит ли элемент подсписка под системным меню окна.
pub(super) fn in_system_menu<E>(subs: &[Sub<E>], mut at: usize) -> bool {
    while let Some(up) = subs[at].parent {
        if subs[up].info.automation_id.as_deref() == Some(SYSTEM_MENU) {
            return true;
        }
        at = up;
    }
    false
}

/// Списки прошлого: недавние файлы, история, закладки. Под ними имена документов и страниц.
pub(super) const PAST: &[&str] = &[
    "recent",
    "недавн",
    "последн",
    "history",
    "журнал",
    "истори",
    "bookmark",
    "закладк",
];
/// То же по-немецки, по началу слова: «Verlauf» — история, а «Farbverlauf» — градиент.
pub(super) const PAST_STARTS: &[&str] = &["zuletzt", "letzte", "verlauf", "lesezeichen"];
/// «Открыть» со стрелкой показывает недавние файлы.
pub(super) const OPEN: &[&str] = &["открыть", "open", "öffnen"];

/// Список прошлого: недавние файлы, история, закладки.
pub fn past_name(name: &str) -> bool {
    let n = normalize(name);
    PAST.iter().any(|w| n.contains(w))
        || n.split(|c: char| !c.is_alphanumeric())
            .any(|w| PAST_STARTS.iter().any(|s| w.starts_with(s)))
}

/// Могут ли под пунктом с таким именем быть имена документов хозяина. Такой пункт не
/// раскрывается, а то, что под ним видно и так, в карту не идёт.
pub fn lists_documents(name: &str) -> bool {
    past_name(name) || OPEN.contains(&normalize(name).trim_end_matches('.'))
}

/// Ключ раздела по пути узла: первые два номера среди братьев. Раздел — единица, которую
/// изучают и пропускают целиком.
pub fn section_key(path: &[u16]) -> u32 {
    match path {
        [] => u32::MAX,
        [a] => (u32::from(*a) << 16) | 0xFFFF,
        [a, b, ..] => (u32::from(*a) << 16) | u32::from(*b),
    }
}

pub(super) const FNV_PRIME: u64 = 0x0100_0000_01b3;
pub(super) const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

pub(super) fn mix(h: u64, bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(h, |h, b| (h ^ u64::from(*b)).wrapping_mul(FNV_PRIME))
}

/// Какие виды входят в отпечаток структуры: подписи управления, не данные и не поля.
pub(super) const fn structural(role: UiRole) -> bool {
    !matches!(
        role,
        UiRole::Text
            | UiRole::Document
            | UiRole::ListItem
            | UiRole::TreeItem
            | UiRole::Hyperlink
            | UiRole::Edit
    )
}
