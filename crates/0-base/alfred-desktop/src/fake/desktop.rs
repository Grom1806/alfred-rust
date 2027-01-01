//! Поддельный рабочий стол: окна, запуск, закрытие по сценарию.

use super::{AppId, Arc, DesktopError, HashMap, Mutex, MutexGuard, PoisonError, WindowRef};

mod ops;
mod setup;

/// Что произойдёт при запуске программы на поддельном столе.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchScript {
    /// Окно нужной программы появится после `polls` опросов `find_app`/`windows_of`.
    OpensWindowAfter {
        /// Сколько опросов окна ещё нет (0 — сразу).
        polls: u32,
    },
    /// Вместо нужной программы откроется окно другой.
    OpensOther {
        /// Какая программа откроется на самом деле.
        app: AppId,
    },
    /// Процесс создан, но окно так и не появится.
    NothingAppears,
    /// Первый запуск пропал, окно приходит после второго.
    OpensSecondTime,
    /// Запуск отказывает с этой ошибкой.
    Fails(DesktopError),
}

/// Как программа отвечает на просьбу закрыть окно.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CloseScript {
    /// Окно закрывается сразу.
    #[default]
    Closes,
    /// Окно прячется, программа остаётся в трее.
    ToTray,
    /// Окно прячется, а программа спрашивает «Сохранить изменения?» отдельным окном.
    HidesAndAsks,
    /// Программа занята закрытием: окно не отвечает и уходит после стольких взглядов на него.
    ClosesAfter(u32),
    /// Окно остаётся, рядом появляется диалог «Сохранить изменения?».
    AsksToSave,
    /// Просьба доставлена, но ничего не происходит (программа занята или игнорирует).
    Ignores,
    /// Программа от администратора: обычную просьбу система не пускает, помощника нет.
    Admin,
    /// Такая же, помощник поставлен, и ему окно отвечает.
    AdminHelped,
    /// Помощник поставлен, но программа зависла: уходит, только когда помощник её остановит.
    AdminHung,
}

/// Как скрытая программа (трей) отвечает на закрытие.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundScript {
    /// Уходит от мягкой просьбы.
    ClosesGracefully,
    /// Мягкую просьбу игнорирует: уходит только после завершения процесса.
    NeedsTerminate,
    /// Спрашивает «Сохранить изменения?» и ждёт ответа.
    AsksToSave,
    /// Не уходит совсем (повышенные права): трогать нельзя.
    Untouchable,
}

#[derive(Debug)]
pub(super) struct Window {
    handle: u64,
    pid: u32,
    app: AppId,
    minimized: bool,
    maximized: bool,
    second: bool,
    /// Левый край на своём экране.
    left: i32,
}

#[derive(Debug)]
pub(super) struct Pending {
    pid: u32,
    app: AppId,
    polls_left: u32,
}

/// Слежение за рукой хозяина.
#[derive(Debug)]
enum Hand {
    Seen(crate::OwnerHand),
    /// Не поднялось.
    Hidden,
}

impl Default for Hand {
    fn default() -> Self {
        Self::Seen(crate::OwnerHand::default())
    }
}

/// Кто решает, какое окно впереди.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Order {
    /// Только тест.
    #[default]
    Still,
    /// Сами окна, как на настоящем столе (см. [`FakeDesktop::live`]).
    Live,
}

