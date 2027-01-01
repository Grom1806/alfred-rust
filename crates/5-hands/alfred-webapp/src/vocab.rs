//! Что значит подпись кнопки или ссылки на ЛЮБОМ сайте: общие слова интерфейсов (русский,
//! английский, немецкий), а не слова одной платформы. Отсюда и опасность: удалить, опубликовать,
//! отправить и заплатить не нажимаются при обучении и остаются под защитой.

use alfred_domain::{Reversibility, site_risk};
use serde::{Deserialize, Serialize};

/// Что делает элемент по смыслу подписи.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Act {
    /// Создать новое: «Добавить», «Новая запись», «Add new».
    Create,
    /// Сохранить без выхода наружу: «Сохранить», «Save draft», «Apply».
    Save,
    /// Изменить существующее: «Редактировать», «Edit», «Bearbeiten».
    Edit,
    /// Удалить, убрать в корзину, архивировать.
    Delete,
    /// Отключить, сбросить, установить, одобрить, вернуть деньги, заблокировать: меняет состояние
    /// сайта или денег и не возвращается одним нажатием.
    Disable,
    /// Сделать видимым снаружи: «Опубликовать», «Publish», «Go live».
    Publish,
    /// Отправить наружу: письмо, заявку, приглашение.
    Send,
    /// Потратить деньги.
    Pay,
    /// Искать.
    Search,
    /// Фильтровать, сортировать.
    Filter,
    /// Следующая или предыдущая страница списка.
    Page,
    /// Настройки.
    Settings,
    /// Вход в учётную запись.
    Login,
    /// Выход из учётной записи.
    Logout,
    /// Загрузить файл.
    Upload,
    /// Скачать или экспортировать.
    Export,
    /// Отмена, закрытие, назад.
    Cancel,
    /// Подтвердить («Да», «OK»).
    Confirm,
    /// Раскрыть меню или раздел.
    Menu,
    /// Просмотр без изменений: «Просмотр», «Preview», «View».
    View,
}

/// Подписи (основы слов, нижний регистр) для каждого смысла. Порядок важен: раньше стоит то, что
/// опаснее и точнее («опубликовать» раньше «сохранить»).
const WORDS: &[(Act, &[&str])] = &[
    (
        Act::Pay,
        &[
            "оплат",
            "купить",
            "заказать",
            "оформить заказ",
            "пожертв",
            "pay",
            "buy now",
            "buy",
            "purchase",
            "checkout",
            "subscribe",
            "upgrade",
            "donate",
            "kaufen",
            "bezahlen",
        ],
    ),
    (
        Act::Delete,
        &[
            "удалить",
            "удален",
            "корзин",
            "очистить",
            "архив",
            "delete",
            "remove",
            "trash",
            "discard",
            "destroy",
            "löschen",
            "entfernen",
            "papierkorb",
        ],
    ),
    (
        Act::Disable,
        &[
            "отключить",
            "отключен",
            "деактив",
            "сбросить",
            "сброс",
            "установить",
            "одобрить",
            "вернуть деньги",
            "возврат",
            "заблокир",
            "disable",
            "deactivate",
            "reset",
            "install",
            "approve",
            "refund",
            "revoke",
            "block",
            "ban",
            "suspend",
            "activate",
            "deaktivieren",
            "zurücksetzen",
            "installieren",
            "sperren",
        ],
    ),
    (
        Act::Publish,
        &[
            "опубликов",
            "разместить",
            "запустить сайт",
            "publish",
            "go live",
            "launch",
            "release",
            "veröffentlich",
            "schedule",
            "запланировать",
        ],
    ),
    (
        Act::Send,
        &[
            "отправить",
            "разослать",
            "пригласить",
            "send",
            "invite",
            "submit order",
            "senden",
            "einladen",
        ],
    ),
    (
        Act::Logout,
        &[
            "выйти",
            "выход",
            "log out",
            "logout",
            "sign out",
            "signout",
            "abmelden",
        ],
    ),
    (
        Act::Login,
        &[
            "войти",
            "вход",
            "log in",
            "login",
            "sign in",
            "signin",
            "anmelden",
        ],
    ),
    (
        Act::Upload,
        &[
            "загрузить",
            "upload",
            "hochladen",
            "добавить файл",
            "add media",
            "choose file",
        ],
    ),
    (
        Act::Export,
        &["скачать", "экспорт", "export", "download", "herunterladen"],
    ),
    (
        Act::Create,
        &[
            "добавить",
            "создать",
            "новый",
            "новая",
            "новое",
            "add",
            "create",
            "new ",
            "new",
            "hinzufügen",
            "erstellen",
            "neu",
        ],
    ),
    (
        Act::Save,
        &[
            "сохранить",
            "применить",
            "обновить",
            "save",
            "update",
            "apply",
            "speichern",
            "übernehmen",
        ],
    ),
    (
        Act::Edit,
        &[
            "редактир",
            "изменить",
            "правка",
            "edit",
            "modify",
            "rename",
            "bearbeiten",
            "ändern",
        ],
    ),
    (
        Act::Search,
        &["поиск", "найти", "искать", "search", "find", "suchen"],
    ),
    (
        Act::Filter,
        &[
            "фильтр",
            "сортир",
            "filter",
            "sort",
            "apply filters",
            "sortieren",
        ],
    ),
    (
        Act::View,
        &[
            "просмотр",
            "посмотреть",
            "предпросмотр",
            "preview",
            "view",
            "ansehen",
            "vorschau",
        ],
    ),
    (
        Act::Page,
        &[
            "след",
            "пред",
            "далее",
            "next",
            "previous",
            "prev",
            "older",
            "newer",
            "weiter",
            "zurück",
        ],
    ),
    (
        Act::Settings,
        &[
            "настройк",
            "параметр",
            "settings",
            "options",
            "preferences",
            "einstellungen",
        ],
    ),
    (
        Act::Cancel,
        &[
            "отмен",
            "закрыть",
            "назад",
            "cancel",
            "close",
            "back",
            "dismiss",
            "abbrechen",
            "schließen",
        ],
    ),
    (
        Act::Confirm,
        &[
            "да",
            "подтвердить",
            "ок",
            "ok",
            "yes",
            "confirm",
            "continue",
            "ja",
        ],
    ),
    (
        Act::Menu,
        &["меню", "ещё", "еще", "menu", "more", "toggle", "menü"],
    ),
];

