//! Контекст экрана для мозга: что сейчас впереди, что можно нажать, что запущено.
//!
//! Собирается из того, что уже под рукой (окно впереди, кэш снимка UI Automation, список
//! запущенных программ, вкладка браузера Альфреда), и укладывается в [`SCREEN_CHARS`] знаков
//! (около 600 токенов). Каждому показанному элементу выдаётся номер `#N`: мозг пишет
//! `press #12`, а исполнитель подставляет имя только из той же таблицы и только пока она свежая.
//!
//! Всё, что взято из окон (заголовки, имена, адрес), чужой текст: здесь оно очищается от
//! переводов строк и разделителей блока, а помечает его как данные тот, кто собирает запрос.
//! В журнал и историю этот текст не идёт.

pub(crate) mod about_world;
pub(crate) mod document;
pub(crate) mod draft;
pub(crate) mod error;
pub(crate) mod leave;
pub(crate) mod material;
pub(crate) mod opened;
pub(crate) mod page;
pub(crate) mod paper;
pub(crate) mod props;

mod ahead;
pub(crate) mod asked_file;
pub(crate) mod chats;
mod elements;
mod hidden;
pub(crate) mod letter_press;
mod letter_row;
mod packet;
mod seen;
pub(crate) mod sight;
mod states;
pub(crate) mod stood;
mod where_now;
mod whose_chat;

pub(crate) use ahead::Ahead;
use document::Paper;
pub use where_now::WhereNow;

pub(crate) use elements::role_word;
use elements::{
    Cand, SHOWN_MAX, as_shown, candidates, cap, choose, counts_of, focus_on, focus_text, left_out,
    rest_of_list,
};
use seen::{Seen, read_soon};

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use alfred_desktop::{Desktop, OwnerHand, UiElement, UiHands, UiRole};
use alfred_domain::{ActionKind, ActionOutcome, AppId, Guard, Proof, WindowRef};

use crate::{Clock, Executor, IntentLog};

/// Бюджет текста контекста в знаках: 3 знака на токен, 600 токенов.
pub const SCREEN_CHARS: usize = 1800;
/// Больше элементов не показываем.
const MAX_ELEMENTS: usize = 40;
/// Столько знаков сверх бюджета идёт на имена остальных строк списка: файлов открытой папки.
const LIST_CHARS: usize = 900;
/// Сколько знаков карты программы идёт мозгу (около 600 токенов).
const MAP_CHARS: usize = 1500;
/// Знаков на справку о незнакомой программе.
const BRIEF_CHARS: usize = 900;
/// Сколько знаков имён команд из файла программы идёт мозгу.
const FILE_CHARS: usize = 300;
/// Самое длинное имя элемента и заголовок в знаках.
pub(crate) const NAME_MAX: usize = 48;
const TITLE_MAX: usize = 70;
const URL_MAX: usize = 90;
/// Сколько символов подписей страницы из карты сайта идёт мозгу.
const LABELS_MAX: usize = 360;
/// Справка об изученном сайте в контексте мозга: около двухсот токенов, не больше.
const SITE_MAX: usize = 600;

/// Пределы для `look`: мозг сам спросил, можно показать больше и подождать дольше.
const LOOK_CHARS: usize = 5000;
const LOOK_ELEMENTS: usize = 120;
const LOOK_LIST: usize = 3000;
const LOOK_WAIT: Duration = Duration::from_secs(3);

/// Дольше элементы окна для контекста не ждём: мозг начинает отвечать без них. Большое окно руки
/// читают до нескольких секунд, и на голосовом ходе это было бы молчанием.
const ELEMENTS_WAIT: Duration = Duration::from_secs(1);

/// Собранный контекст в двух видах: полном и без текстов (для бесплатного облака).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenBuilt {
    /// Полный: программа, заголовки, элементы с номерами.
    pub full: String,
    /// Только виды и счётчики: ни заголовков, ни имён, ни адресов.
    pub redacted: String,
    /// Программа впереди (по исполняемому файлу, не по тексту окна).
    pub app: Option<AppId>,
    /// Сколько элементов получило номер.
    pub elements: usize,
    /// Сколько ушло на сборку.
    pub took: Duration,
    /// Снимок окна для мозга по картинке (`look image`): JPEG, только в памяти, один раз.
    pub image: Option<std::sync::Arc<[u8]>>,
}

/// Номер из плана не принят: таблица устарела или номера нет.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StaleScreen;

/// Элемент таблицы номеров.
#[derive(Debug, Clone)]
struct Entry {
    name: Box<str>,
    /// Какой это элемент окна: по нему номер находит своё место на снимке.
    id: Box<[i32]>,
    role: UiRole,
}

