//! Чья это страница: личные сайты и окна, поле пароля, адрес в строке браузера.

use alfred_app_maps::{
    Personal, exam_path, host_privacy, messages_path, page_privacy, path_privacy, pay_path,
    private_host, sure_guards, title_guards,
};
use alfred_desktop::{UiElement, UiRect, UiRole};
use alfred_domain::Guard;
use alfred_intent::{bare_host, shown_host};

use crate::screen::leave::Leave;

/// Личный ли сайт: по заголовку или по адресу.
#[must_use]
pub fn private_site(url: &str, title: &str) -> bool {
    let host = bare_host(url);
    private_host(&host) || private_host(&shown_host(&host)) || private_name(&host, title)
}

/// Личный ли сайт по словам: в заголовке или в самом имени сайта.
fn private_name(host: &str, title: &str) -> bool {
    host.is_empty() || !name_guards(host, title, title_guards).is_empty()
}

/// Чем проверяются слова: [`title_guards`] строго, [`sure_guards`] для просьбы хозяина.
type Words = fn(&str) -> Vec<Guard>;

/// Что личного в словах заголовка и имени сайта.
fn name_guards(host: &str, title: &str, words: Words) -> Vec<Guard> {
    let shown = shown_host(host);
    let mut found = words(title);
    found.extend(words(&shown.replace(['.', '-'], " ")));
    // `online.sberbank.ru`: части адреса порознь.
    found.extend(shown.split(['.', '-']).flat_map(words));
    found
}

/// Метка частного окна в заголовке или на кнопке.
pub(crate) fn private_mark(text: &str) -> bool {
    let low = text.to_lowercase();
    ["inprivate", "incognito", "инкогнито", "inkognito"]
        .iter()
        .any(|m| low.contains(m))
        || [
            "private browsing",
            "private window",
            "приватный просмотр",
            "приватное окно",
            "частное окно",
            "privater modus",
            "privates fenster",
        ]
        .iter()
        .any(|m| low.contains(m))
}

/// Кнопка частного окна. Подпись не длиннее, чем бывает у неё: имена закладок бывают любыми.
pub(crate) fn private_button(el: &UiElement) -> bool {
    const MARK_CHARS: usize = 40;
    el.role == UiRole::Button && el.name.chars().count() <= MARK_CHARS && private_mark(&el.name)
}

/// Заголовок без имени самого браузера: «Чат - Google Chrome» это страница «Чат».
pub(crate) fn page_title(title: &str) -> &str {
    [" - ", " – ", " — "]
        .iter()
        .filter_map(|sep| title.rfind(sep))
        .max()
        .map_or(title, |at| &title[..at])
}

/// Что личного в заголовке окна браузера.
pub(super) fn window_title_guards(title: &str) -> Vec<Guard> {
    let page = page_title(title);
    let named = [" - ", " – ", " — ", " | "]
        .iter()
        .any(|s| page.contains(s));
    let mut found = sure_guards(title);
    // Одно-два слова это имя сайта («Чат», «Сообщения»), длинный заголовок это статья.
    if named || page.split_whitespace().count() <= 2 {
        found.extend(sure_guards(page));
    }
    found
}

/// Поле пароля на странице.
pub(in crate::screen) fn password_field(el: &UiElement) -> bool {
    let low = el.name.to_lowercase();
    el.role == UiRole::Edit
        && ["парол", "passwor", "passwort", "kennwort", "passcode"]
            .iter()
            .any(|m| low.contains(m))
}

/// Поле сообщения: на странице соцсети открыта переписка.
pub(in crate::screen) fn message_field(el: &UiElement) -> bool {
    let low = el.name.to_lowercase();
    matches!(el.role, UiRole::Edit | UiRole::ComboBox)
        && ["сообщени", "messag", "nachricht"]
            .iter()
            .any(|m| low.contains(m))
}

/// Что стоит в строке браузера.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Address {
    /// Сайт.
    Site(String),
    /// Файл с диска, открытый в браузере.
    File(String),
}

