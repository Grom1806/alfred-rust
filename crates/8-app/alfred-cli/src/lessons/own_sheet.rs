//! Свой лист для урока: открыть программу, доказать, что лист новый и пустой, узнавать его перед
//! каждым шагом и закрыть, не тронув чужого. Нет доказательства — урока нет.

mod dialog;
mod front;
mod left;

use std::cell::RefCell;
use std::time::{Duration, Instant};

use alfred_desktop::{Desktop, DesktopError, UiHands, UiQuery, UiRole, normalize};
use alfred_domain::{AppId, WindowCmd, WindowRef};
use alfred_exec::{controls, see};
use alfred_lessons::{
    BACK_TRIES, Back, NOT_BACK, POLL, Passed, SheetName, Trait, document_tabs, names_file,
    probe_part, steady, traits, way_back,
};
use alfred_windows::{SheetGuard, WindowsDesktop};

use front::scene;
pub(crate) use front::who;
pub(crate) use left::Unproven;

/// Ждёт ли окно впереди ответа на вопрос. Не прочитать — считаем, что ждёт.
pub(crate) fn asks(desktop: &WindowsDesktop) -> bool {
    asked(desktop).unwrap_or(true)
}

/// То же, но «не прочитать» отдельно от «спрашивает».
pub(crate) fn asked(desktop: &WindowsDesktop) -> Result<bool, DesktopError> {
    Ok(desktop.front_dialog()?.is_some() || desktop.dialog_in_focus()?.is_some())
}

/// Сколько ждём окно программы.
const OPEN_WAIT: Duration = Duration::from_secs(20);
/// Сколько ждём, пока открытое окно выйдет вперёд.
const FRONT_WAIT: Duration = Duration::from_secs(5);
/// Сколько ждём закрытия окна или вопроса о сохранении.
const CLOSE_WAIT: Duration = Duration::from_secs(2);
/// Сколько ещё ждём то же от программы, которая за это время не ответила.
const SLOW_CLOSE: Duration = Duration::from_secs(6);
const CLOSE_POLL: Duration = Duration::from_millis(250);
/// Сколько ждём, пока вкладка закроется и заголовок сменится.
const TAB_WAIT: Duration = Duration::from_millis(700);
/// Сколько секунд ждём зависшую программу, прежде чем оставить её в покое.
const PATIENCE_SECS: u64 = 10;
/// Как программы называют «закрыть без сохранения».
const DISCARD: &[&str] = &[
    "не сохранять",
    "don't save",
    "don’t save",
    "nicht speichern",
    "отменить изменения",
    "discard changes",
    "änderungen verwerfen",
    "закрыть без сохранения",
    "close without saving",
    "ohne speichern schließen",
    "schließen ohne speichern",
];
/// Сколько ждём, что заголовок ответит на «создать».
const ANSWER_WAIT: Duration = Duration::from_secs(3);
/// Сколько раз просим новый лист. Третий нужен программам со стартовой страницей: первое «создать»
/// лишь уводит с неё, и сравнивать номера ещё не с чем.
const ASKS: usize = 3;
// Отказы разные, чтобы по отчёту было видно, чего не хватило. Самих заголовков в них нет.
const RETURNED: &str = "программа вернула прошлый документ: его не трогаю";
const NOT_EMPTY: &str = "на листе уже есть текст: в нём может быть ваш документ";
const UNREAD: &str = "не прочитать, пуст ли лист: в нём может быть ваш документ";
const UNNAMED: &str = "по имени листа не видно, что он новый: в нём может быть ваш документ";
const CAME_BACK: &str = "хозяин вернулся";

/// Слово хозяина на основной экран в названный день. Получить его можно только через
/// [`MainScreen::on`] или [`MainScreen::standing`].
pub(crate) struct MainScreen(());

impl MainScreen {
    /// Постоянное слово хозяина: программа названа им в списке учёбы, а его самого нет.
    pub(crate) fn standing() -> Self {
        Self(())
    }

    /// `day` названо в команде, `today` на часах. Разрешение действует, пока эти дни совпадают.
    pub(crate) fn on(day: &str, today: &str) -> Result<Self, &'static str> {
        if day == today {
            Ok(Self(()))
        } else {
            Err("разрешение на основной экран дано на другой день")
        }
    }
}