/// Начинается ли в подписи слово с такой основы: «ok» не входит в «book».
fn has_stem(low: &str, stem: &str) -> bool {
    low.match_indices(stem)
        .any(|(at, _)| !low[..at].ends_with(char::is_alphanumeric))
        // Короткие слова «да», «ok» только целиком: «ок» в «окно» не подтверждение.
        && (stem.chars().count() > 3
            || low
                .split(|c: char| !c.is_alphanumeric())
                .any(|w| w == stem))
}

/// Смысл подписи, если он есть. Ничего не нашлось: `None` (подпись не командная).
#[must_use]
pub fn classify(label: &str) -> Option<Act> {
    let low = label.trim().to_lowercase();
    if low.is_empty() {
        return None;
    }
    WORDS
        .iter()
        .find(|(_, stems)| stems.iter().any(|s| has_stem(&low, s)))
        .map(|(act, _)| *act)
}

/// Насколько нельзя вернуть нажатие: по смыслу и (для кнопок) по общей защите Альфреда, что строже.
#[must_use]
pub fn risk(label: &str, link: bool) -> Reversibility {
    let by_act = match classify(label) {
        Some(Act::Pay) => Reversibility::SpendsMoney,
        Some(Act::Delete | Act::Disable | Act::Publish | Act::Send | Act::Logout) => {
            Reversibility::Irreversible
        }
        _ => Reversibility::Reversible,
    };
    // Ссылку открывают по адресу, не нажимают: слово «posts» в меню не отправка. Общая защита
    // по подстрокам нужна кнопкам, которые нажимаются.
    if link {
        by_act
    } else {
        by_act.max(site_risk(label))
    }
}

/// Можно ли нажимать такое на чужом сайте ТОЛЬКО ЧТОБЫ ПОСМОТРЕТЬ: ничего не меняет, не
/// разрушает и не уходит наружу. «Сохранить» сюда не входит: оно меняет данные.
#[must_use]
pub fn safe_to_probe(label: &str, link: bool) -> bool {
    safe_in_sandbox(label, link) && classify(label) != Some(Act::Save)
}

/// Можно ли нажимать такое на своей учебной площадке: всё, что не уходит наружу, не разрушает и
/// не тратит деньги (сохранить можно, опубликовать и удалить нельзя и там).
#[must_use]
pub fn safe_in_sandbox(label: &str, link: bool) -> bool {
    risk(label, link) == Reversibility::Reversible
        && !matches!(
            classify(label),
            Some(Act::Login | Act::Upload | Act::Export | Act::Confirm)
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meaning_comes_from_words_in_three_languages() {
        assert_eq!(classify("Добавить запись"), Some(Act::Create));
        assert_eq!(classify("Add New Product"), Some(Act::Create));
        assert_eq!(classify("Speichern"), Some(Act::Save));
        assert_eq!(classify("Move to Trash"), Some(Act::Delete));
        assert_eq!(classify("Publish"), Some(Act::Publish));
        assert_eq!(classify("Save draft"), Some(Act::Save));
        assert_eq!(classify("Pay now"), Some(Act::Pay));
        assert_eq!(classify("Книга"), None);
        assert_eq!(classify("окно"), None);
        assert_eq!(classify("OK"), Some(Act::Confirm));
    }

    #[test]
    fn dangerous_never_probed() {
        for bad in [
            "Disable plugin",
            "Reset all data",
            "Одобрить",
            "Refund",
            "Delete",
            "Publish",
            "Опубликовать",
            "Buy now",
            "Log out",
            "Invite user",
            "Login",
        ] {
            assert!(!safe_to_probe(bad, false), "{bad}");
        }
        for good in ["Add New", "Search", "Settings", "Next"] {
            assert!(safe_to_probe(good, false), "{good}");
        }
        assert!(!safe_to_probe("Save draft", false));
        assert!(safe_in_sandbox("Save draft", false));
        assert_eq!(risk("Pay now", false), Reversibility::SpendsMoney);
        assert!(
            safe_to_probe("Posts", true),
            "пункт меню «Posts» не отправка"
        );
        assert!(
            !safe_to_probe("Add New Post", false),
            "кнопка со словом post под общей защитой"
        );
    }
}