impl Address {
    /// `None`: это не адрес (слова поиска, служебная страница браузера).
    pub(super) fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let low = text.to_lowercase();
        let disk = matches!(low.as_bytes(), [d, b':', b'/' | b'\\', ..] if d.is_ascii_alphabetic());
        if disk || low.starts_with("file:") {
            return Some(Self::File(text.to_owned()));
        }
        if let Some((scheme, _)) = low.split_once("://")
            && !matches!(scheme, "http" | "https")
        {
            return None;
        }
        let host = bare_host(text);
        let name = host.split(':').next().unwrap_or("");
        (name == "localhost" || name.trim_matches('.').contains('.'))
            .then(|| Self::Site(text.to_owned()))
    }

    /// Адрес для записи: без того, что после «?» и «#», там бывают ключи входа.
    pub(super) fn text(&self) -> &str {
        match self {
            Self::Site(text) => text.split(['?', '#']).next().unwrap_or(""),
            Self::File(text) => text,
        }
    }

    /// Та же ли это страница: переход к её разделу меняет в адресе только хвост после «#».
    pub(super) fn same_page(&self, now: &Self) -> bool {
        // «#История» место на этой странице, а «#/cart» и «#inbox/…» уже другая.
        fn page(url: &str) -> &str {
            match url.split_once('#') {
                Some((page, place)) if !place.contains(['/', '!']) => page,
                _ => url,
            }
        }
        match (self, now) {
            (Self::Site(then), Self::Site(now)) => page(then) == page(now),
            _ => self == now,
        }
    }

    /// Полный путь PDF с этого компьютера, открытого в браузере.
    pub(super) fn pdf(&self) -> Option<String> {
        let Self::File(text) = self else {
            return None;
        };
        let text = text.split(['?', '#']).next().unwrap_or("");
        let path = match text.get(..5) {
            // Два слеша это имя чужого компьютера, на диск ведут три.
            Some(scheme) if scheme.eq_ignore_ascii_case("file:") => {
                text[5..].strip_prefix("///")?
            }
            _ => text,
        };
        // Буква диска или, вне Windows, корень.
        let path = if path.as_bytes().get(1) == Some(&b':') {
            path.to_owned()
        } else {
            format!("/{}", path.trim_start_matches('/'))
        };
        let path = decoded(&path);
        path.to_lowercase().ends_with(".pdf").then_some(path)
    }

    /// Соцсеть: рядом с лентой может быть открыта переписка.
    pub(super) fn social(&self) -> bool {
        matches!(self, Self::Site(url) if host_privacy(&bare_host(url)) == Personal::Social)
    }

    /// Личная ли страница. Строгая проверка: для адреса, который запоминают или открывают.
    pub(super) fn private(&self, title: &str) -> bool {
        self.closed(title, Leave::unasked())
            || self
                .found(title, false, title_guards)
                .is_none_or(|g| !g.is_empty())
    }

    /// Что личного на странице, по пунктам таблицы защиты. `None`: закрыта всегда.
    /// `asked`: хозяин сам просит о ней, и урок внутри учебного кабинета не личный.
    /// Слово, которое бывает и в обычном заголовке, страницу не закрывает: вход виден по полю
    /// пароля, банк по адресу.
    pub(super) fn guards(&self, title: &str, asked: bool) -> Option<Vec<Guard>> {
        self.found(title, asked, sure_guards)
    }

    /// То же строго: сюда набирают пароль хозяина.
    pub(super) fn strict_guards(&self, title: &str) -> Option<Vec<Guard>> {
        self.found(title, true, title_guards)
    }

    fn found(&self, title: &str, asked: bool, words: Words) -> Option<Vec<Guard>> {
        let url = match self {
            // Своя программа на этом компьютере («localhost:3000») это работа хозяина.
            Self::Site(url) if own_server(&bare_host(url)) => return Some(words(title)),
            Self::Site(url) => url,
            Self::File(path) => return Some(words(&path.replace(['/', '\\', '_'], " "))),
        };
        let host = bare_host(url);
        if host.is_empty() || local(&host) {
            return None;
        }
        let mut found = name_guards(&host, title, words);
        for kind in [
            host_privacy(&host),
            host_privacy(&shown_host(&host)),
            section(url, asked),
        ] {
            match kind {
                Personal::Bank => found.push(Guard::Bank),
                Personal::Secrets => found.push(Guard::Secrets),
                Personal::Chats => found.push(Guard::Chats),
                Personal::Social if messages_path(url) => found.push(Guard::Chats),
                Personal::Social | Personal::OnRequest | Personal::No => {}
            }
        }
        Some(found)
    }

    /// Закрыта ли страница для мозга при таком разрешении хозяина.
    pub(super) fn closed(&self, title: &str, leave: Leave) -> bool {
        let kind = match self {
            Self::Site(url) if !own_server(&bare_host(url)) => {
                let host = bare_host(url);
                host_privacy(&host)
                    .max(host_privacy(&shown_host(&host)))
                    .max(section(url, leave.shows_work()))
            }
            Self::Site(_) | Self::File(_) => Personal::No,
        };
        let shut = match kind {
            Personal::No => false,
            Personal::OnRequest | Personal::Social => !leave.shows_work(),
            Personal::Chats | Personal::Bank | Personal::Secrets => !leave.asked,
        };
        // Оплату мозг сам не открывает: о ней говорит хозяин.
        let pays = leave.only_wanted() && matches!(self, Self::Site(url) if pay_path(url));
        shut || pays
            || self
                .guards(title, leave.shows_work())
                .is_none_or(|g| !leave.opens(&g))
    }

    /// Идёт попытка теста.
    pub(super) fn exam(&self) -> bool {
        matches!(self, Self::Site(url) if exam_path(url))
    }
}

