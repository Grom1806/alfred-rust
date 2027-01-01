//! Руки для настоящей просьбы хозяина на сайте, который Альфред уже освоил: дойти выученным
//! способом, заполнить поля словами хозяина, сохранить. Подписи на странице могли измениться:
//! поле ищется по подписи, а если её нет, по близкой (самолечение), но без догадок при двух
//! подходящих. Опасное (опубликовать, отправить, удалить, заплатить) без слова хозяина не
//! нажимается: вместо этого возвращается [`Miss::NeedsYes`] с подписью кнопки.

use std::thread::sleep;
use std::time::{Duration, Instant};

use alfred_domain::Reversibility;
use alfred_web::{Browser, ForeignText, TabId};

use crate::act::{
    REPLY_STEP, REPLY_WAIT, enter_ok, pick_form, put, send, submit_label, wait_reply,
};
use crate::guard::origin_of as canon;
use crate::kinds::template_key;
use crate::model::{Field, Page};
use crate::platform::Platforms;
use crate::recipe::{Dispatch, Route, Way};
use crate::site::{Hop, Note, similar, tokens};
use crate::view::snapshot;
use crate::vocab::{risk, safe_in_sandbox};

/// Сколько ждём страницу после перехода.
const NAV_WAIT: Duration = Duration::from_secs(2);

/// Почему дело не сделано.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Miss {
    /// До страницы не дошли.
    NoPage,
    /// На странице нет формы.
    NoForm,
    /// Нет поля с такой подписью (или подходят два).
    NoField,
    /// Поле есть, но значение не приняло; прежние поля уже могли быть заполнены.
    NotTaken,
    /// Хозяин сказал «стоп»; столько полей уже заполнено.
    Stopped(usize),
    /// Кнопка сохранения опасна: нужно слово хозяина. Внутри её подпись для вопроса ему.
    NeedsYes(ForeignText),
    /// Сохранить нечем: кнопки нет или она не нажалась. Ничего не отправлено.
    NoButton,
    /// Отправлено, а ответа сайта не видно: могло и сохраниться.
    NoAnswer,
    /// После отправки сайт увёл на вход или на другой сайт: сеанс истёк, нужен вход хозяина.
    LoggedOut,
}

/// Слово хозяина на ОДНО опасное нажатие: помнит подпись кнопки, на которую он сказал «да», и не
/// подходит к другой. Создаёт только защита Альфреда, получив «да».
#[derive(Debug, Clone)]
pub struct OwnerYes(Box<str>);

impl OwnerYes {
    /// Хозяин сказал «да» на кнопку с этой подписью. Вызывает только слой защиты.
    #[must_use]
    pub fn granted(label: &str) -> Self {
        Self(label.trim().to_lowercase().into())
    }
}

/// Итог сохранения.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    /// Сайт сообщил об успехе или принял форму.
    pub saved: bool,
    /// Что написал сайт (чужой текст: только показать хозяину).
    pub notice: Option<ForeignText>,
}

/// Руки на сайте.
pub struct Hands<'a, B: Browser + ?Sized> {
    browser: &'a mut B,
    plats: &'a Platforms,
    tab: Option<TabId>,
    way: Way,
    /// Последнее текстовое поле и что в него положено: для отправки по Enter.
    last: Option<(Field, String)>,
}

impl<'a, B: Browser + ?Sized> Hands<'a, B> {
    /// Руки с выученным способом.
    pub fn new(browser: &'a mut B, plats: &'a Platforms, way: Way) -> Self {
        Self {
            browser,
            plats,
            tab: None,
            way,
            last: None,
        }
    }

    /// Работать на уже открытой вкладке: страницу открыл сам хозяин.
    #[must_use]
    pub fn at(mut self, tab: TabId) -> Self {
        self.tab = Some(tab);
        self
    }

    fn see(&mut self) -> Option<Page> {
        let tab = self.tab.clone()?;
        snapshot(self.browser, &tab, self.plats, false).ok()
    }

    /// Подождать страницу, на которой верно `ok`.
    fn wait_for(&mut self, ok: impl Fn(&Page) -> bool) -> bool {
        let since = Instant::now();
        loop {
            if self.see().is_some_and(|p| ok(&p)) {
                return true;
            }
            if since.elapsed() > NAV_WAIT {
                return false;
            }
            sleep(REPLY_STEP);
        }
    }

