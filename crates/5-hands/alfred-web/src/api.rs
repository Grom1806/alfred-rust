//! Высокие операции над любым браузером: одни и те же для CDP и `WebDriver` `BiDi`.
//!
//! Правила: окна не плодим (новая вкладка только по явной просьбе и в том же окне), только
//! http/https, скачивания через `open` отклоняются, содержимое страниц возвращается как
//! [`ForeignText`]. Каждая операция замеряется: [`Browser::last_timing`].

use std::time::Instant;

mod click;
mod page;
mod tabs;

use alfred_domain::Reversibility;

use self::click::{by_words, click_core, interpret, labels, replay};
use self::page::{open_impl, parse_find, read_impl, serp_impl, snapshot};
use self::tabs::{
    active_page, active_tab, active_target, before_press, close_by_id, hold, pick_tab,
};
use crate::controller::{
    MAX_CLICK_CHARS, MAX_TYPED_CHARS, OpenHow, OpenReport, PageEvidence, PageText, ScrollDir, Tab,
    TabId, is_service_page,
};
#[cfg(test)]
use crate::driver::TabInfo;
use crate::driver::{Driver, Screenshot, Timing};
use crate::error::WebError;
use crate::foreign::ForeignText;
use crate::scripts;
use crate::serp::{self, Pick, SerpPage};
use crate::sites::Want;
use crate::url::{SearchEngine, search_url};

/// Где нашли текст на странице: какое по счёту совпадение показано и сколько их всего.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FindReport {
    /// Номер показанного совпадения, с единицы.
    pub index: usize,
    /// Всего совпадений (не больше 500).
    pub total: usize,
}

/// Замерить вызов и записать в журнал драйвера.
fn timed<D: Driver + ?Sized, T>(d: &mut D, op: &'static str, f: impl FnOnce(&mut D) -> T) -> T {
    let start = Instant::now();
    let r = f(d);
    d.timings().record(op, start.elapsed());
    r
}

/// Сколько подписей отдаёт [`Browser::pressable`].
const MAX_PRESSABLE: usize = 40;

/// Что на странице нажимается. Подписи чужие.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pressable {
    /// Подписи подошли под названное; иначе это всё, что видно.
    pub found: bool,
    /// Сколько их всего.
    pub total: usize,
    /// Первые из них.
    pub names: Vec<ForeignText>,
}

/// Управление браузером. Реализации: [`crate::ChromeController`] и [`crate::FirefoxController`].
pub trait Browser: Driver {
    /// Открыть адрес: та же страница уже есть — показать её, иначе загрузить в последнюю
    /// вкладку Альфреда. Нового окна не бывает.
    fn open(&mut self, url: &str) -> Result<OpenReport, WebError> {
        timed(self, "open", |d| open_impl(d, url, false))
    }

    /// Открыть адрес в новой вкладке (того же окна). Только по явной просьбе хозяина.
    fn open_new_tab(&mut self, url: &str) -> Result<OpenReport, WebError> {
        timed(self, "open_new_tab", |d| open_impl(d, url, true))
    }

    /// Найти в поиске: строит адрес и открывает как [`Browser::open`].
    fn search(&mut self, query: &str, engine: SearchEngine) -> Result<OpenReport, WebError> {
        timed(self, "search", |d| {
            let url = search_url(engine, query)?;
            open_impl(d, &url, false)
        })
    }

    /// Результаты поиска на открытой странице выдачи (Google, `YouTube`, Яндекс, Bing,
    /// `DuckDuckGo`), без рекламы, по порядку. Один скрипт. Тексты чужие, см. [`ForeignText`].
    fn read_results(&mut self) -> Result<SerpPage, WebError> {
        timed(self, "serp", serp_impl)
    }

    /// Открыть результат поиска с открытой страницы выдачи в той же вкладке (назад вернёт к списку).
    fn open_result(&mut self, pick: &Pick<'_>) -> Result<OpenReport, WebError> {
        timed(self, "open_result", |d| {
            let page = serp_impl(d)?;
            let i = serp::choose(&page.items, pick)?;
            open_impl(d, page.items[i].href.expose(), false)
        })
    }

    /// Открыть известную страницу сразу, без поиска: по словам из истории посещённых адресов
    /// («ту статью про rust с habr.com»). Нет такой — `ElementNotFound`.
    fn open_visited(&mut self, words: &str) -> Result<OpenReport, WebError> {
        timed(self, "open_visited", |d| {
            let url = d
                .sites()
                .find_visit(words)
                .ok_or(WebError::ElementNotFound)?;
            open_impl(d, &url, false)
        })
    }

    /// Прочитать основной текст активной вкладки одним скриптом. Результат чужой, см. [`ForeignText`].
    fn read_page(&mut self, max_chars: usize) -> Result<PageText, WebError> {
        timed(self, "read_page", |d| read_impl(d, max_chars))
    }

