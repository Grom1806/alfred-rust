//! Запомненные страницы в разговоре: «запомни, это домашка по математике», «открой домашку по
//! математике», «забудь». Без модели и без журнала действий: в него попал бы адрес.
//!
//! Запомнить может только хозяин своей фразой за этим ПК. Команды для мозга нет: он читает чужие
//! страницы, и через него страница запомнила бы сама себя.

use alfred_desktop::Desktop;
use alfred_domain::{
    ActionKind, ActionRequest, Channel, Origin, PolicyDecision, Target, TurnEvent,
};
use alfred_exec::{CancelToken, Clock, FrontAddress, IntentLog, KeptUrl, Landed, PageRefusal};
use alfred_intent::site_named;
use alfred_pages::{PageBook, Said, Source, asks_login, heard, site_of, title_fits};

use crate::engine::TurnEngine;
use crate::input::{TurnInput, TurnReply};
use crate::own_name::is_own_name;

const NO_NAME: &str = "Как её назвать? Скажите, например: запомни эту страницу как домашка.";
const REMOTE: &str =
    "Страницу можно запомнить только за компьютером: отсюда не видно, что там открыто.";
const SECRET: &str = "Пароли не запоминаю. Назовите страницу иначе.";
const NO_BROWSER: &str = "Впереди не страница браузера, запоминать нечего.";
const UNFIT: &str = "Не запомнил: адрес необычный, в нём может быть ключ, имя или действие. \
    Откройте сам раздел и повторите.";
const UNSAVED: &str = "Не смог записать, повторите, пожалуйста.";
/// Названий в одном ответе: больше на слух не удержать.
const LISTED: usize = 12;

/// Книга страниц и последняя запомненная: к ней относится голое «забудь».
#[derive(Debug, Default)]
pub(crate) struct Kept {
    book: Option<PageBook>,
    last: Option<String>,
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Подключить запомненные страницы. Без книги «запомни» и «открой» работают как раньше.
    #[must_use]
    pub fn with_pages(mut self, book: PageBook) -> Self {
        self.kept.book = Some(book);
        self
    }

    /// Откроет ли эта фраза запомненную страницу: тогда мозгу её заранее не отправляют.
    pub(crate) fn opens_kept(&self, text: &str) -> bool {
        let book = self.kept.book.as_ref();
        matches!(heard(text, is_own_name), Some(Said::Open(name))
            if book.is_some_and(|b| b.find(&name).is_some()))
    }

    /// Фраза о запомненных страницах. `None`: не она, дальше обычный ход.
    pub(crate) fn page_command(
        &mut self,
        input: TurnInput<'_>,
        cancel: &CancelToken,
    ) -> Option<TurnReply> {
        let last = self.kept.last.take();
        let Origin::Owner { channel } = input.origin else {
            return None;
        };
        self.kept.book.as_ref()?;
        let here = channel != Channel::Remote;
        let text = match heard(input.text, is_own_name)? {
            Said::Keep(_) if !here => REMOTE.to_owned(),
            Said::Secret => SECRET.to_owned(),
            Said::Keep(None) => NO_NAME.to_owned(),
            Said::Keep(Some(name)) => match self.exec.front_address() {
                FrontAddress::NoBrowser => NO_BROWSER.to_owned(),
                front => self.keep_page(&name, front),
            },
            // «Запомни, это …» не в браузере: обычная память.
            Said::KeepThis(name) if here => match self.exec.front_address() {
                FrontAddress::NoBrowser => return None,
                front => self.keep_page(&name, front),
            },
            Said::KeepThis(_) => return None,
            Said::Open(name) => self.open_page(&name, input, cancel)?,
            Said::Forget(name) => match self.kept.book.as_mut()?.forget(&name) {
                Ok(true) => "Забыл эту страницу.".to_owned(),
                Ok(false) => "Такой страницы я и не запоминал.".to_owned(),
                Err(_) => UNSAVED.to_owned(),
            },
            Said::ForgetLast => match self.kept.book.as_mut()?.forget(&last?) {
                Ok(_) => "Забыл эту страницу.".to_owned(),
                Err(_) => UNSAVED.to_owned(),
            },
            Said::ForgetAll => match self.kept.book.as_mut()?.forget_all() {
                Ok(0) => "Запомненных страниц и не было.".to_owned(),
                Ok(n) => format!("Забыл все запомненные страницы: {n}."),
                Err(_) => UNSAVED.to_owned(),
            },
            Said::List => self.list_pages()?,
        };
        let turn = self.ids.turn();
        Some(TurnReply {
            text,
            events: vec![
                TurnEvent::Started { turn, chars: 0 },
                TurnEvent::Finished { turn },
            ],
            tail: None,
            needs_brain: false,
            pending_consent: None,
            page: None,
        })
    }

