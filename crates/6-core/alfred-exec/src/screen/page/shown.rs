//! Что из окна браузера видит мозг, когда просят не о странице: первый экран, `look`, следующий
//! круг и запрос, который собирается, пока хозяин говорит.
//!
//! В окне браузера лежит чужое: соседние вкладки, закладки, открытые раньше адреса. Мозгу идёт
//! только сама страница, если [`gate`] с ней согласен. Любой отказ, и остаются счётчики.

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use alfred_app_maps::private_path;
use alfred_desktop::{Desktop, UiElement, UiHands, UiRole};
use alfred_domain::{Guard, WindowRef};

use super::address::{message_field, own_field, password_field, private_site, within};
use super::{LastSeen, PageGate, PageRefusal, QuestionWords, gate, ordinary_title, untouched};
use crate::screen::leave::Leave;
use crate::screen::{
    ELEMENTS_WAIT, LABELS_MAX, LOOK_WAIT, SITE_MAX, Seen, TITLE_MAX, URL_MAX, browser_soon, clean,
};
use crate::services::WebHands;
use crate::{Clock, Executor, IntentLog};

/// Столько живёт проверка страницы: за это время мозг успевает попросить её текст.
const CHECKED: Duration = Duration::from_secs(5);

/// Страница, которую проверил последний экран мозга. Ради её текста окно не читается второй раз: у
/// браузера это занимает до трёх четвертей секунды.
#[derive(Debug)]
pub(in crate::screen) struct Checked {
    window: WindowRef,
    gate: PageGate,
    /// Где стоял фокус: щелчок по странице и всплывший поверх неё вход его уводят.
    focus: Box<[i32]>,
    at: Duration,
}

/// Страница, о которой мозгу можно рассказать.
pub(in crate::screen) struct PageSeen {
    gate: PageGate,
    /// Элементы самой страницы: ни вкладок, ни закладок, ни строки адреса, ни кнопок браузера.
    pub(in crate::screen) inside: Vec<UiElement>,
    /// Элемент под курсором; может быть и вне страницы.
    pub(in crate::screen) focus: Box<[i32]>,
}

impl PageSeen {
    /// На странице почта или переписка.
    pub(in crate::screen) const fn letters(&self) -> bool {
        self.gate.letters
    }

    /// Проверка и элементы страницы порознь: снимку нужны обе.
    pub(super) fn apart(self) -> (PageGate, Vec<UiElement>) {
        (self.gate, self.inside)
    }

    pub(in crate::screen) fn last_seen(&self) -> LastSeen {
        LastSeen(self.gate.address.clone())
    }

    /// На странице ещё ничего нет: пришёл один её адрес.
    pub(in crate::screen) fn bare(&self) -> bool {
        let page = self.gate.document().map(|d| &d.runtime_id);
        self.inside.iter().all(|e| Some(&e.runtime_id) == page)
    }

    /// Стоят ли слова вопроса в том, что с неё прочитано.
    pub(in crate::screen) fn says(&self, asked: &QuestionWords) -> bool {
        asked.stand_in(self.inside.iter().map(|e| &*e.name))
    }

    /// Та же проверенная страница, если её текст можно спросить без нового чтения окна. Переписка
    /// в соцсети открывается поверх ленты без нового адреса: там решает только свежее окно.
    pub(in crate::screen) fn checked(&self) -> Option<&PageGate> {
        let whole = self.gate.document().is_some() && !self.gate.address.social();
        whole.then_some(&self.gate)
    }