    /// Список открытых вкладок (заголовки чужие).
    fn tabs(&mut self) -> Result<Vec<Tab>, WebError> {
        timed(self, "tabs", |d| {
            let mut infos = d.list_tabs()?;
            for t in &mut infos {
                // Протокол может не отдавать заголовок: добираем его скриптом.
                if t.title.is_empty() && !is_service_page(&t.url) {
                    t.title = d.eval(&t.id, "document.title").unwrap_or_default();
                }
            }
            infos
                .into_iter()
                .map(|t| {
                    Ok(Tab {
                        id: TabId::parse(&t.id)?,
                        title: ForeignText::new(t.title),
                        url: ForeignText::new(t.url),
                    })
                })
                .collect()
        })
    }

    /// Началась новая просьба: рабочей снова станет вкладка, которая у хозяина перед глазами.
    fn new_deed(&mut self) {
        *self.work() = crate::driver::Work::default();
    }

    /// Вкладка, с которой работаем сейчас.
    fn current_tab(&mut self) -> Result<Tab, WebError> {
        let mut t = active_tab(self)?;
        if t.title.is_empty() && !is_service_page(&t.url) {
            t.title = self.eval(&t.id, "document.title").unwrap_or_default();
        }
        Ok(Tab {
            id: TabId::parse(&t.id)?,
            title: ForeignText::new(t.title),
            url: ForeignText::new(t.url),
        })
    }

    /// Переключиться на вкладку по номеру («2») или по словам из заголовка и адреса.
    /// Несколько подходящих — ошибка: угадывать нельзя.
    fn switch_tab(&mut self, query: &str) -> Result<OpenReport, WebError> {
        timed(self, "switch_tab", |d| {
            let q = query.trim();
            if q.is_empty() || q.chars().count() > MAX_CLICK_CHARS {
                return Err(WebError::BadInput("вкладка"));
            }
            let mut infos = d.list_tabs()?;
            for t in &mut infos {
                if t.title.is_empty() && !is_service_page(&t.url) {
                    t.title = d.eval(&t.id, "document.title").unwrap_or_default();
                }
            }
            let id = pick_tab(&infos, q)?.id.clone();
            d.activate(&id)?;
            hold(d, Some(&id));
            let ev = snapshot(d, &id)?;
            Ok(OpenReport {
                tab: TabId::parse(&id)?,
                how: OpenHow::Activated,
                loaded: true,
                evidence: ev,
            })
        })
    }

    /// Закрыть вкладку. Последнюю не закрываем: закрылось бы окно.
    fn close_tab(&mut self, id: &TabId) -> Result<(), WebError> {
        timed(self, "close_tab", |d| close_by_id(d, id.as_str()))
    }

    /// Закрыть вкладку, с которой работаем сейчас. Последнюю не закрываем.
    fn close_active_tab(&mut self) -> Result<(), WebError> {
        timed(self, "close_active_tab", |d| {
            let id = active_target(d)?;
            close_by_id(d, &id)
        })
    }

    /// Новая пустая вкладка в том же окне; она становится активной.
    fn new_tab(&mut self) -> Result<TabId, WebError> {
        timed(self, "new_tab", |d| {
            let id = d.create_tab()?;
            let tab = TabId::parse(&id)?;
            d.activate(&id)?;
            hold(d, Some(&id));
            Ok(tab)
        })
    }

    /// Закрыть сам браузер Альфреда со всеми его вкладками.
    fn close_browser(&mut self) -> Result<(), WebError> {
        timed(self, "close_browser", Driver::shutdown)
    }

    /// Назад по истории активной вкладки.
    fn back(&mut self) -> Result<PageEvidence, WebError> {
        timed(self, "back", |d| {
            let target = active_target(d)?;
            d.history_back(&target)?;
            snapshot(d, &target)
        })
    }

    /// Прокрутить активную вкладку. `false`: страница не сдвинулась, она уже у края.
    fn scroll(&mut self, dir: ScrollDir) -> Result<bool, WebError> {
        timed(self, "scroll", |d| {
            let target = active_target(d)?;
            match d.eval(&target, &scripts::scroll(dir))?.as_str() {
                "ok" => Ok(true),
                "edge" => Ok(false),
                _ => Err(WebError::Protocol("ответ скрипта")),
            }
        })
    }

    /// Нажать видимую ссылку или кнопку по тексту. Нет совпадений — ошибка; несколько — тоже
    /// ошибка (угадывать нельзя). Ссылки не на http(s) и скачивания отклоняются.
    /// Решение, можно ли нажимать (покупка, отправка), принимает защита выше по словам `text`;
    /// подпись найденного опаснее `limit` не нажимается.
    fn click_text(&mut self, text: &str, limit: Reversibility) -> Result<(), WebError> {
        timed(self, "click_text", |d| {
            let text = text.trim();
            if text.is_empty() || text.chars().count() > MAX_CLICK_CHARS {
                return Err(WebError::BadInput("текст для нажатия"));
            }
            let (target, url) = active_page(d)?;
            before_press(d)?;
            match click_core(d, &target, &url, text, limit) {
                Ok(()) => {
                    d.sites().note_click(&url, text);
                    Ok(())
                }
                Err(WebError::ElementNotFound) => {
                    // Нет на странице: пробуем выученный путь («меню, потом пункт»), иначе
                    // запоминаем, что хозяин ищет это, и смотрим, как он дойдёт.
                    let steps = d.sites().path_to(&url, text);
                    if !steps.is_empty() && replay(d, &target, &url, &steps, text, limit).is_ok() {
                        return Ok(());
                    }
                    let tried = by_words(d, &target, &url, text, limit);
                    match tried {
                        Err(WebError::ElementNotFound) => d.sites().note_miss(&url, text),
                        Ok(()) => d.sites().note_click(&url, text),
                        Err(_) => {}
                    }
                    tried
                }
                Err(e) => Err(e),
            }
        })
    }