    /// Имя сайта говорится всегда: микрофон мог принять за хозяина чужую речь.
    fn keep_page(&mut self, name: &str, front: FrontAddress) -> String {
        let url = match front {
            FrontAddress::Fit(url) => url,
            FrontAddress::Refused(why) => return refused(why).to_owned(),
            FrontAddress::Unfit | FrontAddress::NoBrowser => return UNFIT.to_owned(),
        };
        // Встроенная команда всё равно сработала бы раньше: такое название обещало бы лишнее.
        if self.parser.parse(&format!("открой {name}")).is_some() {
            return format!("На «открой {name}» я уже делаю другое. Назовите страницу иначе.");
        }
        let Some(book) = self.kept.book.as_mut() else {
            return UNSAVED.to_owned();
        };
        let Ok(replaced) = book.keep(name, url.as_str(), Source::Owner) else {
            return UNSAVED.to_owned();
        };
        self.kept.last = Some(name.to_owned());
        let site = site_of(url.as_str());
        let instead = if replaced {
            " вместо прежней"
        } else {
            ""
        };
        format!("Запомнил{instead}: «{name}», сайт {site}. Не то, скажите «забудь».")
    }

    fn open_page(
        &mut self,
        name: &str,
        input: TurnInput<'_>,
        cancel: &CancelToken,
    ) -> Option<String> {
        let page = self.kept.book.as_ref()?.find(name)?;
        // Встроенные команды и названия программ главнее.
        if self.parser.parse(input.text).is_some() {
            return None;
        }
        // Правила те же, что при записи: файл могли изменить снаружи.
        let url = KeptUrl::check(&page.url)?;
        let name = page.name.clone();
        let req = ActionRequest {
            id: self.ids.action(),
            turn: self.ids.turn(),
            kind: ActionKind::OpenSite {
                site: Target::new(url.as_str()),
            },
            origin: input.origin,
        };
        if self.decide(&req) != PolicyDecision::Allow {
            return None;
        }
        self.exec.turn_events(true);
        let landed = self.exec.open_kept(&url, cancel);
        self.exec.turn_events(false);
        self.exec.end_task();
        let book = self.kept.book.as_mut()?;
        Some(match landed {
            Landed::There => {
                let _ = book.opened(&name, true);
                format!("Открыл: «{name}».")
            }
            Landed::Login => "Сайт просит войти. Войдите сами, потом повторите.".to_owned(),
            Landed::Elsewhere if book.opened(&name, false).unwrap_or(false) => format!(
                "По этому адресу теперь другое, поэтому «{name}» я забыл. Откройте нужную \
                 страницу и скажите «запомни»."
            ),
            Landed::Elsewhere => {
                format!("Вкладку открыл, но там не то, что было: «{name}» могли перенести.")
            }
            Landed::Unseen => "Вкладку открыл, проверить страницу не успел.".to_owned(),
            Landed::NotOpened => "Не смог открыть: браузер не принял адрес.".to_owned(),
        })
    }

    fn list_pages(&self) -> Option<String> {
        let pages = self.kept.book.as_ref()?.pages();
        if pages.is_empty() {
            return Some("Пока ни одной. Откройте страницу и скажите «запомни, это …».".to_owned());
        }
        let names: Vec<&str> = pages
            .iter()
            .rev()
            .take(LISTED)
            .map(|p| p.name.as_str())
            .collect();
        let more = match pages.len().saturating_sub(LISTED) {
            0 => String::new(),
            n => format!(" И ещё {n}."),
        };
        Some(format!("Помню: {}.{more}", names.join("; ")))
    }

    /// Мозг дошёл до страницы на сайте, который назвал хозяин: та же просьба в следующий раз
    /// откроет её сразу. Берётся только просьба открыть, не вопрос: на вопрос нужен ответ.
    pub(crate) fn note_walk(&mut self) -> Option<String> {
        if self.is_remote() {
            return None;
        }
        self.kept.book.as_ref()?;
        let Some(Said::Open(name)) = heard(&self.check_task, is_own_name) else {
            return None;
        };
        let at = self.exec.page_at()?;
        let url = KeptUrl::check(&at.url)?;
        // Заголовок пишет сама страница, поэтому главное здесь сайт из уст хозяина.
        let fits = !at.login
            && !asks_login(&at.url)
            && !alfred_exec::is_root(&at.url)
            && site_named(&self.check_task, &at.url, false)
            && title_fits(&name, &at.title, &site_of(url.as_str()));
        let known = self.parser.parse(&self.check_task).is_some();
        if !fits || known {
            return None;
        }
        let book = self.kept.book.as_mut()?;
        // Показанное хозяином вернее найденного.
        if book.find(&name).is_some() {
            return None;
        }
        book.keep(&name, url.as_str(), Source::Found).ok()?;
        self.kept.last = Some(name);
        Some(format!(
            "Запомнил эту страницу на {}: в следующий раз открою сразу.",
            site_of(url.as_str())
        ))
    }
}

const fn refused(why: PageRefusal) -> &'static str {
    match why {
        PageRefusal::Private | PageRefusal::Letters => {
            "Не запомнил: это личная страница, банк, почта или кабинет."
        }
        PageRefusal::PrivateWindow => "Не запомнил: это частное окно.",
        PageRefusal::Exam => "Не запомнил: здесь идёт тест.",
        PageRefusal::Login => "Не запомнил: это страница входа.",
        PageRefusal::NoAddress
        | PageRefusal::NoText
        | PageRefusal::Other
        | PageRefusal::Chats(_) => {
            "Не запомнил: не вижу адреса страницы. Щёлкните по самой странице и повторите."
        }
    }
}
