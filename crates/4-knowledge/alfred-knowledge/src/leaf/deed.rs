//! Запись дела для разбора. Живёт только в памяти: в ней просьба хозяина и всё, что было на экране,
//! поэтому ни на диск, ни в журнал она не пишется.

/// Ответ шага хранится не длиннее этого.
const MAX_ANSWER: usize = 400;
/// Экран хранится не длиннее этого.
const MAX_SCREEN: usize = 3_000;
/// Вся запись. Лишнее уходит с самых старых экранов, шаги остаются все.
const MAX_ALL: usize = 24_000;

use alfred_app_maps::{
    Personal, host_privacy, page_privacy, private_app, secret_app, title_guards,
};
use alfred_domain::{Guard, is_browser};

/// Части адреса, за которыми на любом сайте вход или оплата.
const DOORS: &[&str] = &[
    "login", "logon", "signin", "signup", "register", "auth", "oauth", "sso", "password",
    "anmelden", "checkout", "payment", "payments", "pay", "billing", "kasse", "bezahlen",
];

/// Видно ли, что листок здесь вести можно.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Door {
    Open,
    /// Браузер без заголовка и адреса: что открыто, неизвестно, поэтому тоже закрыто.
    Unseen,
    /// Деньги, пароли, вход или неизвестно что: листка здесь не бывает ни при какой настройке.
    Shut,
}

/// Программа или сайт, где идёт шаг.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// Ключ листка: имя программы или сайта, строчными.
    pub(super) key: Box<str>,
    /// Имя, как его видит человек.
    pub(super) name: Box<str>,
    /// Версия программы; у сайта её нет.
    pub(super) version: Box<str>,
    pub(super) site: bool,
    door: Door,
    /// Здесь мозг видит чужой текст и имена: сайты, почта, переписка, файлы.
    pub(super) private: bool,
}

impl Place {
    /// Программа `key` с именем `name`. Версия неизвестна: пусто.
    #[must_use]
    pub fn app(key: &str, name: &str, version: &str) -> Self {
        let (key, low) = (tidy_key(key), name.trim().to_lowercase());
        let shut = key.is_empty() || &*key == "unknown" || secret_app(&key) || secret_app(&low);
        let door = if is_browser(&key) || is_browser(&low) {
            Door::Unseen
        } else {
            Door::Open
        };
        Self {
            door,
            private: private_app(&key) || private_app(&low),
            key,
            name: name.trim().into(),
            version: version.trim().into(),
            site: false,
        }
        .shut(shut)
    }

    /// Сайт открытой страницы. Адрес нужен целиком: у обычного сайта закрыты вход и оплата.
    /// Страницу в браузере передавать только так; программа «chrome» без заголовка закрыта.
    #[must_use]
    pub fn site(url: &str) -> Self {
        let url = url.trim().to_lowercase();
        let bare = url.split_once("://").map_or(&*url, |(_, rest)| rest);
        let host = bare.split(['/', '?', '#']).next().unwrap_or_default();
        let host = host.rsplit('@').next().unwrap_or_default();
        let host = host.split(':').next().unwrap_or_default();
        let host = host.trim_start_matches("www.").trim_end_matches('.');
        let shut = host.is_empty()
            || secret_app(host)
            || door(bare)
            || host.split(['.', '-']).any(money_title)
            || host_privacy(host).max(page_privacy(&url)) >= Personal::Bank;
        Self {
            door: Door::Open,
            private: true,
            key: host.into(),
            name: host.into(),
            version: Box::default(),
            site: true,
        }
        .shut(shut)
    }

    /// Окно с заголовком `title`: банк или пароли в нём закрывают место, как и при чтении.
    #[must_use]
    pub fn titled(mut self, title: &str) -> Self {
        if self.door == Door::Unseen && !title.trim().is_empty() {
            self.door = Door::Open;
        }
        let shut = money_title(title);
        self.shut(shut)
    }

    /// Закрыть место, если чтение нашло там то, чего отсюда не видно: поле пароля, скрытый адрес.
    #[must_use]
    pub const fn shut(mut self, shut: bool) -> Self {
        if shut {
            self.door = Door::Shut;
        }
        self
    }

    /// Закрыто ли место.
    pub(super) const fn is_closed(&self) -> bool {
        !matches!(self.door, Door::Open)
    }

    /// Ключ листка.
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Версия программы; пусто: неизвестна.
    #[must_use]
    pub fn version(&self) -> &str {
        &self.version
    }

    /// Сайт ли это.
    #[must_use]
    pub const fn is_site(&self) -> bool {
        self.site
    }

    /// Видны ли здесь чужие имена и текст: сайт, почта, переписка, файлы.
    #[must_use]
    pub const fn is_private(&self) -> bool {
        self.private
    }
}

/// Вход или оплата в адресе без схемы: `shop.de/login`, `shop.de/checkout/payment`.
fn door(bare: &str) -> bool {
    let path = bare.split(['?', '#']).next().unwrap_or_default();
    path.split('/').skip(1).any(|part| {
        let part = part.replace(['-', '_'], "");
        let name = part.split('.').next().unwrap_or_default();
        DOORS.contains(&name)
    })
}

