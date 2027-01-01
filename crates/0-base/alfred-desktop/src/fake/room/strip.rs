//! Браузер: полоса вкладок, адресная строка и страница открытой вкладки.

use alfred_domain::WindowRef;

use super::super::{FakeUiHands, UiScript};
use super::{placed, plain};
use crate::{ElementState, UiRole};

/// Номер адресной строки среди элементов окна.
pub(super) const ADDRESS: [i32; 2] = [1, 0];
/// Номер страницы.
const PAGE: [i32; 2] = [1, -2];
/// Первое число номеров вкладок и их кнопок; второе у каждой вкладки своё.
const TABS: i32 = 2;
const CLOSES: i32 = 3;
/// Первое число номеров строк страницы и высота строки.
const LINES: i32 = 4;
const LINE: i32 = 20;
/// Первое число номеров ссылок.
const LINKS: i32 = 5;
const WIDE: i32 = 200;
const BLANK: &str = "Новая вкладка";
const NAMED: &str = " - Google Chrome";

/// Вкладка браузера.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageTab {
    /// Название страницы.
    pub title: String,
    /// Что стоит в адресной строке.
    pub address: String,
    /// Текст страницы; пусто: страница его не отдаёт.
    pub text: String,
    /// Ссылки страницы под её текстом: подпись и адрес.
    pub links: Vec<(String, String)>,
}

/// Страница, с которой хозяин пришёл на открытую.
fn came_from() -> PageTab {
    PageTab {
        title: "Прошлая страница".to_owned(),
        address: "example.org/before".to_owned(),
        text: "Прошлая страница".to_owned(),
        links: Vec::new(),
    }
}

impl PageTab {
    /// Пустая новая вкладка.
    #[must_use]
    pub fn blank() -> Self {
        Self {
            title: BLANK.to_owned(),
            ..Self::default()
        }
    }
}

/// Окно браузера.
pub(super) struct Strip {
    /// Вкладки слева направо, у каждой свой номер.
    tabs: Vec<(i32, PageTab)>,
    /// Страницы, с которых вкладки ушли вперёд и назад, с номером вкладки; последняя в конце.
    past: Vec<(i32, PageTab)>,
    ahead: Vec<(i32, PageTab)>,
    open: usize,
    next: i32,
    /// Закрытые, последняя в конце.
    closed: Vec<(usize, i32, PageTab)>,
    /// Курсор в адресной строке, и что в ней набрано.
    typed: Option<String>,
}