    /// Что на странице можно нажать вместо `text`: похожее, а без него всё видимое. Сама не нажимает.
    fn pressable(&mut self, text: &str) -> Result<Pressable, WebError> {
        timed(self, "pressable", |d| {
            let target = active_target(d)?;
            let (found, total, names) = labels(d, &target, text, MAX_PRESSABLE)?;
            let names = names.into_iter().map(ForeignText::new).collect();
            Ok(Pressable {
                found,
                total,
                names,
            })
        })
    }

    /// Ввести текст в поле (селектор или подпись). Пароли, файлы и флажки не трогает.
    /// `submit` отправляет форму поля (поиск).
    fn type_into(
        &mut self,
        selector_or_label: &str,
        text: &str,
        submit: bool,
    ) -> Result<(), WebError> {
        timed(self, "type_into", |d| {
            let field = selector_or_label.trim();
            if field.is_empty() || field.chars().count() > MAX_CLICK_CHARS {
                return Err(WebError::BadInput("поле"));
            }
            if text.chars().count() > MAX_TYPED_CHARS {
                return Err(WebError::TooLong);
            }
            let target = active_target(d)?;
            let answer = d.eval(&target, &scripts::type_into(field, text, submit))?;
            interpret(&answer)
        })
    }

    /// Заполнить поле формы по подписи («Имя», «Город»): текстовое поле, область или список.
    /// Пароль, файл, флажок и скрытые поля не трогает; отправку формы не делает.
    fn fill_field(&mut self, label: &str, value: &str) -> Result<(), WebError> {
        timed(self, "fill_field", |d| {
            let field = label.trim();
            if field.is_empty() || field.chars().count() > MAX_CLICK_CHARS {
                return Err(WebError::BadInput("поле"));
            }
            if value.chars().count() > MAX_TYPED_CHARS {
                return Err(WebError::TooLong);
            }
            let (target, url) = active_page(d)?;
            if let Some(hit) = d.sites().lookup(&url, field, Want::Field) {
                let script = scripts::fill_mapped(&hit.sel, &hit.name, value);
                match interpret(&d.eval(&target, &script)?) {
                    Ok(()) => return Ok(()),
                    Err(WebError::ElementNotFound) => d.sites().forget(&url, &hit.sel),
                    Err(e) => return Err(e),
                }
            }
            let answer = d.eval(&target, &scripts::type_into(field, value, false))?;
            interpret(&answer)
        })
    }

    /// Найти текст на странице: показать совпадение; тот же запрос подряд идёт к следующему.
    fn find_in_page(&mut self, query: &str) -> Result<FindReport, WebError> {
        timed(self, "find_in_page", |d| {
            let q = query.trim();
            if q.is_empty() || q.chars().count() > MAX_CLICK_CHARS {
                return Err(WebError::BadInput("текст для поиска"));
            }
            let target = active_target(d)?;
            let answer = d.eval(&target, &scripts::find_text(q))?;
            parse_find(&answer)
        })
    }

    /// Скачать файл по ссылке с таким текстом. Не http(s) и исполняемые файлы отклоняются.
    /// Покупки («Купить», «Оплатить») решает защита выше, как и для обычного нажатия.
    fn download_link(&mut self, text: &str) -> Result<(), WebError> {
        timed(self, "download_link", |d| {
            let text = text.trim();
            if text.is_empty() || text.chars().count() > MAX_CLICK_CHARS {
                return Err(WebError::BadInput("текст ссылки"));
            }
            let target = active_target(d)?;
            let answer = d.eval(&target, &scripts::download_link(text))?;
            interpret(&answer)
        })
    }

    /// Снимок активной вкладки (PNG в base64) для мозга, который умеет смотреть картинки.
    fn screenshot(&mut self) -> Result<Screenshot, WebError> {
        timed(self, "screenshot", |d| {
            let target = active_target(d)?;
            d.capture(&target)
        })
    }

    /// Подписи самых нужных элементов страницы по карте сайта, не длиннее `budget` символов.
    /// В браузер не ходит. Подписи чужие: только для помеченного блока данных мозгу.
    fn site_labels(&mut self, url: &str, budget: usize) -> String {
        self.sites().labels(url, budget)
    }

    /// Замер последнего вызова.
    fn last_timing(&mut self) -> Option<Timing> {
        self.timings().last()
    }

    /// Замеры последних вызовов, от старых к новым.
    fn recent_timings(&mut self) -> Vec<Timing> {
        self.timings().recent()
    }
}

#[cfg(test)]
mod tests;