#[derive(Debug, Default)]
pub(super) struct State {
    scripts: HashMap<AppId, LaunchScript>,
    windows: Vec<Window>,
    pending: Vec<Pending>,
    launches: HashMap<AppId, u32>,
    launch_alive: bool,
    /// Процесс, которому запуск передал просьбу.
    passed: Vec<u32>,
    /// Столько раз клавиатура сработает у хозяина, пока программа открывается.
    keys_at_launch: u32,
    close_scripts: HashMap<AppId, CloseScript>,
    /// Спрятанные в трей окна: живы, но их не видно.
    tray: Vec<Window>,
    /// Окна, которые закрываются: сколько взглядов ещё простоят.
    leaving: HashMap<u64, u32>,
    /// Сколько просьб закрыть доставлено по программам.
    closes: HashMap<AppId, u32>,
    /// Скрытые программы (процесс есть, видимых окон нет).
    background: HashMap<AppId, BackgroundScript>,
    /// Через столько взглядов на процессы скрытая программа уйдёт сама.
    background_leaving: HashMap<AppId, u32>,
    /// Сколько мягких просьб ушло скрытым программам.
    background_asks: u32,
    /// Сколько процессов завершено силой.
    terminations: u32,
    /// Диалоги: (дескриптор, процесс).
    dialogs: Vec<(u64, u32)>,
    /// Сколько команд окнам (свернуть, развернуть, вперёд) принято всего.
    commands: u32,
    foreground: Option<u64>,
    /// Напечатанное `type_text` по порядку.
    typed: Vec<Box<str>>,
    /// Отказ `type_text` (для сценариев сбоя).
    type_fails: bool,
    /// Отзывчивость окон по дескриптору (нет записи — отвечает сразу).
    responsive: HashMap<u64, crate::Responsiveness>,
    /// Заголовки окон по дескриптору.
    titles: HashMap<u64, Box<str>>,
    exes: HashMap<u64, Box<str>>,
    /// Окна программ, которых нет в «Пуске».
    strangers: Vec<u64>,
    classes: HashMap<u64, Box<str>>,
    /// Окна во весь экран без рамки.
    full: Vec<u64>,
    /// Окна, которые стоят сами по себе, хотя построены как диалог.
    alone: Vec<u64>,
    /// Система «не пускает» окно вперёд (защита от кражи фокуса).
    refuse_focus: bool,
    /// Сколько ближайших команд окну пропадёт.
    deaf: usize,
    hand: Hand,
    /// Заголовок и файл, с которыми окно программы появляется.
    looks: HashMap<AppId, (Box<str>, Box<str>)>,
    order: Order,
    /// Какое окно было впереди при каждом наборе из `typed`.
    typed_into: Vec<Option<u64>>,
    next_id: u32,
}

impl State {
    fn next(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }

    /// Один опрос: продвигает ожидающие запуски, созревшие превращает в окна.
    fn tick(&mut self) {
        let mut ripe = Vec::new();
        self.pending.retain_mut(|p| {
            if p.polls_left == 0 {
                ripe.push((p.pid, p.app.clone()));
                false
            } else {
                p.polls_left -= 1;
                true
            }
        });
        for (pid, app) in ripe {
            let handle = u64::from(self.next());
            if let Some((title, exe)) = self.looks.get(&app).cloned() {
                self.titles.insert(handle, title);
                self.exes.insert(handle, exe);
            }
            if self.order == Order::Live {
                self.foreground = Some(handle);
            }
            self.windows.push(Window {
                handle,
                pid,
                app,
                minimized: false,
                maximized: false,
                second: false,
                left: 100,
            });
        }
    }

    /// Окно впереди ушло: на живом столе вперёд выходит то, что лежало под ним.
    fn step_back(&mut self, gone: u64) {
        if self.foreground == Some(gone) {
            let below = self.windows.iter().rfind(|w| !w.minimized);
            self.foreground = below
                .filter(|_| self.order == Order::Live)
                .map(|w| w.handle);
        }
    }

    /// На живом столе окно, вышедшее вперёд, ложится поверх остальных.
    fn raise(&mut self, handle: u64) {
        self.foreground = Some(handle);
        if self.order == Order::Live
            && let Some(at) = self.windows.iter().position(|w| w.handle == handle)
        {
            let window = self.windows.remove(at);
            self.windows.push(window);
        }
    }

    fn refs(&self, keep: impl Fn(&Window) -> bool) -> Vec<WindowRef> {
        self.windows
            .iter()
            .filter(|w| keep(w))
            .map(|w| WindowRef {
                handle: w.handle,
                pid: w.pid,
            })
            .collect()
    }
}

/// Поддельный стол. Потокобезопасен; отравленный мьютекс не роняет тест, а продолжает работу. Копия
/// это тот же самый стол: руки внутри окон смотрят на него вместе с исполнителем.
#[derive(Debug, Default, Clone)]
pub struct FakeDesktop {
    state: Arc<Mutex<State>>,
}

impl FakeDesktop {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
