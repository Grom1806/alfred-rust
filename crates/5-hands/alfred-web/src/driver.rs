//! Низкий уровень управления браузером: то, что у протоколов разное (CDP и `WebDriver` `BiDi`).
//!
//! Всё высокое (открыть без лишних окон, прочитать, нажать, найти, заполнить) написано один раз
//! поверх [`Driver`] в [`crate::api::Browser`]; страница везде читается и трогается одним и тем же
//! скриптом через [`Driver::eval`].

use std::collections::VecDeque;
use std::fmt;
use std::time::{Duration, Instant};

use crate::controller::PageEvidence;
use crate::error::WebError;
use crate::sites::SiteBook;

/// Предел журнала замеров: старые выбрасываются, память не растёт.
const MAX_TIMINGS: usize = 64;

/// Вкладка как её видит планировщик (внутренний вид: тексты открыты, наружу не уходят).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabInfo {
    /// Идентификатор вкладки в протоколе.
    pub id: String,
    /// Заголовок (может быть пустым, если протокол его не отдал).
    pub title: String,
    /// Адрес.
    pub url: String,
    /// Из какой вкладки её открыли. `None`: хозяин сам или браузер этого не сказал.
    pub opener: Option<String>,
}

/// Замер одного вызова.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// Что делали (`open`, `read_page`, …).
    pub op: &'static str,
    /// Сколько заняло, микросекунд.
    pub micros: u64,
}

/// Журнал замеров последних вызовов.
#[derive(Debug, Default)]
pub struct Timings {
    ring: VecDeque<Timing>,
}

impl Timings {
    /// Записать замер.
    pub fn record(&mut self, op: &'static str, took: Duration) {
        if self.ring.len() >= MAX_TIMINGS {
            self.ring.pop_front();
        }
        let micros = u64::try_from(took.as_micros()).unwrap_or(u64::MAX);
        self.ring.push_back(Timing { op, micros });
    }

    /// Последний замер.
    pub fn last(&self) -> Option<Timing> {
        self.ring.back().copied()
    }

    /// Последние замеры от старых к новым.
    pub fn recent(&self) -> Vec<Timing> {
        self.ring.iter().copied().collect()
    }
}

/// Снимок страницы: PNG в base64. Страница чужая, поэтому в `Debug` только длина.
#[derive(Clone, PartialEq, Eq)]
pub struct Screenshot(Box<str>);

impl Screenshot {
    /// Обернуть base64-строку PNG.
    pub fn new(base64: impl Into<Box<str>>) -> Self {
        Self(base64.into())
    }

    /// PNG в base64 (для мозга, который умеет смотреть картинки).
    pub fn base64(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Screenshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Screenshot(<{} байт base64>)", self.0.len())
    }
}

/// За какой вкладкой дело: выбирается в начале просьбы и держится до её конца. Хозяин, щёлкнувший
/// посреди дела другую, не уводит за собой следующее нажатие.
#[derive(Debug, Default)]
pub struct Work {
    /// Вкладка уже выбрана.
    pub(crate) held: bool,
    /// Какие вкладки были перед последним нажатием и когда оно было: новая это его след.
    pub(crate) pressed: Option<(Instant, Vec<String>)>,
    /// Откуда нажатие увело в новую вкладку: закроется она, дело вернётся туда.
    pub(crate) from: Option<String>,
}

/// Что нужно от протокола. Реализации: CDP (Chromium) и `WebDriver` `BiDi` (Firefox).
pub trait Driver {
    /// Журнал замеров.
    fn timings(&mut self) -> &mut Timings;
    /// Карты сайтов, которые Альфред уже видел.
    fn sites(&mut self) -> &mut SiteBook;
    /// Рабочая вкладка дела.
    fn work(&mut self) -> &mut Work;
    /// Вкладка, которой Альфред пользовался последней.
    fn mru(&self) -> Option<&str>;
    /// Запомнить последнюю вкладку.
    fn set_mru(&mut self, id: Option<&str>);
    /// Открытые вкладки (только страницы, не служебные цели).
    fn list_tabs(&mut self) -> Result<Vec<TabInfo>, WebError>;
    /// Показать вкладку.
    fn activate(&mut self, id: &str) -> Result<(), WebError>;
    /// Создать вкладку в том же окне и вернуть её идентификатор. Окон не бывает.
    fn create_tab(&mut self) -> Result<String, WebError>;
    /// Закрыть вкладку.
    fn close_tab_raw(&mut self, id: &str) -> Result<(), WebError>;
    /// Загрузить адрес и дождаться именно его (`key` — ключ страницы, `before` — прежний адрес).
    /// Вернуть `(загружено, итог)`.
    fn navigate(
        &mut self,
        id: &str,
        url: &str,
        key: &str,
        before: &str,
    ) -> Result<(bool, PageEvidence), WebError>;
    /// Выполнить скрипт во вкладке; результат обязан быть строкой.
    fn eval(&mut self, id: &str, expression: &str) -> Result<String, WebError>;
    /// То же, но от имени живого нажатия: без этого браузер молча глотает ссылки, которые
    /// открываются в новой вкладке. Только для просьбы хозяина нажать.
    fn eval_pressed(&mut self, id: &str, expression: &str) -> Result<String, WebError> {
        self.eval(id, expression)
    }
    /// Есть ли недозагруженная навигация, которую `settle` ещё должен дождаться.
    fn navigating(&self) -> bool {
        false
    }
    /// Перед чтением: дождаться недогруженной навигации, если она была.
    fn settle(&mut self, id: &str);
    /// Назад по истории вкладки и дождаться загрузки. `Ok` только когда страница сменилась.
    fn history_back(&mut self, id: &str) -> Result<(), WebError>;
    /// Снимок страницы.
    fn capture(&mut self, id: &str) -> Result<Screenshot, WebError>;
    /// Закрыть сам браузер Альфреда.
    fn shutdown(&mut self) -> Result<(), WebError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timings_are_bounded_and_ordered() {
        let mut t = Timings::default();
        assert!(t.last().is_none());
        for i in 0..(MAX_TIMINGS + 10) {
            t.record("op", Duration::from_micros(i as u64));
        }
        assert_eq!(t.recent().len(), MAX_TIMINGS);
        assert_eq!(t.last().unwrap().micros, (MAX_TIMINGS + 9) as u64);
        assert!(t.recent().windows(2).all(|w| w[0].micros < w[1].micros));
    }

    #[test]
    fn screenshot_debug_hides_data() {
        let s = Screenshot::new("QUJD");
        assert!(!format!("{s:?}").contains("QUJD"));
        assert_eq!(s.base64(), "QUJD");
    }
}