    /// То же, чтобы запомнить до просьбы мозга о тексте.
    pub(in crate::screen) fn checked_at(&self, window: WindowRef, at: Duration) -> Option<Checked> {
        Some(Checked {
            window,
            gate: self.checked()?.clone(),
            focus: self.focus.clone(),
            at,
        })
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Страница уже прочитанного окна с заголовком `title`. Отказ: мозгу о ней только счётчики.
    ///
    /// Курсор в строке адреса, в любом другом поле самого браузера или неизвестно где тоже отказ:
    /// подсказки под строкой лежат поверх страницы, а в них адреса, которые хозяин открывал.
    pub(in crate::screen) fn page_seen(
        &self,
        window: WindowRef,
        title: &str,
        seen: &Seen,
        leave: Leave,
    ) -> Result<PageSeen, PageRefusal> {
        let all = &seen.all;
        let hands = self.hands.as_ref().filter(|_| !all.is_empty());
        let hands = hands.ok_or(PageRefusal::NoText)?;
        let gate = gate(hands, window, title.into(), seen, (ELEMENTS_WAIT, leave))
            .and_then(|gate| self.same_site(window, gate, leave))?;
        let document = gate.document();
        let page = document.and_then(|d| d.rect);
        let focus = hands.focused_runtime_id().ok().flatten();
        let focus = focus.ok_or(PageRefusal::NoAddress)?;
        let own = match all.iter().find(|e| e.runtime_id == focus) {
            Some(focused) => own_field(focused, page),
            // Поля страницы здесь все: другое поле может стоять только в боковой панели браузера.
            None if seen.page().is_some() => {
                let focused = hands.focused_element().ok().flatten();
                let focused = focused.ok_or(PageRefusal::NoText)?;
                matches!(focused.role, UiRole::Edit | UiRole::ComboBox)
            }
            None => false,
        };
        if own {
            return Err(PageRefusal::Other);
        }
        // Рамка не говорит, чьё это: «Сохранить пароль?» с именем входа, список автозаполнения и
        // окно расширения лежат поверх страницы. Поэтому спрашивается дерево самой страницы.
        let mut inside: Vec<UiElement> = document.cloned().into_iter().collect();
        if let Some((_, in_view)) = seen.page() {
            inside.extend_from_slice(in_view);
        } else if let Some(document) = document {
            let read = hands.inside(window, document, ELEMENTS_WAIT);
            inside.extend(read.map_err(|_| PageRefusal::NoText)?);
        }
        // Поле пароля или сообщения могло появиться уже после снимка окна.
        let chat = gate.address.social() && inside.iter().any(message_field);
        if chat && !leave.opens(&[Guard::Chats]) {
            return Err(PageRefusal::Letters);
        }
        if inside.iter().any(password_field) && !leave.opens(&[Guard::Secrets]) {
            return Err(PageRefusal::Login);
        }
        inside.retain(|e| within(e, page));
        Ok(PageSeen {
            gate,
            inside,
            focus,
        })
    }

    /// Окно браузера впереди. Что в нём за страница, здесь не решается.
    pub fn front_browser(&self) -> Option<WindowRef> {
        let front = self.desktop.foreground().ok().flatten()?;
        self.browser_in(front).then_some(front)
    }

    /// Можно ли вести дело дальше на странице браузера впереди без нового слова хозяина. Частное
    /// окно и попытка теста закрыты; почту, переписку, банк и вход решают таблица защиты и слова
    /// просьбы, документ или настройки сайта открывает просьба о них. Адрес ещё не виден (страница грузится): дело не обрывается, а сам
    /// экран покажет только счётчики, см. [`Self::page_seen`].
    pub fn page_goes_on(&self) -> bool {
        let Some((window, hands)) = self.front_browser().zip(self.hands.as_ref()) else {
            return false;
        };
        let Some(title) = self.desktop.window_title(window).ok().flatten() else {
            return false;
        };
        // Личное по заголовку окно даже не читается.
        let told = self.told.as_ref().map(|(told, _)| &**told);
        let leave = self.leave_in(Some(window), told);
        if ordinary_title(&title, leave).is_err() {
            return false;
        }
        let started = Instant::now();
        let seen = browser_soon(hands, window, ELEMENTS_WAIT);
        let gate = gate(hands, window, title.clone(), &seen, (ELEMENTS_WAIT, leave))
            .and_then(|gate| self.same_site(window, gate, leave));
        let goes = match gate {
            Ok(_) | Err(PageRefusal::NoAddress | PageRefusal::NoText) => true,
            Err(
                PageRefusal::Private
                | PageRefusal::Letters
                | PageRefusal::PrivateWindow
                | PageRefusal::Login
                | PageRefusal::Exam
                | PageRefusal::Other
                | PageRefusal::Chats(_),
            ) => false,
        };
        // Свой шаг страницу ещё меняет: её следующий экран прочитает сам.
        if goes && !self.aim.stepped() {
            self.ahead.keep(window, &title, seen, started);
        }
        goes
    }

    /// Страница, которую только что проверил экран мозга, если с тех пор ничего не случилось: своего
    /// шага не было, хозяин ничего не нажал, фокус, адрес и заголовок те же. Сам текст читается
    /// свежим. Берётся один раз: не подошла, окно читается как обычно.
    pub(super) fn just_checked(
        &self,
        hands: &Arc<dyn UiHands>,
        window: WindowRef,
        leave: Leave,
    ) -> Option<PageGate> {
        let (checked, then) = {
            let mut screen = self.screen.lock();
            (screen.checked.take()?, screen.hand)
        };
        let gate = PageGate {
            wait: LOOK_WAIT,
            ..checked.gate
        };
        let focus = || hands.focused_runtime_id().ok().flatten();
        (checked.window == window
            && self.clock.now().saturating_sub(checked.at) < CHECKED
            && !self.aim.stepped()
            && self
                .desktop
                .owner_hand()
                .is_some_and(|now| untouched(then, now))
            && gate.open_to(leave)
            && focus().is_some_and(|now| now == checked.focus)
            && matches!(hands.focused_is_password(), Ok(false))
            && self.same_page(hands, window, &gate))
        .then_some(gate)
    }

    /// Впереди всё ещё та страница, которую показали.
    pub(in crate::screen) fn still_seen(&self, window: WindowRef, page: &PageSeen) -> bool {
        self.hands
            .as_ref()
            .is_some_and(|hands| self.same_page(hands, window, &page.gate))
    }

    /// Вкладка браузера самого Альфреда. `None`: её нет или страница на ней личная.
    ///
    /// Личный раздел сайта, которому хозяин велел учиться (`site`), виден: иначе в админке,
    /// куда он сам послал, Альфред был бы слеп.
    pub(in crate::screen) fn own_tab(&self) -> Option<String> {
        let t = self.web.as_deref().and_then(WebHands::active_tab)?;
        if private_site(&t.url, &t.title) || (t.site.is_empty() && private_path(&t.url)) {
            return None;
        }
        // После `?` и `#` бывают ключи входа, а мозгу хватает самой страницы.
        let url = t.url.split(['?', '#']).next().unwrap_or_default();
        let mut line = format!(
            "вкладка браузера: «{}» {}\n",
            clean(&t.title, TITLE_MAX),
            clean(url, URL_MAX)
        );
        if !t.labels.is_empty() {
            // Что на странице можно нажать и заполнить (из карты сайта): «нажми <подпись>».
            let _ = writeln!(line, "на странице: {}", clean(&t.labels, LABELS_MAX));
        }
        if !t.site.is_empty() {
            // Справка по изученному сайту: чужие подписи в помеченном блоке данных.
            let _ = writeln!(line, "{}", clean(&t.site, SITE_MAX));
        }
        Some(line)
    }
}

#[cfg(test)]
mod tests;
