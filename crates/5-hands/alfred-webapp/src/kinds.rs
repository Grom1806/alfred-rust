//! Какой это вид страницы по её устройству: список, форма, редактор, настройки, вход, обзор.
//! Вид определяется формой страницы, а не названием платформы, поэтому одинаков для любой.

use serde::{Deserialize, Serialize};

use crate::model::Page;
use crate::vocab::{Act, classify};

/// Вид страницы.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Вход в учётную запись (есть поле пароля): Альфред сюда сам не входит.
    Login,
    /// Таблица или список строк.
    List,
    /// Форма с несколькими полями и кнопкой отправки.
    Form,
    /// Форма с большим полем текста (статья, описание товара, страница).
    Editor,
    /// Много полей и переключателей: настройки.
    Settings,
    /// Обзор: ссылки и сведения, без форм и таблиц.
    Overview,
    /// Страница с пустым или недоступным содержимым.
    Blank,
}

/// Сколько полей считается «настройками», а не формой записи.
const SETTINGS_FIELDS: usize = 8;

/// Вид страницы.
#[must_use]
pub fn kind_of(page: &Page) -> Kind {
    let fields: Vec<_> = page.forms.iter().flat_map(|f| f.f.iter()).collect();
    if fields
        .iter()
        .any(|f| f.x == 1 && f.t.as_ref() == "password")
    {
        return Kind::Login;
    }
    let usable = fields.iter().filter(|f| f.x == 0).count();
    // Кнопка отправки есть в форме или рядом с полями без формы (одностраничные панели).
    let has_submit = page.forms.iter().any(|f| !f.s.is_empty())
        || page.buttons.iter().any(|b| {
            b.d == 0
                && b.g.as_ref() != "nav"
                && matches!(classify(&b.n), Some(Act::Save | Act::Create | Act::Publish))
        });
    if fields.iter().any(|f| f.x == 0 && f.t.as_ref() == "editor") && usable >= 1 {
        return Kind::Editor;
    }
    if usable >= SETTINGS_FIELDS {
        return Kind::Settings;
    }
    let listed = page.tables.iter().any(|t| t.r > 0 || t.h.len() >= 2);
    if listed && usable <= 3 {
        return Kind::List;
    }
    if usable >= 2 && has_submit {
        return Kind::Form;
    }
    if listed {
        return Kind::List;
    }
    if usable >= 1 && has_submit {
        return Kind::Form;
    }
    if page.nav.len() + page.buttons.len() < 2 && page.count < 30 {
        return Kind::Blank;
    }
    Kind::Overview
}

/// Ключ страницы-образца: путь, где числа заменены на `:n`, а значения запроса длиннее 24
/// знаков и похожие на ключи отброшены. «/items/12/edit» и «/items/57/edit» одна страница.
#[must_use]
pub fn template_key(url: &str) -> String {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let mut out = String::with_capacity(url.len());
    for (i, seg) in path.split('/').enumerate() {
        if i > 0 {
            out.push('/');
        }
        if !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()) {
            out.push_str(":n");
        } else {
            out.push_str(seg);
        }
    }
    let mut kept: Vec<String> = query
        .split('&')
        .filter_map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            if k.is_empty() || secret_key(k) || v.len() > 24 {
                return None;
            }
            let v = if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) {
                ":n"
            } else {
                v
            };
            Some(format!("{k}={v}"))
        })
        .collect();
    kept.sort_unstable();
    if !kept.is_empty() {
        out.push('?');
        out.push_str(&kept.join("&"));
    }
    out
}

/// Имя параметра, которое несёт ключ, сессию или одноразовый знак: такой адрес не запоминаем и
/// не обходим.
#[must_use]
pub fn secret_key(key: &str) -> bool {
    let k = key.to_lowercase();
    [
        "nonce", "token", "sesskey", "csrf", "session", "auth", "key", "sig", "hash", "secret",
        "password",
    ]
    .iter()
    .any(|w| k.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Field, Form, Submit, Table};

    fn field(t: &str, x: u8) -> Field {
        Field {
            t: t.into(),
            x,
            ..Field::default()
        }
    }

    #[test]
    fn kind_comes_from_structure() {
        let login = Page {
            forms: vec![Form {
                f: vec![field("text", 0), field("password", 1)],
                ..Form::default()
            }],
            ..Page::default()
        };
        assert_eq!(kind_of(&login), Kind::Login);
        let list = Page {
            tables: vec![Table {
                r: 5,
                ..Table::default()
            }],
            ..Page::default()
        };
        assert_eq!(kind_of(&list), Kind::List);
        let editor = Page {
            forms: vec![Form {
                f: vec![field("text", 0), field("editor", 0)],
                s: vec![Submit::default()],
                ..Form::default()
            }],
            ..Page::default()
        };
        assert_eq!(kind_of(&editor), Kind::Editor);
        let settings = Page {
            forms: vec![Form {
                f: (0..9).map(|_| field("checkbox", 0)).collect(),
                ..Form::default()
            }],
            ..Page::default()
        };
        assert_eq!(kind_of(&settings), Kind::Settings);
        assert_eq!(kind_of(&Page::default()), Kind::Blank);
    }

    #[test]
    fn template_merges_numbered_pages_and_drops_secrets() {
        assert_eq!(
            template_key("/items/12/edit"),
            template_key("/items/57/edit")
        );
        assert_eq!(template_key("/p?id=5&_wpnonce=abc"), "/p?id=:n");
        assert_eq!(template_key("/a?b=2&a=x"), "/a?a=x&b=:n");
        assert!(secret_key("sesskey") && secret_key("_wpnonce") && !secret_key("page"));
    }
}
