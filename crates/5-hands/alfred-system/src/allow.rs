//! Белый список разделов реестра, куда крейту можно писать. Только HKCU, без прав администратора.
//! Защита, UAC, брандмауэр и политики сюда не входят и не войдут: тест это держит.

/// Одна разрешённая цель записи: раздел внутри HKCU и имя значения (`None` — любое значение раздела).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegTarget {
    /// Путь раздела внутри HKCU.
    pub key: &'static str,
    /// Имя значения; `None` — все значения раздела (роли курсоров).
    pub name: Option<&'static str>,
}

/// Тема: приложения.
pub const APPS_LIGHT: RegTarget = RegTarget {
    key: r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
    name: Some("AppsUseLightTheme"),
};
/// Тема: система.
pub const SYSTEM_LIGHT: RegTarget = RegTarget {
    key: r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
    name: Some("SystemUsesLightTheme"),
};
/// Роли курсоров.
pub const CURSORS: RegTarget = RegTarget {
    key: r"Control Panel\Cursors",
    name: None,
};
/// Размер курсора (специальные возможности).
pub const CURSOR_SIZE: RegTarget = RegTarget {
    key: r"Software\Microsoft\Accessibility",
    name: Some("CursorSize"),
};
/// Масштаб текста (специальные возможности).
pub const TEXT_SCALE: RegTarget = RegTarget {
    key: r"Software\Microsoft\Accessibility",
    name: Some("TextScaleFactor"),
};

/// Всё, что разрешено писать. Ничего другого `Guarded` не пропустит.
pub const ALLOWED: &[RegTarget] = &[APPS_LIGHT, SYSTEM_LIGHT, CURSORS, CURSOR_SIZE, TEXT_SCALE];

/// Подстроки, которых нет ни в одном разрешённом пути (проверяется при сборке).
const FORBIDDEN: &[&str] = &[
    "defender", "policies", "firewall", "system\\", "winlogon", "uac", "security", "hklm",
];

const fn contains(hay: &[u8], needle: &[u8]) -> bool {
    if needle.len() > hay.len() {
        return false;
    }
    let mut i = 0;
    while i + needle.len() <= hay.len() {
        let mut j = 0;
        while j < needle.len() && hay[i + j].to_ascii_lowercase() == needle[j] {
            j += 1;
        }
        if j == needle.len() {
            return true;
        }
        i += 1;
    }
    false
}

const fn list_is_clean() -> bool {
    let mut i = 0;
    while i < ALLOWED.len() {
        let mut f = 0;
        while f < FORBIDDEN.len() {
            if contains(ALLOWED[i].key.as_bytes(), FORBIDDEN[f].as_bytes()) {
                return false;
            }
            f += 1;
        }
        i += 1;
    }
    true
}

// Если кто-то добавит в список опасный раздел, крейт не соберётся.
const _: () = assert!(list_is_clean(), "в белом списке реестра запретный раздел");

/// Пускает ли белый список запись в `key`/`name`.
pub fn is_allowed(key: &str, name: &str) -> bool {
    ALLOWED.iter().any(|t| {
        t.key.eq_ignore_ascii_case(key) && t.name.is_none_or(|n| n.eq_ignore_ascii_case(name))
    })
}
