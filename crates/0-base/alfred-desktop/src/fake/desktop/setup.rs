//! Настройка поддельного стола и то, что тест потом у него спрашивает.

use super::{BackgroundScript, CloseScript, FakeDesktop, Hand, LaunchScript, Window};
use crate::WindowRef;
use alfred_domain::AppId;

impl FakeDesktop {
    /// Пустой стол без программ.
    pub fn new() -> Self {
        Self::default()
    }

    /// Установить программу с поведением запуска.
    pub fn install(&self, app: AppId, script: LaunchScript) -> &Self {
        self.lock().scripts.insert(app, script);
        self
    }

    /// С каким заголовком и из какого файла появляется окно программы, когда её запустят.
    pub fn dress(&self, app: AppId, title: &str, exe: &str) -> &Self {
        let look = (title.into(), exe.into());
        self.lock().looks.insert(app, look);
        self
    }

    /// Стол ведёт себя как настоящий: запущенная программа выходит вперёд, а закрытое и свёрнутое
    /// окно уступает место тому, что лежало под ним. Без этого вперёд никто не выходит сам.
    pub fn live(&self) -> &Self {
        self.lock().order = super::Order::Live;
        self
    }

    /// Положить на стол уже открытое окно программы.
    pub fn add_window(&self, app: AppId) -> WindowRef {
        let mut s = self.lock();
        let pid = s.next();
        let handle = u64::from(s.next());
        s.windows.push(Window {
            handle,
            pid,
            app,
            minimized: false,
            maximized: false,
            second: false,
            left: 100,
        });
        WindowRef { handle, pid }
    }

    /// Ещё одно окно того же процесса: второй документ или окно, которое открыл шаг.
    pub fn add_sibling(&self, of: WindowRef, app: AppId) -> WindowRef {
        let mut s = self.lock();
        let handle = u64::from(s.next());
        s.windows.push(Window {
            handle,
            pid: of.pid,
            app,
            minimized: false,
            maximized: false,
            second: false,
            left: 100,
        });
        WindowRef {
            handle,
            pid: of.pid,
        }
    }

    /// Как программа отвечает на просьбу закрыть окно (по умолчанию — закрывается).
    pub fn set_close_script(&self, app: AppId, script: CloseScript) -> &Self {
        self.lock().close_scripts.insert(app, script);
        self
    }

    /// Положить на стол скрытую программу: процесс работает, видимых окон нет.
    pub fn add_background(&self, app: AppId, script: BackgroundScript) -> &Self {
        self.lock().background.insert(app, script);
        self
    }

    /// Скрытая программа как раз закрывается: через `looks` взглядов на процессы её не будет.
    pub fn leave_after(&self, app: AppId, looks: u32) -> &Self {
        self.lock().background_leaving.insert(app, looks);
        self
    }

    /// Работает ли ещё скрытая программа.
    pub fn is_background(&self, app: &AppId) -> bool {
        self.lock().background.contains_key(app)
    }

    /// Сколько мягких просьб ушло скрытым программам.
    pub fn background_asks(&self) -> u32 {
        self.lock().background_asks
    }

    /// Сколько процессов завершено силой.
    pub fn terminations(&self) -> u32 {
        self.lock().terminations
    }

    /// Положить на стол уже открытый диалог процесса окна (стоял до всякого закрытия).
    pub fn add_dialog(&self, window: WindowRef) {
        let mut s = self.lock();
        let handle = u64::from(s.next());
        s.dialogs.push((handle, window.pid));
    }

    /// Запретить выводить окна вперёд (система отказывает, окно не получает фокус).
    pub fn refuse_focus(&self) -> &Self {
        self.lock().refuse_focus = true;
        self
    }

    /// Первые `times` команд окнам пропадут, хоть и приняты: программа ещё открывается.
    pub fn lose_commands(&self, times: usize) -> &Self {
        self.lock().deaf = times;
        self
    }

    /// Сделать окно передним без команды (как будто хозяин сам перешёл в него).
    pub fn set_foreground(&self, window: WindowRef) {
        self.lock().foreground = Some(window.handle);
    }

    /// Слежение за рукой хозяина не работает.
    pub fn hide_hand(&self) {
        self.lock().hand = Hand::Hidden;
    }

    /// Хозяин нажал клавиши (`keys` событий) и кнопки мыши.
    pub fn owner_touches(&self, keys: u32, clicks: u32) {
        if let Hand::Seen(hand) = &mut self.lock().hand {
            hand.keys += keys;
            hand.clicks += clicks;
        }
    }