/// Банк, пароль или вход в заголовке или части имени сайта.
fn money_title(title: &str) -> bool {
    let shut = |g: &Guard| matches!(g, Guard::Bank | Guard::Secrets);
    title_guards(title).iter().any(shut)
}

pub(super) fn tidy_key(key: &str) -> Box<str> {
    key.trim().to_lowercase().into()
}

#[derive(Clone)]
pub(super) struct Step {
    pub(super) id: Box<str>,
    pub(super) place: usize,
    /// Строка Альфреда; пусто: это снимок экрана.
    pub(super) did: Box<str>,
    /// Что ответила программа или что было на экране. Цитаты берутся только отсюда.
    pub(super) saw: Box<str>,
}

/// Одно дело: просьба, шаги с номерами, экраны, сошлась ли сверка.
///
/// `Debug` нет намеренно: содержимое не должно попасть в журнал.
#[derive(Clone)]
pub struct Deed {
    mark: Box<str>,
    pub(super) asked: Box<str>,
    pub(super) places: Vec<Place>,
    pub(super) steps: Vec<Step>,
    pub(super) own: Vec<Box<str>>,
    pub(super) labels: Vec<Box<str>>,
    pub(super) proven: bool,
    pub(super) foreign: bool,
    pub(super) fixed: Option<Box<str>>,
    acts: usize,
    screens: usize,
}

impl Deed {
    /// Дело по просьбе `asked`. `mark` стоит перед номерами шагов, чтобы два дела не путались.
    #[must_use]
    pub fn new(mark: &str, asked: &str) -> Self {
        Self {
            mark: mark.into(),
            asked: asked.into(),
            places: Vec::new(),
            steps: Vec::new(),
            own: Vec::new(),
            labels: Vec::new(),
            proven: false,
            foreign: false,
            fixed: None,
            acts: 0,
            screens: 0,
        }
    }

    /// Просьба целиком: на первом экране хозяин мог ещё не договорить.
    pub fn ask(&mut self, asked: &str) {
        self.asked = asked.into();
    }

    /// Шаг в `place`: строка Альфреда и ответ программы.
    pub fn step(&mut self, place: &Place, did: &str, saw: &str) {
        self.acts += 1;
        let id = format!("{}{}", self.mark, self.acts);
        self.push(id, place, did, cut(saw, MAX_ANSWER));
    }

    /// Экран в `place`.
    pub fn screen(&mut self, place: &Place, saw: &str) {
        self.screens += 1;
        let id = format!("{}э{}", self.mark, self.screens);
        self.push(id, place, "", cut(saw, MAX_SCREEN));
    }

    fn push(&mut self, id: String, place: &Place, did: &str, saw: &str) {
        // Закрытый экран той же программы остаётся закрытым: банк не прячется за открытую страницу.
        let same = |p: &Place| p.key == place.key && p.is_closed() == place.is_closed();
        let known = self.places.iter().position(same);
        let place = known.unwrap_or_else(|| {
            self.places.push(place.clone());
            self.places.len() - 1
        });
        self.steps.push(Step {
            id: id.into(),
            place,
            did: cut(did, MAX_ANSWER).into(),
            saw: saw.into(),
        });
        let size = |s: &Step| s.did.len() + s.saw.len();
        let mut all: usize = self.steps.iter().map(size).sum();
        while all > MAX_ALL
            && let Some(old) = self.steps.iter().position(|s| s.did.is_empty())
        {
            all -= size(&self.steps.remove(old));
        }
    }

    /// Данные, а не программа: набранный текст, имя выбранной строки списка, чата, файла.
    /// В листок такие слова не попадут. Имена из списков и чатов передавать обязательно: строчными
    /// буквами («row лена») их больше ничто не узнает.
    pub fn own(&mut self, text: &str) {
        self.own.push(text.into());
    }

    /// Подпись самой программы: кнопка, поле, пункт меню, столбец, её сообщение. Имена из списков
    /// и содержимое документов сюда нельзя: имя собственное пускают в листок только отсюда.
    pub fn label(&mut self, text: &str) {
        self.labels.push(text.into());
    }

    /// Сверка сошлась. Без неё из дела ничего не берётся.
    pub fn prove(&mut self) {
        self.proven = true;
    }

    /// Мозг читал чужой текст: страницу, письмо, переписку. Строк «не пробовали» из такого дела не
    /// берём: цитат у них нет, и чужое указание осталось бы в листке.
    pub fn read_foreign(&mut self) {
        self.foreign = true;
    }

    /// Был ли перед мозгом чужой текст. Сайт, почта и переписка считаются и без отметки.
    pub(super) fn sees_foreign(&self) -> bool {
        self.foreign || self.places.iter().any(|p| p.private)
    }

    /// Хозяин поправил: «не так», «я просил другое».
    pub fn correct(&mut self, words: &str) {
        self.fixed = Some(words.into());
    }
}

fn cut(text: &str, max: usize) -> &str {
    text.char_indices()
        .nth(max)
        .map_or(text, |(at, _)| &text[..at])
}