/// `%D0%9A` буквами.
fn decoded(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&b, tail)) = rest.split_first() {
        let code = tail.get(..2).filter(|_| b == b'%');
        let code = code.and_then(|c| std::str::from_utf8(c).ok());
        if let Some(byte) = code.and_then(|c| u8::from_str_radix(c, 16).ok()) {
            out.push(byte);
            rest = &tail[2..];
        } else {
            out.push(b);
            rest = tail;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Личный ли раздел сайта.
fn section(url: &str, asked: bool) -> Personal {
    if asked {
        page_privacy(url)
    } else {
        path_privacy(url)
    }
}

/// Сервер на этом же компьютере.
fn own_server(host: &str) -> bool {
    let name = host.split(':').next().unwrap_or("");
    name == "localhost" || name == "127.0.0.1" || name.ends_with(".localhost")
}

/// Страница домашней сети: роутер, камера, хранилище. Числовой адрес тоже.
fn local(host: &str) -> bool {
    let name = host.split(':').next().unwrap_or("");
    name.parse::<std::net::Ipv4Addr>().is_ok()
        || [".local", ".lan", ".home", ".internal", ".home.arpa"]
            .iter()
            .any(|z| name.ends_with(z))
}

/// Стоит ли поле целиком выше страницы. Поле, наполовину ушедшее за её край, чужое. Страницы в
/// снимке нет: различить нельзя, подходит любое.
pub(super) fn above(el: &UiElement, page: Option<UiRect>) -> bool {
    page.is_none_or(|p| el.rect.is_some_and(|r| !r.is_empty() && r.bottom <= p.top))
}

/// Поле ввода самого браузера: над страницей, сбоку от неё или неизвестно где. Поле страницы,
/// уехавшее вниз при прокрутке, остаётся её полем.
pub(super) fn own_field(el: &UiElement, page: Option<UiRect>) -> bool {
    let beside = |(r, p): (UiRect, UiRect)| r.right <= p.left || r.left >= p.right;
    matches!(el.role, UiRole::Edit | UiRole::ComboBox)
        && (above(el, page) || el.rect.zip(page).is_none_or(beside))
}

/// Лежит ли элемент внутри страницы. Без места на экране решить нельзя: считаем, что снаружи.
pub(super) fn within(el: &UiElement, page: Option<UiRect>) -> bool {
    el.rect.zip(page).is_some_and(|(r, p)| {
        r.top >= p.top && r.bottom <= p.bottom && r.left >= p.left && r.right <= p.right
    })
}