/// Таблица номеров последнего контекста.
#[derive(Debug, Default)]
pub(crate) struct ScreenRefs {
    window: Option<WindowRef>,
    entries: Vec<Entry>,
    /// Какой из них мозг назвал последним: по нему узнаётся нужный среди одноимённых.
    pointed: Option<usize>,
    /// То же, если он указал на снимке: имя и сам элемент.
    by_shot: Option<(Box<str>, Box<[i32]>)>,
    /// После действия, которое могло изменить окно, номера не принимаются.
    dirty: bool,
    /// Страница браузера хозяина на этом экране.
    page: Option<page::LastSeen>,
    /// Отпечаток последнего текста страницы, который получил мозг.
    read: u64,
    /// В окне есть поле пароля.
    login: bool,
    /// Приходит ли ещё эта страница.
    comes: page::Comes,
    /// Рука хозяина, когда экран собрался; до первого шага дела её ещё не считают.
    hand: OwnerHand,
    /// Проверенная страница этого экрана: на `read` мозга окно не читается второй раз.
    checked: Option<page::Checked>,
    /// Слова вопроса хозяина стоят на этой странице, см. [`page::QuestionWords`].
    named: bool,
}

/// Состояние таблицы в исполнителе.
#[derive(Debug, Default)]
pub(crate) struct ScreenState(Mutex<ScreenRefs>);