    /// Нажать пункт меню и дождаться его страницы. Адрес мог смениться после обновления сайта,
    /// поэтому не дождались: идём дальше, а страницу проверит [`Self::go`].
    fn hop(&mut self, h: &Hop) -> bool {
        let clicked = self
            .browser
            .click_text(&h.label, Reversibility::Reversible)
            .is_ok();
        if clicked {
            let want = template_key(&h.href);
            self.wait_for(|p| template_key(&p.url) == want);
        }
        clicked
    }

    /// Дойти до страницы выученным способом. Если выученный путь не работает (сайт обновился),
    /// пробуем другой: так сайт лечится сам.
    ///
    /// # Errors
    /// [`Miss::NoPage`].
    pub fn go(&mut self, origin: &str, entry: &str, note: &Note) -> Result<(), Miss> {
        let order = if self.way.reach == Route::Direct {
            [Route::Direct, Route::Menu]
        } else {
            [Route::Menu, Route::Direct]
        };
        for route in order {
            let url = format!(
                "{origin}{}",
                if route == Route::Direct {
                    &note.href
                } else {
                    entry
                }
            );
            let Ok(r) = self.browser.open(&url) else {
                continue;
            };
            self.tab = Some(r.tab);
            if route == Route::Menu && !note.path.iter().all(|h| self.hop(h)) {
                continue;
            }
            // Страница должна быть на нашем сайте (перенаправление могло увести) и с той самой
            // формой: строка поиска в шапке есть и на странице «не найдено».
            if self.wait_for(|p| canon(&p.origin) == canon(origin) && same_form(p, note)) {
                return Ok(());
            }
        }
        Err(Miss::NoPage)
    }