impl Strip {
    pub(super) fn new(tabs: Vec<PageTab>) -> Self {
        let tabs: Vec<_> = (1..).zip(tabs).collect();
        Self {
            next: tabs.last().map_or(1, |(id, _)| id + 1),
            // На открытую страницу хозяин откуда-то пришёл, а новой вкладке возвращаться некуда.
            past: tabs
                .first()
                .filter(|(_, tab)| *tab != PageTab::blank())
                .map(|(id, _)| (*id, came_from()))
                .into_iter()
                .collect(),
            ahead: Vec::new(),
            tabs,
            open: 0,
            closed: Vec::new(),
            typed: None,
        }
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// Открыта ли вкладка, с которой окно началось.
    pub(super) fn is_first(&self) -> bool {
        self.tabs.get(self.open).is_some_and(|(id, _)| *id == 1)
    }

    fn page(&self) -> Option<&PageTab> {
        self.tabs.get(self.open).map(|(_, tab)| tab)
    }

    pub(super) fn title(&self) -> String {
        let title = self.page().map_or("", |tab| &tab.title);
        format!("{title}{NAMED}")
    }

    /// Новая вкладка встаёт справа и открывается.
    pub(super) fn open(&mut self, tab: PageTab) {
        self.tabs.push((self.next, tab));
        self.next += 1;
        self.go(self.tabs.len() - 1);
    }

    fn go(&mut self, at: usize) {
        self.open = at;
        self.typed = None;
    }

    fn close_at(&mut self, at: usize) {
        let (id, tab) = self.tabs.remove(at);
        self.closed.push((at, id, tab));
        if at < self.open || self.open == self.tabs.len() {
            self.open = self.open.saturating_sub(1);
        }
        self.typed = None;
    }

    /// Нажата ли вкладка или её кнопка. `false`: это элемент страницы.
    pub(super) fn click(&mut self, id: &[i32]) -> bool {
        let [kind @ (TABS | CLOSES), id] = *id else {
            return false;
        };
        let Some(at) = self.tabs.iter().position(|(own, _)| *own == id) else {
            return false;
        };
        if kind == TABS {
            self.go(at);
        } else {
            self.close_at(at);
        }
        true
    }

    /// Поставить курсор в адресную строку, и сразу с этим текстом.
    pub(super) fn focus_address(&mut self, text: &str) {
        self.typed = Some(text.to_owned());
    }

    /// Набранное ложится в адресную строку. `false`: курсор на странице.
    pub(super) fn write(&mut self, text: &str) -> bool {
        self.typed
            .as_mut()
            .map(|typed| typed.push_str(text))
            .is_some()
    }

    /// «Назад» и «вперёд»: открытая вкладка возвращается на страницу, с которой ушла.
    fn step(&mut self, is_back: bool) {
        let Some((id, page)) = self.tabs.get_mut(self.open) else {
            return;
        };
        let (from, to) = if is_back {
            (&mut self.past, &mut self.ahead)
        } else {
            (&mut self.ahead, &mut self.past)
        };
        if let Some(at) = from.iter().rposition(|(own, _)| own == id) {
            let (_, was) = from.remove(at);
            to.push((*id, std::mem::replace(page, was)));
        }
        self.typed = None;
    }

    /// Клавиши браузера. `false`: стол такого не умеет.
    pub(super) fn press(&mut self, key: &str) -> bool {
        let count = self.tabs.len();
        match key {
            "ctrl+t" => {
                self.open(PageTab::blank());
                self.focus_address("");
            }
            "ctrl+w" | "ctrl+f4" => self.close_at(self.open),
            "ctrl+shift+t" => {
                if let Some((at, id, tab)) = self.closed.pop() {
                    let at = at.min(count);
                    self.tabs.insert(at, (id, tab));
                    self.go(at);
                }
            }
            "ctrl+tab" | "ctrl+pagedown" => self.go((self.open + 1) % count),
            "ctrl+shift+tab" | "ctrl+pageup" => self.go((self.open + count - 1) % count),
            "ctrl+9" => self.go(count - 1),
            "ctrl+l" | "alt+d" | "f6" => self.focus_address(""),
            "enter" if self.typed.as_ref().is_some_and(|t| !t.trim().is_empty()) => self.follow(),
            "alt+left" => self.step(true),
            "alt+right" => self.step(false),
            "ctrl+j" => self.open(PageTab {
                title: "Скачанные файлы".to_owned(),
                address: "chrome://downloads".to_owned(),
                ..PageTab::default()
            }),
            // Листание: на столе страница видна вся. От закладки, масштаба и скопированного в окне
            // ничего не прибавляется.
            "ctrl+d" | "ctrl+equal" | "ctrl+minus" | "ctrl+0" | "f11" | "ctrl+c" | "f5"
            | "ctrl+r" | "escape" | "esc" | "pagedown" | "pageup" | "home" | "end" | "up"
            | "down" => {}
            _ => {
                let digit = key
                    .strip_prefix("ctrl+")
                    .and_then(|d| d.parse::<usize>().ok());
                let Some(n) = digit.filter(|n| (1..9).contains(n)) else {
                    return false;
                };
                if n <= count {
                    self.go(n - 1);
                }
            }
        }
        true
    }

    /// `Enter` в адресной строке: эта вкладка уходит по адресу или в поиск.
    fn follow(&mut self) {
        let typed = self.typed.take().unwrap_or_default();
        let typed = typed.trim();
        let address = if typed.contains('.') && !typed.contains(' ') {
            typed.to_owned()
        } else {
            format!("google.com/search?q={}", typed.replace(' ', "+"))
        };
        if let Some((id, tab)) = self.tabs.get_mut(self.open) {
            let new = PageTab {
                title: typed.to_owned(),
                address,
                ..PageTab::default()
            };
            self.past.push((*id, std::mem::replace(tab, new)));
        }
    }

    pub(super) fn draw(&self, hands: &FakeUiHands, window: WindowRef) {
        let state = |selected, value: Option<&str>| ElementState {
            enabled: true,
            selected,
            value: value.map(Into::into),
            ..ElementState::default()
        };
        for (left, (at, (id, tab))) in (0..).step_by(200).zip(self.tabs.iter().enumerate()) {
            let own = [TABS, *id];
            let strip = placed(&own, &tab.title, UiRole::Tab, [left, 0, left + WIDE, 25]);
            let button = [left + WIDE - 30, 5, left + WIDE - 10, 20];
            let button = placed(&[CLOSES, *id], "Закрыть", UiRole::Button, button);
            hands
                .add(strip, UiScript::Done)
                .add(button, UiScript::Done)
                .set_state(&own, state(Some(at == self.open), None));
        }
        let Some(page) = self.page() else {
            return;
        };
        let typed = self.typed.as_deref();
        let bar = [200, 30, 900, 60];
        let paper = [0, 100, 1000, 1000];
        hands
            .add(
                placed(&ADDRESS, "Адресная строка", UiRole::Edit, bar),
                UiScript::Done,
            )
            .set_state(&ADDRESS, state(None, Some(typed.unwrap_or(&page.address))))
            .add(
                placed(&PAGE, &page.title, UiRole::Document, paper),
                UiScript::Done,
            )
            .set_state(
                &PAGE,
                ElementState {
                    scrolled: Some(0),
                    ..state(None, Some(&page.address))
                },
            )
            .set_focused_runtime_id(if typed.is_some() { &ADDRESS } else { &PAGE });
        if let Some(typed) = typed {
            hands
                .set_focused_element("Адресная строка и строка поиска", UiRole::Edit)
                .set_focused_value(typed);
        } else {
            hands.set_focused_element(&page.title, UiRole::Document);
        }
        if !page.text.is_empty() {
            hands.set_open_text(window, plain(&page.text));
        }
        // Chrome отдаёт текст и надписями, каждую на своём месте; низ длинной страницы за краем окна.
        let [left, first, right, end] = paper;
        for (n, line) in (0..).zip(page.text.lines()) {
            let top = first + n * LINE;
            let row = [left, top, right, top + LINE];
            let row = placed(&[LINES, n], line, UiRole::Text, row);
            if top + LINE <= end {
                hands.add(row, UiScript::Done);
            } else {
                hands.add_below(row);
            }
        }
        let below = page.text.lines().count();
        for ((n, (name, address)), top) in (0..)
            .zip(&page.links)
            .zip((first..).step_by(20).skip(below))
        {
            let own = [LINKS, n];
            let row = placed(
                &own,
                name,
                UiRole::Hyperlink,
                [left, top, right, top + LINE],
            );
            hands
                .add(row, UiScript::Done)
                .set_state(&own, state(None, Some(address)));
        }
    }
}