    /// Задать заголовок окна: его отдаёт `window_title`.
    pub fn set_title(&self, window: WindowRef, title: &str) -> &Self {
        self.lock().titles.insert(window.handle, title.into());
        self
    }

    /// Задать класс окна: его отдаёт `window_class`.
    pub fn set_class(&self, window: WindowRef, class: &str) -> &Self {
        self.lock().classes.insert(window.handle, class.into());
        self
    }

    /// Задать имя исполняемого файла окна: его отдаёт `window_exe`.
    pub fn set_exe(&self, window: WindowRef, exe: &str) -> &Self {
        self.lock().exes.insert(window.handle, exe.into());
        self
    }

    /// Программы окна нет ни в каталоге, ни в «Пуске».
    pub fn set_stranger(&self, window: WindowRef) -> &Self {
        self.lock().strangers.push(window.handle);
        self
    }

    /// Программа, чьё главное окно само построено как диалог.
    pub fn stand_alone(&self, window: WindowRef) -> &Self {
        self.set_class(window, crate::DIALOG);
        self.lock().alone.push(window.handle);
        self
    }

    /// Окно закрывает весь экран: игра, видео, показ слайдов.
    pub fn fill_screen(&self, window: WindowRef) -> &Self {
        self.lock().full.push(window.handle);
        self
    }

    /// Запущенный процесс жив, хотя окна ещё нет.
    pub fn keep_launch_alive(&self) -> &Self {
        self.lock().launch_alive = true;
        self
    }

    /// Программа держит один процесс на все окна: запуск передаёт просьбу процессу этого окна.
    pub fn pass_launches_to(&self, window: WindowRef) -> &Self {
        self.lock().passed.push(window.pid);
        self
    }

    /// Окно это вопрос своей программы: диалог с заголовком.
    pub fn make_question(&self, window: WindowRef) -> &Self {
        self.lock().dialogs.push((window.handle, window.pid));
        self.set_class(window, crate::DIALOG)
            .set_title(window, "Вопрос")
    }

    /// Хозяин печатает, пока программа открывается: `keys` событий на каждый запуск.
    pub fn type_at_launch(&self, keys: u32) -> &Self {
        self.lock().keys_at_launch = keys;
        self
    }

    /// Задать, как окно отвечает на проверку отзывчивости (медленно или зависло).
    pub fn set_responsiveness(&self, window: WindowRef, latency_ms: u64, hung: bool) -> &Self {
        self.lock()
            .responsive
            .insert(window.handle, crate::Responsiveness { latency_ms, hung });
        self
    }

    /// Заставить `type_text` отказывать.
    pub fn fail_typing(&self) -> &Self {
        self.lock().type_fails = true;
        self
    }

    /// Всё, что напечатали через `type_text`, по порядку.
    pub fn typed(&self) -> Vec<Box<str>> {
        self.lock().typed.clone()
    }

    /// Набранное после первых `from` раз и окно, которое тогда было впереди (его дескриптор).
    pub fn typed_after(&self, from: usize) -> Vec<(Option<u64>, Box<str>)> {
        let s = self.lock();
        let all = s.typed_into.iter().copied().zip(s.typed.iter().cloned());
        all.skip(from).collect()
    }

    /// Сколько просьб закрыть доставлено программе.
    pub fn closes(&self, app: &AppId) -> u32 {
        self.lock().closes.get(app).copied().unwrap_or(0)
    }

    /// Сколько просьб закрыть доставлено всего.
    pub fn total_closes(&self) -> u32 {
        self.lock().closes.values().sum()
    }

    /// Сколько команд окнам принято всего (свернуть, развернуть, вперёд).
    pub fn total_commands(&self) -> u32 {
        self.lock().commands
    }

    /// Сколько окон у программы сейчас.
    pub fn window_count(&self, app: &AppId) -> usize {
        self.lock().windows.iter().filter(|w| &w.app == app).count()
    }

    /// Свернуть окно (для проверки наблюдения).
    pub fn minimize(&self, window: WindowRef) {
        if let Some(w) = self
            .lock()
            .windows
            .iter_mut()
            .find(|w| w.handle == window.handle)
        {
            w.minimized = true;
        }
    }

    /// Сколько раз запускали программу.
    pub fn launches(&self, app: &AppId) -> u32 {
        self.lock().launches.get(app).copied().unwrap_or(0)
    }

    /// Сколько запусков было всего.
    pub fn total_launches(&self) -> u32 {
        self.lock().launches.values().sum()
    }
}
