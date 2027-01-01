//! Чей чат открыт. Пока мозг пишет черновик, хозяин может перейти в другой чат того же окна, и слова
//! для Анны достались бы Борису. Поэтому сверяются заголовок окна и имя чата.
//!
//! Имя чата берётся из шапки над полем сообщения. Где её не прочесть, хватает заголовка, в котором
//! сам чат («Анна – (2)»), а не программа (`WhatsApp`). Шапке верим, только если такая же строка есть в списке чатов: иначе это могла
//! быть кнопка, одинаковая во всех чатах.

use alfred_desktop::{Desktop, UiElement, UiRect, UiRole};
use alfred_domain::{Guard, WindowRef};

use super::draft::steady;
use super::page::{message_field, page_title};
use super::{ELEMENTS_WAIT, app_guards, elements_soon};
use crate::{Clock, Executor, IntentLog};

/// Шапка чата не ниже этого от верха своей части окна, в точках экрана.
const HEAD: i32 = 140;
/// Слова заголовка, которые есть у любой программы для переписки и чата не называют.
const COMMON: &[&str] = &[
    "chat",
    "chats",
    "чат",
    "чаты",
    "web",
    "desktop",
    "beta",
    "app",
    "business",
    "messenger",
    "message",
    "messages",
    "сообщения",
    "сообщение",
    "direct",
    "inbox",
    "входящие",
    "почта",
    "mail",
    "microsoft",
    "new",
    "новое",
    "me",
    "личное",
    "отправленные",
    "черновики",
    "drafts",
    "sent",
    "спам",
    "spam",
    "и",
    "and",
];

/// Место, где Альфред собрался нажать.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    title: Vec<String>,
    /// Имя чата; `None`: это не переписка или имени не узнать.
    pub(crate) chat: Option<String>,
    /// Переписка, а чей чат, неизвестно.
    pub(crate) unknown: bool,
}

