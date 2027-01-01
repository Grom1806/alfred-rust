//! Руки внутри окон поддельного стола, где у каждого окна своё содержимое.
//!
//! [`FakeUiHands`] знает одно окно и помнит нажатия, а здесь нажатое ещё и действует: вкладки
//! браузера закрываются и открываются, набранное в Блокноте остаётся в его тексте. Чего стол не
//! умеет, он не выдаёт за сделанное молча, а записывает ([`FakeRoom::lacks`]): по такой просьбе нельзя
//! судить, справился ли Альфред.

mod hands;
mod sheet;
mod strip;
#[cfg(test)]
mod tests;

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use alfred_domain::WindowRef;

use self::sheet::Sheet;
pub use self::strip::PageTab;
use self::strip::Strip;
use super::{FakeDesktop, FakeUiHands, UiScript};
use crate::{Desktop, OpenText, UiElement, UiRect, UiRole};

/// Строки списка, прочитанные в эту минуту.
type Rows = Arc<dyn Fn() -> Vec<String> + Send + Sync>;
/// Куда уходит сохранённый текст: имя документа и он сам.
type Saves = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// Чем живёт окно.
enum Inside {
    /// Элементы стоят, как поставили.
    Plain,
    /// Блокнот.
    Sheet(Sheet),
    /// Браузер с вкладками.
    Strip(Strip),
    /// Документ, который можно только прочитать.
    Text(String),
    /// Папка: её строки спрашиваются при каждом взгляде.
    Rows(Rows),
}

struct Room {
    window: WindowRef,
    inside: Inside,
    /// Прежние листы Блокнота: они остались вкладками, а впереди новый.
    behind: Vec<Sheet>,
    /// Кнопки и прочее, что стоит в окне всегда.
    fixed: Vec<UiElement>,
    /// Окно, каким его видно сейчас.
    hands: Arc<FakeUiHands>,
}

#[derive(Default)]
struct State {
    rooms: Vec<Room>,
    /// Сколько раз набранное на столе уже разложено по окнам.
    typed: usize,
    /// Скопированное.
    clip: Option<String>,
    saves: Option<Saves>,
    lacks: Vec<String>,
}

impl State {
    fn lack(&mut self, what: String) {
        if !self.lacks.contains(&what) {
            self.lacks.push(what);
        }
    }
}

/// Окна поддельного стола изнутри.
pub struct FakeRoom {
    desk: FakeDesktop,
    state: Mutex<State>,
}

impl fmt::Debug for FakeRoom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.lock();
        f.debug_struct("FakeRoom")
            .field("rooms", &state.rooms.len())
            .field("lacks", &state.lacks)
            .finish_non_exhaustive()
    }
}