/// Лист, который создал сам Альфред.
pub(crate) struct OwnSheet {
    pub(crate) window: WindowRef,
    name: SheetName,
    /// Сколько листов Альфред попросил: столько вкладок он и уберёт за собой.
    asked: usize,
    /// Остальные окна, через которые прошли к листу. Закрываются после урока: закрытие окна со
    /// стартовой страницей у некоторых программ закрывает и всю программу вместе с листом.
    others: Vec<WindowRef>,
    passed: Passed<WindowRef>,
    /// Что на этом листе напечатал Альфред: программа может назвать лист этими словами.
    typed: RefCell<Vec<String>>,
    /// Не трогал ли хозяин этой программы с тех пор, как лист доказан пустым.
    guard: SheetGuard,
}

/// Почему листа нет и что осталось на экране.
pub(crate) type Refusal = (&'static str, Option<Unproven>);

/// Свой лист и сколько раз его просили.
type Proven = (WindowRef, SheetName, usize);

/// Попросить закрыться окна, через которые прошли к листу, если документ в них не сменился.
fn close_passed(desktop: &WindowsDesktop, windows: &[WindowRef], passed: &Passed<WindowRef>) {
    for w in windows {
        if !alfred_windows::owner_came() && passed.may_close(w, &title(desktop, *w)) {
            let _ = desktop.close(*w);
        }
    }
}

fn title(desktop: &WindowsDesktop, window: WindowRef) -> String {
    let title = desktop.window_title(window).ok().flatten();
    title.unwrap_or_default().into()
}

/// Столько заголовок должен простоять, чтобы считаться окончательным.
const QUIET: Duration = Duration::from_millis(350);
/// То же сразу после запуска: программа ещё грузится и может вернуть прошлый документ хозяина.
const START_QUIET: Duration = Duration::from_secs(1);
/// Дольше этого перемен заголовка не ждём.
const TITLE_WAIT: Duration = Duration::from_secs(5);
/// Дольше этого не ждём отклика на «создать».
const NEW_WAIT: Duration = Duration::from_secs(1);

/// Заголовок, когда он перестал меняться: программы дописывают его, пока загружаются.
fn settled(desktop: &WindowsDesktop, window: WindowRef, quiet: Duration) -> String {
    steady(
        quiet,
        TITLE_WAIT,
        POLL,
        || title(desktop, window),
        |a, b| a == b,
    )
}

/// Что видно впереди: окно, его заголовок и есть ли вопросы.
fn glance(desktop: &WindowsDesktop, pid: u32) -> (Option<WindowRef>, String, usize) {
    let front = desktop.foreground().ok().flatten();
    let shown = front.map_or_default(|w| title(desktop, w));
    let asks = desktop.dialogs_of(pid).map_or(0, |d| d.len());
    (front, shown, asks)
}

/// Дождаться отклика на «создать» (другое окно, заголовок или вопрос) и покоя после него.
fn responded(desktop: &WindowsDesktop, pid: u32, before: &(Option<WindowRef>, String, usize)) {
    let until = Instant::now() + NEW_WAIT;
    while Instant::now() < until && glance(desktop, pid) == *before {
        std::thread::sleep(POLL);
    }
    let left = until.saturating_duration_since(Instant::now());
    steady(QUIET, left, POLL, || glance(desktop, pid), |a, b| a == b);
}

/// Пуст ли лист: редактор текста отдаёт пустую строку или на холсте ничего не нарисовано.
/// Не прочитать — значит не доказано.
fn blank(desktop: &WindowsDesktop, window: WindowRef) -> bool {
    match desktop.focused_value() {
        Ok(Some(text)) => return text.trim().is_empty(),
        Ok(None) => {}
        Err(_) => return false,
    }
    // Документ или поле с нечитаемым текстом: судить по картинке нельзя, текст может быть выше.
    if unread_document(desktop, window) {
        return false;
    }
    let Ok(elements) = desktop.find(window, &UiQuery::new("", None)) else {
        return false;
    };
    see(desktop, window, &controls(&elements))
        .and_then(|(frame, area)| alfred_sight::look_at(&frame, area))
        .is_some_and(|canvas| canvas.items.is_empty())
}

/// Есть ли в окне документ, о тексте которого ничего не известно. Не прочитать окно — есть.
fn unread_document(desktop: &WindowsDesktop, window: WindowRef) -> bool {
    desktop
        .find(window, &UiQuery::new("", Some(UiRole::Document)))
        .map_or(true, |found| !found.is_empty())
}

/// Открыто ли в окне несколько документов вкладками. Не прочитать — считаем, что нет: лист всё
/// равно придётся доказать.
fn many_tabs(desktop: &WindowsDesktop, window: WindowRef, title: &str) -> bool {
    tabs_beside(desktop, window, title).unwrap_or(false)
}

/// То же, но честно: `None` — вкладки не прочитать.
fn tabs_beside(desktop: &WindowsDesktop, window: WindowRef, title: &str) -> Option<bool> {
    let tabs = desktop
        .find(window, &UiQuery::new("", Some(UiRole::Tab)))
        .ok()?;
    let placed: Vec<(&str, i32, i32)> = tabs
        .iter()
        .filter_map(|t| t.rect.map(|r| (&*t.name, r.top, r.bottom)))
        .collect();
    Some(document_tabs(title, &placed) > 1)
}

/// Текст редактора под курсором. Кнопка, ячейка или строка списка — не редактор: «выделить всё»
/// там выделило бы все записи, а не текст.
fn editor_text(desktop: &WindowsDesktop) -> Option<Box<str>> {
    let focused = desktop.focused_element().ok().flatten()?;
    matches!(focused.role, UiRole::Edit | UiRole::Document)
        .then(|| desktop.focused_value().ok().flatten())
        .flatten()
}

impl OwnSheet {
    /// Открыть программу на своём листе. Ошибка — готовые слова. Окно, в котором лист не доказан,
    /// только просится закрыться: на его вопросы ответит хозяин. Окна, которые программа открыла
    /// сама, остаются как есть. `tell`: ход дела без заголовков и текста.
    pub(crate) fn open(
        desktop: &WindowsDesktop,
        app: &AppId,
        stop: &dyn Fn() -> bool,
        main: Option<&MainScreen>,
        tell: &dyn Fn(&str),
    ) -> Result<Self, &'static str> {
        Self::open_or_leave(desktop, app, stop, main, tell).map_err(|(why, _)| why)
    }

    /// То же, но окна, брошенные из-за вернувшегося хозяина, отдаются: их закроют, когда он отойдёт.
    pub(crate) fn open_or_leave(
        desktop: &WindowsDesktop,
        app: &AppId,
        stop: &dyn Fn() -> bool,
        main: Option<&MainScreen>,
        tell: &dyn Fn(&str),
    ) -> Result<Self, Refusal> {
        if main.is_none() && !desktop.second_screen() {
            return Err((
                "второго экрана нет, а основной занят хозяином: не учусь",
                None,
            ));
        }
        let windows = || desktop.find_app(app).unwrap_or_default();
        if !windows().is_empty() || desktop.background_running(app).unwrap_or(true) {
            return Err((
                "программа уже открыта, там могут быть ваши документы: закройте её и повторите",
                None,
            ));
        }
        let behind = desktop.foreground().ok().flatten();
        desktop
            .open_app(app)
            .map_err(|_| ("не запускается", None))?;
        let until = Instant::now() + OPEN_WAIT;
        while windows().is_empty() {
            if Instant::now() > until {
                return Err(("окно не появилось", None));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        tell(&format!("запущена: {}", scene(desktop, &windows())));
        let mut passed = Passed::default();
        // Новый лист мог открыться своим окном, и снова на основном экране: там не учимся, а свой
        // лист закроет ветка отказа ниже.
        let found = Self::prove(desktop, &windows, stop, &mut passed, main, tell, behind).and_then(
            |sheet| {
                if main.is_some() || desktop.move_aside(sheet.0) {
                    Ok(sheet)
                } else {
                    Err("окно не ушло на второй экран: не учусь")
                }
            },
        );
        let mut others = windows();
        match found {
            Ok((window, name, asked)) => {
                others.retain(|w| *w != window);
                Ok(Self {
                    window,
                    name,
                    asked,
                    others,
                    passed,
                    typed: RefCell::default(),
                    guard: SheetGuard::new(window.pid),
                })
            }
            Err(why) => {
                let left = Unproven {
                    windows: others,
                    passed,
                };
                if stop() {
                    return Err((why, Some(left)));
                }
                left.close(desktop);
                Err((why, None))
            }
        }
    }

    fn prove(
        desktop: &WindowsDesktop,
        windows: &dyn Fn() -> Vec<WindowRef>,
        stop: &dyn Fn() -> bool,
        passed: &mut Passed<WindowRef>,
        main: Option<&MainScreen>,
        tell: &dyn Fn(&str),
        behind: Option<WindowRef>,
    ) -> Result<Proven, &'static str> {
        // Заставка сменяется окном программы: считаются окна, которые перестали меняться.
        let (there, before) = steady(
            START_QUIET,
            TITLE_WAIT,
            POLL,
            || {
                let all = windows();
                let shown = all.first().map_or_default(|w| title(desktop, *w));
                (all, shown)
            },
            |a, b| a == b,
        );
        let first = *there.first().ok_or("окно не появилось")?;
        // Программа вернула прошлые документы: хозяйское лучше не трогать вовсе,
        // в том числе не переносить на другой экран.
        if windows().len() != 1 || names_file(&before) || many_tabs(desktop, first, &before) {
            return Err(RETURNED);
        }
        Self::rise(desktop, windows, stop, tell, first, behind);
        // Расширение в заголовке бывает скрыто: прошлый документ выдаёт его текст.
        if Self::front(desktop, windows) == Some(first)
            && editor_text(desktop).is_some_and(|text| !text.trim().is_empty())
        {
            return Err(NOT_EMPTY);
        }
        // Основной экран остаётся хозяину (его слово 22.12). Заставка может и не уйти: итог строго
        // проверит `open`.
        if main.is_none() && !stop() {
            let _ = desktop.move_aside(first);
        }
        passed.note(first, &before);
        let mut shown = before;
        for ask in 1..=ASKS {
            let there = windows();
            let made = Self::create(desktop, windows, stop, &shown);
            tell(&format!(
                "просьба о листе {ask}: {}",
                scene(desktop, &windows())
            ));
            let (window, now) = made?;
            // Пока ждали, хозяин мог сесть за компьютер и открыть своё.
            if stop() {
                return Err(CAME_BACK);
            }
            if names_file(&now) {
                return Err(RETURNED);
            }
            passed.note(window, &now);
            // Рядом само появилось ещё окно: это прошлый документ, а не ответ на «создать».
            if windows().iter().any(|w| !passed.knows(w)) {
                return Err(RETURNED);
            }
            // Непустой текст не бывает новым листом, какой бы номер ни стоял в заголовке: где-то
            // Ctrl+N значит «следующий».
            match desktop.focused_value() {
                Ok(Some(text)) if text.trim().is_empty() => {}
                Ok(Some(_)) => return Err(NOT_EMPTY),
                // Текст документа не прочитать: новым его доказывает только своё новое окно.
                Ok(None) if !there.contains(&window) || !unread_document(desktop, window) => {}
                Ok(None) | Err(_) if ask == ASKS => return Err(UNREAD),
                Ok(None) | Err(_) => {
                    shown = now;
                    continue;
                }
            }
            if ask > 1 {
                if let Some(name) = SheetName::by_count(&shown, &now) {
                    return Ok((window, name, ask));
                }
                if let Some(name) = SheetName::untitled(&now) {
                    return if windows().len() == 1 && blank(desktop, window) {
                        Ok((window, name, ask))
                    } else {
                        Err(UNREAD)
                    };
                }
            }
            shown = now;
        }
        Err(UNNAMED)
    }

    /// Попросить новый лист по общему обычаю; он может открыться и своим окном. Отдаёт окно
    /// впереди и его заголовок.
    fn create(
        desktop: &WindowsDesktop,
        windows: &dyn Fn() -> Vec<WindowRef>,
        stop: &dyn Fn() -> bool,
        shown: &str,
    ) -> Result<(WindowRef, String), &'static str> {
        let front = Self::front_soon(desktop, windows, stop)?;
        if stop() {
            return Err(CAME_BACK);
        }
        if !alfred_windows::wait_until_responsive(front.handle, PATIENCE_SECS) {
            return Err("программа не отвечает");
        }
        let quiet = desktop.dialogs_of(front.pid).is_ok_and(|d| d.is_empty());
        let before = glance(desktop, front.pid);
        desktop
            .send_keys(front, "ctrl+n")
            .map_err(|_| "новый лист не создать")?;
        responded(desktop, front.pid, &before);
        if quiet && !stop() {
            Self::accept_size(desktop, front.pid);
        }
        // Безымянный лист зовётся одинаково, другого заголовка ждать незачем.
        if SheetName::untitled(shown).is_none() && !Self::answered(desktop, windows, shown) {
            // Стартовая страница может не слышать «создать»: «Escape» уводит с неё на пустой лист,
            // а на самом листе ничего не меняет.
            let front = Self::front_soon(desktop, windows, stop)?;
            if stop() {
                return Err(CAME_BACK);
            }
            // Вопрос программы («восстановить документы?») «Escape» отклонил бы за хозяина.
            let asks = !desktop.dialogs_of(front.pid).is_ok_and(|d| d.is_empty()) || asks(desktop);
            if !asks && desktop.send_sequence(front, "escape").is_ok() {
                Self::answered(desktop, windows, shown);
            }
        }
        let window = Self::front_soon(desktop, windows, stop)?;
        Ok((window, settled(desktop, window, QUIET)))
    }

    /// Дождаться, что заголовок сменится: тяжёлая программа отвечает не сразу.
    fn answered(
        desktop: &WindowsDesktop,
        windows: &dyn Fn() -> Vec<WindowRef>,
        shown: &str,
    ) -> bool {
        let until = Instant::now() + ANSWER_WAIT;
        while Instant::now() < until {
            if Self::front(desktop, windows).is_some_and(|w| title(desktop, w) != shown) {
                return true;
            }
            std::thread::sleep(POLL);
        }
        false
    }

    /// Программы для рисования спрашивают размер нового листа. Согласиться с их размером, только
    /// если окно появилось в ответ на «создать», стоит впереди и в нём есть поля ширины и высоты:
    /// вопросы о чужом (восстановить, обновить, сохранить) остаются без ответа.
    fn accept_size(desktop: &WindowsDesktop, pid: u32) {
        let Some(asks) = desktop.foreground().ok().flatten() else {
            return;
        };
        if desktop.dialogs_of(pid).ok().as_deref() != Some(&[asks]) {
            return;
        }
        let elements = desktop
            .find(asks, &UiQuery::new("", None))
            .unwrap_or_default();
        let sized = traits(elements.iter().map(|e| &*e.name)).contains(&Trait::Numbers);
        let losing = elements
            .iter()
            .any(|e| DISCARD.contains(&&*normalize(&e.name)));
        if sized && !losing && desktop.send_keys(asks, "enter").is_ok() {
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    fn front(desktop: &WindowsDesktop, windows: &dyn Fn() -> Vec<WindowRef>) -> Option<WindowRef> {
        let front = desktop.foreground().ok().flatten()?;
        windows().contains(&front).then_some(front)
    }

    /// То же, но новое окно выходит вперёд не сразу: между двумя окнами впереди бывает пусто.
    fn front_soon(
        desktop: &WindowsDesktop,
        windows: &dyn Fn() -> Vec<WindowRef>,
        stop: &dyn Fn() -> bool,
    ) -> Result<WindowRef, &'static str> {
        let until = Instant::now() + TAB_WAIT;
        loop {
            if let Some(front) = Self::front(desktop, windows) {
                return Ok(front);
            }
            if stop() || Instant::now() >= until {
                return Err("окно не впереди");
            }
            std::thread::sleep(POLL);
        }
    }

    /// Альфред напечатает это на листе.
    pub(crate) fn will_type(&self, text: &str) {
        self.typed.borrow_mut().push(text.to_owned());
    }

    /// Как лист зовётся в этом заголовке: прежним именем или началом набранного Альфредом.
    fn called(&self, title: &str) -> Option<SheetName> {
        if self.name.still(title) {
            return Some(self.name.clone());
        }
        SheetName::by_text(title, &self.typed.borrow())
    }

    /// Впереди ли всё ещё свой лист: в том же окне мог открыться другой документ.
    pub(crate) fn in_front(&self, desktop: &WindowsDesktop) -> bool {
        if desktop.foreground().ok().flatten() != Some(self.window) {
            return false;
        }
        let title = title(desktop, self.window);
        // Имя из остатка пробы годится, только если и на листе ничего, кроме неё.
        self.called(&title).is_some()
            || SheetName::maybe_probe(&title)
                && matches!(desktop.focused_value(), Ok(Some(text)) if probe_part(&text))
    }

    /// Вернуться к своему листу после изучения программы. Проверка листа та же
    /// ([`Self::in_front`]): не узнали — отказ. `strict`: чужое окно впереди сразу отказ.
    pub(crate) fn come_back(
        &self,
        desktop: &WindowsDesktop,
        stop: &dyn Fn() -> bool,
        strict: bool,
    ) -> Result<(), &'static str> {
        let (mut escaped, mut refused) = (false, false);
        for tried in 0..=BACK_TRIES {
            if stop() {
                return Err(CAME_BACK);
            }
            let front = desktop.foreground().ok().flatten();
            let front = front.map(|w| (w, w.pid == self.window.pid));
            if strict && front.is_some_and(|(_, ours)| !ours) {
                return Err("вперёд вышло чужое окно: фокус у него не забираю");
            }
            let proven = self.in_front(desktop)
                && desktop
                    .dialogs_of(self.window.pid)
                    .is_ok_and(|d| d.is_empty());
            match way_back(front, self.window, asks(desktop), proven, escaped, tried) {
                Back::Here => return Ok(()),
                Back::Escape => {
                    escaped = true;
                    let _ = desktop.send_sequence(self.window, "escape");
                }
                Back::Focus => {
                    refused = desktop.set_state(self.window, WindowCmd::Focus).is_err();
                }
                Back::GiveUp(why) if front.is_some_and(|(_, ours)| !ours) => {
                    return Err(self.why_behind(desktop, refused).unwrap_or(why));
                }
                Back::GiveUp(why) => return Err(why),
            }
            std::thread::sleep(TAB_WAIT);
        }
        Err(NOT_BACK)
    }

    /// Почему своё окно не выходит вперёд. `None`: по виду с ним всё в порядке.
    fn why_behind(&self, desktop: &WindowsDesktop, refused: bool) -> Option<&'static str> {
        match desktop.observe(self.window) {
            Err(_) => Some("после изучения своё окно закрылось: дальше не иду"),
            Ok(s) if s.minimized => Some("после изучения своё окно свёрнуто: дальше не иду"),
            Ok(s) if !s.visible => Some("после изучения своё окно спрятано: дальше не иду"),
            Ok(_) if refused => Some("система не выводит своё окно вперёд: дальше не иду"),
            Ok(_) => None,
        }
    }

    /// Впереди ли своё окно при уборке: лист закрыт, и видна одна из пустых вкладок, через которые к
    /// нему прошли.
    fn ours_to_close(&self, desktop: &WindowsDesktop) -> bool {
        self.in_front(desktop)
            || desktop.foreground().ok().flatten() == Some(self.window)
                && self.passed.was(&self.window, &title(desktop, self.window))
                && editor_text(desktop).is_some_and(|t| t.trim().is_empty())
    }

    /// Стереть остаток пробы и закрыть вкладки, которые попросил сам Альфред. Иначе программа,
    /// которая возвращает несохранённое, при каждом запуске показывала бы их как прошлые документы.
    fn tidy(&self, desktop: &WindowsDesktop) {
        let window = self.window;
        let mine = || !alfred_windows::owner_came() && self.ours_to_close(desktop);
        // Стирается только текст, в котором ничего, кроме пробы: и до выделения, и после. На листе,
        // где Альфред печатал на учёбе, всё его: лист был пуст, и имя у него то же.
        let ours = |t: &str| probe_part(t) || !self.typed.borrow().is_empty();
        let probe = || mine() && editor_text(desktop).is_some_and(|t| ours(&t));
        if probe() && desktop.send_keys(window, "ctrl+a").is_ok() && probe() {
            let _ = desktop.send_sequence(window, "delete");
            std::thread::sleep(TAB_WAIT);
        }
        for _ in 0..self.asked {
            // Прошлых вкладок в окне не было, а в этой пусто: терять в ней нечего.
            if !mine()
                || editor_text(desktop).is_none_or(|t| !t.trim().is_empty())
                || !many_tabs(desktop, window, &title(desktop, window))
                || desktop.send_keys(window, "ctrl+w").is_err()
            {
                return;
            }
            std::thread::sleep(TAB_WAIT);
        }
    }

    /// Закрыть свой лист. «Не сохранять» отвечается, только если вопрос появился после просьбы
    /// закрыться и относится к этому листу; остальные вопросы остаются хозяину.
    pub(crate) fn close(self, desktop: &WindowsDesktop) {
        self.close_or_keep(desktop);
    }

    /// То же, но лист, который не закрылся, отдаётся обратно.
    pub(crate) fn close_or_keep(self, desktop: &WindowsDesktop) -> Option<Self> {
        self.close_own(desktop);
        // Лист ещё открыт: закрытие соседа могло бы задать тот же вопрос снова.
        if desktop.observe(self.window).is_ok() {
            return Some(self);
        }
        if !alfred_windows::owner_came() {
            close_passed(desktop, &self.others, &self.passed);
        }
        None
    }

    /// Дождаться, что окно закрылось или программа о чём-то спросила: тяжёлая отвечает не сразу.
    fn wait_for_close(&self, desktop: &WindowsDesktop, earlier: &[WindowRef]) {
        std::thread::sleep(CLOSE_WAIT);
        let until = Instant::now() + SLOW_CLOSE;
        let new = |w: &WindowRef| *w != self.window && !earlier.contains(w);
        while Instant::now() < until
            && !alfred_windows::owner_came()
            && desktop.observe(self.window).is_ok_and(|s| s.visible)
            && !desktop
                .process_windows(self.window.pid)
                .is_ok_and(|all| all.iter().any(new))
            && Self::discard(desktop, self.window).is_empty()
        {
            std::thread::sleep(CLOSE_POLL);
        }
    }

    fn close_own(&self, desktop: &WindowsDesktop) {
        self.tidy(desktop);
        let (window, pid) = (self.window, self.window.pid);
        let called = self.called(&title(desktop, window));
        let name = called.as_ref().unwrap_or(&self.name).as_str();
        let count = |query: &UiQuery| desktop.find(window, query).map_or(0, |e| e.len());
        let naming = UiQuery::new(name, None);
        let named = count(&naming);
        // Не прочитали вкладки — рядом может быть документ хозяина.
        let one_tab = tabs_beside(desktop, window, &title(desktop, window)) == Some(false);
        let Ok(earlier) = desktop.process_windows(pid) else {
            return;
        };
        if alfred_windows::owner_came()
            || !self.ours_to_close(desktop)
            || !Self::discard(desktop, window).is_empty()
            || !desktop.dialogs_of(pid).is_ok_and(|d| d.is_empty())
            || desktop.close(window).is_err()
        {
            return;
        }
        self.wait_for_close(desktop, &earlier);
        let Some(asks) = desktop.foreground().ok().flatten() else {
            return;
        };
        // Вопрос внутри своего окна, его диалог (система отдаёт за него само окно) или отдельное
        // окно той же программы, которое называет лист.
        let about_ours = if asks == window {
            // В окне с вкладками вопрос мог быть о чужой: он обязан назвать лист сам.
            self.called(&title(desktop, window)).is_some() && (one_tab || count(&naming) > named)
        } else {
            // Окно, стоявшее до просьбы, спрашивает о своём: «Без имени» бывает и у хозяина.
            asks.pid == pid
                && !earlier.contains(&asks)
                && desktop.find(asks, &naming).is_ok_and(|e| !e.is_empty())
        };
        // Кнопка ищется прежде всего в самом диалоге: в дереве окна его может не быть.
        let dialog = desktop.front_dialog().ok().flatten().unwrap_or(asks);
        // Пока читали, вперёд мог выйти вопрос другого окна или вернуться хозяин.
        let same = desktop.foreground().ok().flatten() == Some(asks);
        if about_ours && same && dialog.pid == pid && !alfred_windows::owner_came() {
            for place in [dialog, asks] {
                if let [only] = Self::discard(desktop, place).as_slice() {
                    let _ = desktop.invoke(place, only, CLOSE_WAIT);
                    return;
                }
            }
            if let Some(no) = Self::not_saving(desktop, dialog) {
                let _ = desktop.invoke(dialog, &no, CLOSE_WAIT);
            }
        }
    }
}