/// Слова заголовка без числа непрочитанных: «(3) Анна» и «Анна – (4)» это одно окно.
fn title_words(title: &str) -> Vec<String> {
    words(&steady(title))
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Хватит ли заголовка, когда шапки не прочесть: в нём имя чата («Анна – (2)») или тема письма, а
/// программа не упомянута. Рядом с её именем лишнее слово бывает от неё же: `Rakuten Viber`,
/// «Почта - Иван Петров - Outlook».
fn names_chat(title: &[String], app: &str) -> bool {
    let app = app.to_lowercase();
    let program = |w: &String| {
        app.contains(w.as_str()) || app_guards(Some(w)).is_some_and(|g| g.contains(&Guard::Chats))
    };
    !title.iter().any(program) && title.iter().any(|w| !COMMON.contains(&w.as_str()))
}

/// Имя открытого чата по шапке над полем `field`.
fn head_of(all: &[UiElement], field: UiRect) -> Option<String> {
    let seen = |e: &UiElement| e.rect.filter(|r| !r.is_empty());
    // Часть окна с перепиской: над полем и не левее его больше, чем на кнопку «Прикрепить».
    let above: Vec<(&UiElement, UiRect)> = all
        .iter()
        .filter_map(|e| Some((e, seen(e)?)))
        .filter(|(_, r)| {
            r.bottom <= field.top && r.left >= field.left - HEAD && r.left < field.right
        })
        .collect();
    let top = above.iter().map(|(_, r)| r.top).min()?;
    let rows: Vec<Vec<String>> = all
        .iter()
        .filter(|e| {
            matches!(
                e.role,
                UiRole::ListItem | UiRole::TreeItem | UiRole::Hyperlink | UiRole::Tab
            )
        })
        .filter(|e| seen(e).is_some_and(|r| r.left < field.left - HEAD))
        .map(|e| words(&e.name))
        .collect();
    above
        .into_iter()
        .filter(|(_, r)| r.top - top <= HEAD)
        .filter(|(e, _)| {
            let name = words(&e.name);
            !name.is_empty() && rows.iter().any(|row| row.starts_with(&name))
        })
        .min_by_key(|(_, r)| (r.top, r.left))
        .map(|(e, _)| e.name.trim().to_owned())
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Что открыто в окне, куда уйдёт дело `guard`. Оплату и удаление вне переписки узнаём по одному
    /// заголовку.
    pub(crate) fn place_for(&self, window: WindowRef, guard: Guard) -> Place {
        let chats = self.desktop.window_exe(window).ok().flatten();
        let chats = app_guards(chats.as_deref()).is_some_and(|g| g.contains(&Guard::Chats));
        if !chats && guard != Guard::Send {
            let title = self.desktop.window_title(window).ok().flatten();
            return Place {
                title: title_words(&title.unwrap_or_default()),
                chat: None,
                unknown: false,
            };
        }
        self.place(window, None, || {
            self.hands
                .as_ref()
                .map_or_else(Vec::new, |h| elements_soon(h, window, ELEMENTS_WAIT))
        })
    }

    /// Чей чат открыт в окне с элементами `all`. `field`: поле, куда пойдёт текст; не названо, значит
    /// нижнее поле сообщения.
    pub(crate) fn place(
        &self,
        window: WindowRef,
        field: Option<&UiElement>,
        all: impl FnOnce() -> Vec<UiElement>,
    ) -> Place {
        let raw = self.desktop.window_title(window).ok().flatten();
        let raw = raw.unwrap_or_default();
        let exe = self.desktop.window_exe(window).ok().flatten();
        let exe = exe.as_deref().unwrap_or("");
        let browser = crate::tab_close::is_browser(&self.desktop, window);
        let shown = if browser { page_title(&raw) } else { &raw };
        let title = title_words(shown);
        let chats = app_guards(Some(exe)).is_some_and(|g| g.contains(&Guard::Chats));
        // Заголовок страницы бывает один на все чаты («Мессенджер»): там верим только шапке.
        let named = chats && !browser && names_chat(&title, exe);
        let all = all();
        let bottom = |e: &&UiElement| e.rect.map_or(i32::MIN, |r| r.top);
        let field = field.or_else(|| {
            let written = all.iter().filter(|e| message_field(e)).max_by_key(bottom);
            written.or_else(|| {
                let edits = all.iter().filter(|e| chats && e.role == UiRole::Edit);
                edits.max_by_key(bottom)
            })
        });
        let chat = field.and_then(|f| f.rect).and_then(|r| head_of(&all, r));
        // Обычная форма на странице или в программе это не переписка.
        let form = field.is_none() && !chats && !all.is_empty();
        Place {
            title,
            unknown: chat.is_none() && !named && !form,
            chat,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{head_of, names_chat, title_words};
    use alfred_desktop::{UiElement, UiRect, UiRole};

    #[test]
    fn a_title_is_compared_without_the_unread_count() {
        for (one, two, same) in [
            ("(3) Анна", "Анна", true),
            ("Анна – (12)", "Анна – (99+)", true),
            ("Анна", "Борис", false),
            ("Отдел (1 смена)", "Отдел (2 смена)", false),
        ] {
            assert_eq!(title_words(one) == title_words(two), same, "{one}, {two}");
        }
        for (title, exe, names) in [
            ("Анна – (2)", "telegram.exe", true),
            ("Чат | Анна | Microsoft Teams", "ms-teams.exe", false),
            ("(2) WhatsApp", "whatsapp.exe", false),
            ("Чат | Microsoft Teams", "ms-teams.exe", false),
            ("Входящие - me@site.example - Outlook", "outlook.exe", false),
            ("Почта - Иван Петров - Outlook", "olk.exe", false),
            ("Rakuten Viber", "viber.exe", false),
            ("Заказ - Сообщение (HTML)", "outlook.exe", true),
        ] {
            assert_eq!(names_chat(&title_words(title), exe), names, "{title}");
        }
    }

    #[test]
    fn the_head_is_a_chat_only_when_the_list_has_it() {
        let el = |name: &str, role, (left, top): (i32, i32)| {
            let mut e = UiElement::new([left, top].into(), name, role, true);
            e.rect = Some(UiRect {
                left,
                top,
                right: left + 200,
                bottom: top + 30,
            });
            e
        };
        let field = el("Введите сообщение", UiRole::Edit, (400, 900));
        let parts = [
            el("Поиск", UiRole::Button, (700, 60)),
            el("Анна", UiRole::Button, (420, 60)),
            // Имя над сообщением в середине чата шапкой не считается.
            el("Борис", UiRole::Text, (420, 500)),
            field.clone(),
        ];
        let name = |row: &str| {
            let mut all = parts.to_vec();
            all.push(el(row, UiRole::ListItem, (10, 200)));
            head_of(&all, field.rect?)
        };
        assert_eq!(name("Анна, привет, 12:30").as_deref(), Some("Анна"));
        assert_eq!(name("Борис, пока"), None);
    }
}