impl FakeRoom {
    /// Окна стола `desk`. Блокнот и браузер, которых сюда не ставили, появляются пустыми.
    pub fn new(desk: FakeDesktop) -> Self {
        Self {
            desk,
            state: Mutex::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Открытый Блокнот: `name` это имя файла, `at_end`: курсор уже в конце, хозяин писал.
    pub fn put_sheet(&self, window: WindowRef, name: &str, text: &str, at_end: bool) {
        self.put(window, Inside::Sheet(Sheet::new(name, text, at_end)));
    }

    /// Окно браузера с этими вкладками; открыта первая.
    pub fn put_tabs(&self, window: WindowRef, tabs: Vec<PageTab>) {
        self.put(window, Inside::Strip(Strip::new(tabs)));
    }

    /// Окно с документом: его текст виден, а меняют его не эти руки.
    pub fn put_document(&self, window: WindowRef, text: &str) {
        self.put(window, Inside::Text(text.to_owned()));
    }

    /// Окно папки: `rows` спрашивается при каждом взгляде, поэтому видно и только что сделанное.
    pub fn put_rows(
        &self,
        window: WindowRef,
        rows: impl Fn() -> Vec<String> + Send + Sync + 'static,
    ) {
        self.put(window, Inside::Rows(Arc::new(rows)));
    }

    /// Поставить в окно ещё один элемент: он стоит там, что бы ни менялось вокруг.
    pub fn add(&self, window: WindowRef, el: UiElement) {
        let mut state = self.lock();
        let at = self.room(&mut state, window);
        state.rooms[at].fixed.push(el);
        self.draw(&mut state, at);
    }

    /// Куда Блокнот отдаёт сохранённое.
    pub fn on_save(&self, saves: impl Fn(&str, &str) + Send + Sync + 'static) {
        self.lock().saves = Some(Arc::new(saves));
    }

    /// Страница открылась в браузере: новой вкладкой, как из ссылки, и она впереди.
    pub fn open_tab(&self, window: WindowRef, tab: PageTab) {
        self.with_strip(window, |strip| strip.open(tab));
    }

    /// Записать, чего ещё стол не умеет.
    pub fn cannot(&self, what: &str) {
        self.lock().lack(what.to_owned());
    }

    /// Чего просили у стола, а он не умеет.
    pub fn lacks(&self) -> Vec<String> {
        let mut state = self.lock();
        self.settle(&mut state);
        state.lacks.clone()
    }

    /// Текст открытого Блокнота; `None`: это не он.
    pub fn sheet_text(&self, window: WindowRef) -> Option<String> {
        let mut state = self.lock();
        self.settle(&mut state);
        let at = self.room(&mut state, window);
        match &state.rooms[at].inside {
            Inside::Sheet(sheet) => Some(sheet.text().to_owned()),
            _ => None,
        }
    }

    /// Листы Блокнота, от которых ушли на новый: каждый со своим заголовком.
    pub fn sheets_behind(&self, window: WindowRef) -> Vec<(String, String)> {
        let mut state = self.lock();
        self.settle(&mut state);
        let at = self.room(&mut state, window);
        let sheets = state.rooms[at].behind.iter();
        sheets.map(|s| (s.title(), s.text().to_owned())).collect()
    }

    fn put(&self, window: WindowRef, inside: Inside) {
        let mut state = self.lock();
        let at = self.room(&mut state, window);
        state.rooms[at].inside = inside;
        self.draw(&mut state, at);
    }

    /// Номер комнаты этого окна. О программе, которую запустили только что, стол ещё не говорил:
    /// Блокнот и браузер открываются пустыми.
    fn room(&self, state: &mut State, window: WindowRef) -> usize {
        if let Some(at) = state.rooms.iter().position(|r| r.window == window) {
            return at;
        }
        let exe = self.desk.window_exe(window).ok().flatten();
        let exe = exe.map_or_else(String::new, |exe| exe.to_lowercase());
        let inside = if exe == "notepad.exe" {
            Inside::Sheet(Sheet::blank())
        } else if alfred_domain::is_browser(&exe) {
            Inside::Strip(Strip::new(vec![PageTab::blank()]))
        } else {
            Inside::Plain
        };
        state.rooms.push(Room {
            window,
            inside,
            behind: Vec::new(),
            fixed: Vec::new(),
            hands: Arc::default(),
        });
        let at = state.rooms.len() - 1;
        self.draw(state, at);
        at
    }

    /// Нарисовать окно заново: элементы, место курсора, заголовок.
    fn draw(&self, state: &mut State, at: usize) {
        let room = &mut state.rooms[at];
        let window = room.window;
        let hands = FakeUiHands::new();
        hands.allow_keys();
        match &room.inside {
            Inside::Plain => {}
            Inside::Sheet(sheet) => {
                sheet.draw(&hands, window);
                self.desk.set_title(window, &sheet.title());
            }
            Inside::Strip(strip) => {
                strip.draw(&hands, window);
                self.desk.set_title(window, &strip.title());
            }
            Inside::Text(text) => {
                let page = [0, 100, 1000, 1000];
                let page = placed(&[1, -2], "Документ", UiRole::Document, page);
                hands
                    .set_focused_runtime_id(&page.runtime_id)
                    .set_focused_element("Документ", UiRole::Document)
                    .add(page, UiScript::Done)
                    .set_open_text(window, plain(text));
            }
            Inside::Rows(rows) => {
                for (n, name) in (1..).zip(rows()) {
                    let row = UiElement::new([4, n].into(), &name, UiRole::ListItem, true);
                    hands.add(row, UiScript::Done);
                }
            }
        }
        // Кнопки страницы ушли бы вместе с ней: они стоят только на первой вкладке.
        let is_seen = |inside: &Inside| match inside {
            Inside::Strip(strip) => strip.is_first(),
            _ => true,
        };
        if is_seen(&room.inside) {
            for el in &room.fixed {
                hands.add(el.clone(), UiScript::Done);
            }
        }
        room.hands = Arc::new(hands);
    }

    /// Разложить набранное на столе по окнам, которые были впереди в ту минуту.
    fn settle(&self, state: &mut State) {
        let news = self.desk.typed_after(state.typed);
        state.typed += news.len();
        for (front, text) in news {
            let at = state
                .rooms
                .iter()
                .position(|r| Some(r.window.handle) == front);
            let taken = match at.map(|at| &mut state.rooms[at].inside) {
                Some(Inside::Sheet(sheet)) => {
                    sheet.write(&text);
                    true
                }
                Some(Inside::Strip(strip)) => strip.write(&text),
                _ => false,
            };
            match at.filter(|_| taken) {
                Some(at) => self.draw(state, at),
                None => state.lack("показать набранное в этом окне".to_owned()),
            }
        }
    }

    /// Окно, каким его видно сейчас.
    fn seen(&self, window: WindowRef) -> Arc<FakeUiHands> {
        let mut state = self.lock();
        let at = self.room(&mut state, window);
        self.settle(&mut state);
        if matches!(state.rooms[at].inside, Inside::Rows(_)) {
            self.draw(&mut state, at);
        }
        Arc::clone(&state.rooms[at].hands)
    }

    /// То же для окна впереди; `None`: впереди пусто.
    fn front(&self) -> Option<Arc<FakeUiHands>> {
        let window = self.desk.foreground().ok().flatten()?;
        Some(self.seen(window))
    }

    /// Сделать что-то с вкладками окна. `None`: это не браузер.
    fn with_strip<T>(&self, window: WindowRef, act: impl FnOnce(&mut Strip) -> T) -> Option<T> {
        let mut state = self.lock();
        let at = self.room(&mut state, window);
        self.settle(&mut state);
        let Inside::Strip(strip) = &mut state.rooms[at].inside else {
            return None;
        };
        let done = act(strip);
        let is_empty = strip.is_empty();
        if is_empty {
            // С последней вкладкой закрывается и окно.
            let _ = self.desk.close(window);
        } else {
            self.draw(&mut state, at);
        }
        Some(done)
    }
}

/// Элемент окна на своём месте: по месту узнаётся, что внутри страницы, а что вокруг неё.
fn placed(id: &[i32], name: &str, role: UiRole, [left, top, right, bottom]: [i32; 4]) -> UiElement {
    let mut element = UiElement::new(id.into(), name, role, true);
    element.rect = Some(UiRect {
        left,
        top,
        right,
        bottom,
    });
    element
}

/// Текст окна целиком, без выделения.
fn plain(text: &str) -> OpenText {
    OpenText {
        text: text.into(),
        selected: false,
        cut: false,
    }
}