impl ScreenState {
    fn lock(&self) -> MutexGuard<'_, ScreenRefs> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Несколько слов из окна к итогу шага: одной строкой, без кодов, ключей и паролей.
pub fn from_window(text: &str, max: usize) -> String {
    clean(&error::veiled(text), max)
}

/// Слова своей руки к итогу шага: то же, но имена файлов остаются. Ради них и спрашивали, и по ним
/// мозг называет файл в следующей строке.
pub fn from_hand(text: &str, max: usize) -> String {
    clean(&error::without_secrets(text), max)
}

/// Уже проверенный ответ руки ([`crate::Detail::answer`]) одной строкой.
pub fn one_line(text: &str, max: usize) -> String {
    clean(text, max)
}

/// Текст для мозга без ключей, паролей и кодов входа.
pub(crate) fn without_secrets(text: &str) -> String {
    error::without_secrets(text)
}

/// Очистка чужого текста для блока данных: без переводов строк, кавычек блока и разделителей.
pub(crate) fn clean(text: &str, max: usize) -> String {
    let mut out = String::with_capacity(text.len().min(max * 2));
    let mut gap = false;
    let mut n = 0;
    for c in text.chars() {
        if n >= max {
            out.push('…');
            break;
        }
        if c.is_control() || c.is_whitespace() {
            gap = !out.is_empty();
            continue;
        }
        if gap {
            out.push(' ');
            gap = false;
            n += 1;
        }
        out.push(match c {
            '«' | '»' | '<' | '>' => '"',
            c => c,
        });
        n += 1;
    }
    out
}

/// Чаты с ИИ: переписка хозяина с другими моделями.
const AI_CHATS: &[&str] = &["chatgpt", "claude", "copilot", "perplexity"];

/// Чат ли это с ИИ, по имени программы или её файлу.
fn ai_chat(app: &str) -> bool {
    let low = app.to_lowercase();
    AI_CHATS.iter().any(|p| low.contains(p))
}

/// Что личного в программе (имя или файл), по пунктам таблицы защиты. `None`: чужой экран, телефон
/// или программа, которую не узнали: такое не показывается никогда. Пусто: обычная программа.
pub(crate) fn app_guards(app: Option<&str>) -> Option<Vec<Guard>> {
    /// Чужой компьютер, телефон и программа без имени.
    const SEALED: &[&str] = &[
        "mstsc",
        "msrdc",
        "anydesk",
        "teamviewer",
        "rustdesk",
        "yourphone",
        "phonelink",
        "unknown",
        "phoneexperience",
        "telefon",
    ];
    const CHATS: &[&str] = &[
        "mail",
        "outlook",
        "thunderbird",
        "pochta",
        "thebat",
        "emclient",
        "proton",
        "telegram",
        "ayugram",
        "64gram",
        "kotatogram",
        "unigram",
        "forkgram",
        "nekogram",
        "instagram",
        "whatsapp",
        "discord",
        "vesktop",
        "webcord",
        "armcord",
        "slack",
        "teams",
        "skype",
        "viber",
        "messenger",
        "wechat",
        "threema",
        "mattermost",
        "lync",
        // Переписка под своими именами.
        "franz",
        "ferdium",
        "rambox",
        "pidgin",
        "facebook",
    ];
    const EXACT: &[&str] = &["olk", "vk", "max", "zoom", "icq"];
    let low = app?.to_lowercase();
    let low = low.strip_suffix(".exe").unwrap_or(&low);
    if low.is_empty() || SEALED.iter().any(|p| low.contains(p)) {
        return None;
    }
    let chats = EXACT.contains(&low)
        || CHATS.iter().any(|p| low.contains(p))
        || ai_chat(low)
        || alfred_app_maps::private_app_word(low);
    let mut found: Vec<Guard> = alfred_app_maps::secret_guard(low).into_iter().collect();
    if chats {
        found.push(Guard::Chats);
    }
    Some(found)
}

/// Что личного в окне программы `app` с заголовком `title`. `None`: не узнали программу или заголовок
/// не прочитался.
fn guards_of(app: Option<&AppId>, title: Option<&str>) -> Option<Vec<Guard>> {
    let mut found = app_guards(app.map(AppId::as_str))?;
    found.extend(alfred_app_maps::sure_guards(title?));
    Some(found)
}

/// Программа, окно которой без слов хозяина мозгу не показывается: банки, хранилища паролей, почта,
/// мессенджеры, чаты с ИИ, удалённый доступ. Не узнали программу - тоже скрыта.
pub(crate) fn hidden_from_brain(app: Option<&str>) -> bool {
    app_guards(app).is_none_or(|g| !g.is_empty())
}

fn app_id(app: Option<&AppId>) -> &str {
    app.map_or("неизвестно", AppId::as_str)
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Программа в окне впереди, без сборки всего контекста: ключ для выученных навыков.
    pub fn foreground_app(&self) -> Option<AppId> {
        let w = self.desktop.foreground().ok().flatten()?;
        self.desktop.observe(w).ok().map(|s| s.app)
    }

    /// Впереди программа, где работают на листе или холсте: видно по её карте, а не по названию.
    pub fn sheet_in_front(&self) -> bool {
        self.maps.as_ref().is_some_and(|maps| {
            self.foreground_app()
                .is_some_and(|app| maps.has_sheet(&app, self.clock.now()))
        })
    }

    /// Хозяин стоит в тексте или на листе обычной программы, знакомой или нет: курсор в документе
    /// либо у программы по карте есть лист. Браузер, почта и переписка сюда не входят.
    pub fn document_in_front(&self) -> bool {
        let Some(front) = self.desktop.foreground().ok().flatten() else {
            return false;
        };
        let in_text = || {
            let focused = self.hands.as_ref()?.focused_element().ok().flatten()?;
            Some(focused.role == alfred_desktop::UiRole::Document)
        };
        self.capture_allowed(front) && (self.sheet_in_front() || in_text().unwrap_or(false))
    }

    /// Впереди документ в программе, а не страница в браузере: `read` мозга это о нём.
    pub fn paper_in_front(&self) -> bool {
        let app = self.foreground_app();
        app.is_some_and(|app| document::holds(app.as_str())) || self.document_in_front()
    }

    /// Собрать контекст экрана и запомнить таблицу номеров. Не ждёт: снимок берётся из кэша рук,
    /// а чего нет, того нет (контекст беднее, но не пустой и не опаздывает).
    pub fn build_screen(&self) -> ScreenBuilt {
        self.build_screen_for("")
    }

    /// Что видно на открытой странице браузера Альфреда; `None`, если браузера или вкладки нет.
    pub fn page_view(&self, about: &str) -> Option<crate::PageView> {
        self.web.as_deref()?.page_view(about).ok()
    }

    /// Где вкладка браузера Альфреда стоит сейчас.
    pub fn page_at(&self) -> Option<crate::PageAt> {
        self.web.as_deref()?.page_at().ok()
    }

    /// То же под просьбу хозяина `wish`: подходящие к ней освоенные умения идут первыми. Сама
    /// просьба в контекст не попадает.
    pub fn build_screen_for(&self, wish: &str) -> ScreenBuilt {
        self.packet(wish, None, Paper::of(wish))
    }

    /// Впереди документ хозяина, а просьба не о нём: его содержимого мозг не видит.
    pub(crate) fn document_closed(&self, wish: &str) -> bool {
        !document::about(wish)
            && self
                .foreground_app()
                .is_none_or(|app| document::holds(app.as_str()))
    }

    /// Экран следующего круга, о котором мозг не просил: как [`Self::look_for`] без слов, но документ
    /// виден, только если о нём просьба.
    pub fn round_screen(&self, wish: &str) -> ScreenBuilt {
        let site = self.let_page_show();
        self.once_page_comes(site, || self.packet(wish, Some(""), Paper::of(wish)))
    }

    /// Ответ на `look [слова]`: элементы окна впереди, похожие на `query` (пусто или ничего
    /// похожего: все), с новыми номерами; названное в `wish` идёт первым. Скрытые от мозга
    /// программы остаются скрытыми.
    pub fn look_for(&self, wish: &str, query: &str) -> ScreenBuilt {
        let site = self.let_page_show();
        self.once_page_comes(site, || self.packet(wish, Some(query), Paper::Asked))
    }

    /// Сайт страницы браузера на последнем экране: его узел. `None`: страницы на нём не было или она
    /// закрыта от мозга.
    pub fn page_site(&self) -> Option<String> {
        self.screen.lock().page.as_ref()?.site()
    }

    /// Окно, которое показали мозгу.
    pub(crate) fn screen_window(&self) -> Option<WindowRef> {
        self.screen.lock().window
    }

    /// Какие элементы окна `window` получили номера в последнем экране, по порядку номеров.
    pub(crate) fn screen_ids(&self, window: WindowRef) -> Vec<Box<[i32]>> {
        let t = self.screen.lock();
        if t.window != Some(window) {
            return Vec::new();
        }
        t.entries.iter().map(|e| e.id.clone()).collect()
    }

    /// Имя элемента по номеру из плана. Только если таблица свежая: окно впереди то же,
    /// действия после снимка не меняли окно.
    ///
    /// # Errors
    /// [`StaleScreen`] — номера нет или контекст устарел.
    pub fn resolve_screen_ref(&self, n: u32) -> Result<String, StaleScreen> {
        let mut t = self.screen.lock();
        let index = usize::try_from(n).ok().and_then(|n| n.checked_sub(1));
        let entry = index.and_then(|i| t.entries.get(i)).ok_or(StaleScreen)?;
        if t.dirty || self.desktop.foreground().ok().flatten() != t.window || t.window.is_none() {
            return Err(StaleScreen);
        }
        let name = entry.name.to_string();
        (t.pointed, t.by_shot) = (index, None);
        Ok(name)
    }

    /// Элемент с таким именем, который мозг назвал номером.
    pub(crate) fn pointed(&self, name: &str) -> Option<Box<[i32]>> {
        let t = self.screen.lock();
        if let Some((shown, id)) = &t.by_shot
            && **shown == *name
        {
            return Some(id.clone());
        }
        let entry = t.entries.get(t.pointed?)?;
        (*entry.name == *name).then(|| entry.id.clone())
    }

    /// Исполнено действие: если оно могло изменить окно, номера больше не принимаются.
    pub fn note_screen_action(&self, kind: &ActionKind, outcome: &ActionOutcome) {
        let changes = match kind {
            ActionKind::TypeText { .. }
            | ActionKind::EditText { .. }
            | ActionKind::Toggle { .. }
            | ActionKind::Scroll { .. }
            | ActionKind::Drag { .. }
            | ActionKind::SetValue { .. }
            | ActionKind::ReadValue { .. }
            | ActionKind::SetSetting(_) => false,
            // `Enter` и `Esc` закрывают диалоги и меню, своё сочетание программы их открывает,
            // остальные клавиши окна не меняют.
            ActionKind::Key { key } => {
                key.is_enter() || key.as_str() == "escape" || (key.is_own() && key.is_shortcut())
            }
            // Мазок и прокрутка имён не меняют, щелчок мог открыть что угодно.
            ActionKind::Mouse { act } => {
                !act.act.only_looks() && act.act != alfred_domain::MouseDo::Drag
            }
            ActionKind::Press { .. } => matches!(
                outcome,
                ActionOutcome::Done { evidence }
                    if matches!(evidence.proof, Proof::DialogOpened | Proof::Dispatched)
            ),
            _ => true,
        };
        if changes {
            self.screen.lock().dirty = true;
        }
    }

    /// Забыть таблицу номеров (конец хода): прошлый контекст не должен пережить свой план. Какая
    /// страница была на экране, помнится: по ней видно, что хозяин ушёл на другую.
    pub fn clear_screen(&self) {
        let mut t = self.screen.lock();
        *t = ScreenRefs {
            page: t.page.take(),
            read: t.read,
            hand: t.hand,
            checked: t.checked.take(),
            ..ScreenRefs::default()
        };
        drop(t);
        self.anchor.clear();
    }
}

/// Все элементы окна, если они успели за `wait`; иначе пусто, а чтение доделывается рядом.
fn elements_soon(hands: &Arc<dyn UiHands>, window: WindowRef, wait: Duration) -> Vec<UiElement> {
    read_soon(hands, window, wait, false)
        .unwrap_or_default()
        .all
}

/// Окно браузера без того, чего на его странице не видно; не успели, значит пусто.
fn browser_soon(hands: &Arc<dyn UiHands>, window: WindowRef, wait: Duration) -> Seen {
    read_soon(hands, window, wait, true).unwrap_or_default()
}

#[cfg(test)]
mod tests;