    /// Заполнить поля значениями хозяина: пары «подпись, значение».
    ///
    /// # Errors
    /// [`Miss::NoForm`], [`Miss::NoField`], [`Miss::NotTaken`].
    pub fn fill(
        &mut self,
        values: &[(&str, &str)],
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<Box<str>>, Miss> {
        let page = self.see().ok_or(Miss::NoForm)?;
        let form = pick_form(&page).ok_or(Miss::NoForm)?.clone();
        // Сначала находим все поля: не то названное последним иначе оставило бы форму заполненной
        // наполовину под словами «не нашёл».
        let found = values
            .iter()
            .map(|(label, value)| Some((match_field(&form.f, label)?, value)))
            .collect::<Option<Vec<_>>>()
            .ok_or(Miss::NoField)?;
        // Две подписи об одном поле: второе значение молча затёрло бы первое.
        let twice = |i: usize| found[..i].iter().any(|(f, _)| f.s == found[i].0.s);
        if (1..found.len()).any(twice) {
            return Err(Miss::NoField);
        }
        let mut done = Vec::new();
        for (f, value) in found {
            if stop() {
                return Err(Miss::Stopped(done.len()));
            }
            if !put(self.browser, self.way.fill, f, value) {
                return Err(Miss::NotTaken);
            }
            if matches!(f.t.as_ref(), "text" | "email" | "") {
                self.last = Some((f.clone(), (*value).to_owned()));
            }
            done.push(f.n.clone());
        }
        Ok(done)
    }

    /// Сохранить. Кнопка опаснее «сохранить» без слова хозяина не нажимается.
    ///
    /// # Errors
    /// [`Miss::NeedsYes`], [`Miss::NoButton`], [`Miss::NoAnswer`].
    pub fn save(&mut self) -> Result<Done, Miss> {
        let page = self.see().ok_or(Miss::NoForm)?;
        let form = pick_form(&page).ok_or(Miss::NoForm)?.clone();
        let Some(label) = submit_label(&page, &form) else {
            // Спросить хозяина стоит про настоящую опасную кнопку, а не про первую попавшуюся.
            let risky = form
                .s
                .iter()
                .map(|s| &s.n)
                .find(|n| !safe_in_sandbox(n, false))
                .or_else(|| form.s.first().map(|s| &s.n));
            return Err(risky.map_or(Miss::NoButton, |n| {
                Miss::NeedsYes(ForeignText::new(n.as_ref()))
            }));
        };
        self.press(&page, &label)
    }

    /// Нажать опасную кнопку по слову хозяина.
    ///
    /// # Errors
    /// [`Miss::NoAnswer`].
    pub fn press_confirmed(&mut self, label: &str, yes: &OwnerYes) -> Result<Done, Miss> {
        // «Да» относится к одной кнопке; предел нажатия берём по её подписи, а не наибольший.
        if yes.0.as_ref() != label.trim().to_lowercase() {
            return Err(Miss::NoAnswer);
        }
        let page = self.see().ok_or(Miss::NoForm)?;
        if self.browser.click_text(label, risk(label, false)).is_err() {
            return Err(Miss::NoButton);
        }
        self.answer(&page)
    }

    fn press(&mut self, page: &Page, label: &str) -> Result<Done, Miss> {
        // Без кнопки (Enter) отправляем, только если все кнопки формы безопасны.
        let field = self
            .last
            .as_ref()
            .map(|(f, v)| (f, v.as_str()))
            .filter(|_| pick_form(page).is_some_and(|f| enter_ok(page, f)));
        let how = if self.way.send == Dispatch::Enter && field.is_none() {
            Dispatch::Button
        } else {
            self.way.send
        };
        if !send(self.browser, how, Some(label), field) {
            return Err(Miss::NoButton);
        }
        self.answer(page)
    }

    fn answer(&mut self, before: &Page) -> Result<Done, Miss> {
        let tab = self.tab.clone().ok_or(Miss::NoForm)?;
        let (b, plats) = (&mut *self.browser, self.plats);
        let v = wait_reply(
            || snapshot(b, &tab, plats, false).ok(),
            before,
            false,
            REPLY_WAIT,
        )
        .ok_or(Miss::NoAnswer)?;
        if v.kicked_out {
            return Err(Miss::LoggedOut);
        }
        let notice = v.said.as_deref().map(ForeignText::new);
        Ok(Done {
            saved: v.succeeded,
            notice,
        })
    }
}

/// Та ли это форма, что запомнена: в ней есть хоть одно из запомненных полей.
fn same_form(page: &Page, note: &Note) -> bool {
    pick_form(page).is_some_and(|f| {
        note.labels.is_empty() || f.f.iter().any(|x| x.x == 0 && note.labels.contains(&x.n))
    })
}

/// Поле по подписи хозяина: точное, иначе единственное со всеми словами близкими. Два подходящих
/// поля: не угадываем.
#[must_use]
pub fn match_field<'f>(fields: &'f [Field], label: &str) -> Option<&'f Field> {
    let usable = || fields.iter().filter(|f| f.x == 0);
    let low = label.trim().to_lowercase();
    let exact: Vec<_> = usable().filter(|f| f.n.to_lowercase() == low).collect();
    if let [one] = exact.as_slice() {
        return Some(one);
    }
    if !exact.is_empty() {
        return None;
    }
    let want = tokens(label);
    if want.is_empty() {
        return None;
    }
    let near: Vec<_> = usable()
        .filter(|f| {
            let have = tokens(&f.n);
            want.iter().all(|w| have.iter().any(|h| similar(w, h)))
        })
        .collect();
    if let [one] = near.as_slice() {
        Some(one)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(n: &str, x: u8) -> Field {
        Field {
            n: n.into(),
            x,
            ..Field::default()
        }
    }

    #[test]
    fn field_match_is_exact_then_near_and_never_guesses() {
        let fields = [
            f("Product name", 0),
            f("Price", 0),
            f("Password", 1),
            f("Name of shop", 0),
        ];
        assert_eq!(
            match_field(&fields, "price").map(|x| x.n.as_ref()),
            Some("Price")
        );
        assert_eq!(
            match_field(&fields, "Product name").map(|x| x.n.as_ref()),
            Some("Product name")
        );
        // «name» подходит двум полям: не угадываем
        assert!(match_field(&fields, "name").is_none());
        assert_eq!(
            match_field(&fields, "product names").map(|x| x.n.as_ref()),
            Some("Product name")
        );
        // пароль не заполняется никогда
        assert!(match_field(&fields, "password").is_none());
        assert!(match_field(&fields, "").is_none());
    }
}
