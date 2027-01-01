//! Окна программы, которую запустил сам Альфред, когда по имени exe их не узнать.
//!
//! Ярлык часто ведёт на пускатель, а окно рисует другой процесс: `soffice.exe` поднимает
//! `soffice.bin`, обновлятор поднимает саму программу. Своим считается новое окно (до запуска его
//! не было) процесса, который поднял наш пускатель, или процесса из его папки, если запуск ушёл
//! уже работающей программе. Окно, которое таблица узнала как чужую программу, не берётся, и окно,
//! чей заголовок называет другую программу, тоже: его мог открыть хозяин. Один процесс рисует и
//! несколько программ сразу (таблицу и слайды), поэтому окно, у которого есть своё имя, процессу
//! уже не принадлежит.

use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use alfred_domain::{AppId, WindowRef};

/// Дольше запуск не длится: позже новое окно из той же папки открыл уже не он.
const WINDOW: Duration = Duration::from_secs(90);

/// Последний запуск программы из индекса.
#[derive(Debug)]
struct Started {
    app: AppId,
    /// 0: оболочка передала запуск чужому процессу.
    pid: u32,
    /// Путь цели ярлыка, если известен.
    target: Option<String>,
    /// Окна, стоявшие до запуска.
    known: Vec<WindowRef>,
    at: Instant,
}

/// Окно, признанное своим.
#[derive(Debug)]
struct Owned {
    app: AppId,
    window: WindowRef,
    /// Весь процесс поднят нашим запуском: его остальные окна тоже этой программы.
    whole: bool,
}

#[derive(Debug, Default)]
struct State {
    started: Option<Started>,
    owned: Vec<Owned>,
}

/// Чьё это окно: своё имя важнее имени процесса.
fn holder(owned: &[Owned], window: WindowRef) -> Option<&Owned> {
    let own = owned.iter().find(|o| o.window == window);
    own.or_else(|| owned.iter().find(|o| o.whole && o.window.pid == window.pid))
}

/// Чем окно связано с запуском. Спрашивается только о новых окнах: снимок процессов не бесплатен.
pub(crate) trait Kin {
    /// Поднял ли процесс `launched` процесс `pid`, сам или через других.
    fn descends(&self, pid: u32, launched: u32) -> bool;
    /// Лежит ли программа окна в папке цели ярлыка `target`.
    fn beside(&self, window: WindowRef, target: &str) -> bool;
    /// Чужое ли это окно: без заголовка (заставка), другой известной программы или личной.
    fn foreign(&self, window: WindowRef) -> bool;
    /// Называет ли заголовок окна другую программу, а не `app`.
    fn another(&self, window: WindowRef, app: &AppId) -> bool;
}

/// Память о запусках.
#[derive(Debug, Default)]
pub(crate) struct Raised(Mutex<State>);

impl Raised {
    /// Одна на весь Альфред, сколько бы ручек стола ни было: окна на экране тоже одни. Иначе
    /// рисование не находит окно программы, которую только что открыл исполнитель.
    pub(crate) fn shared() -> Arc<Self> {
        static ALL: LazyLock<Arc<Raised>> = LazyLock::new(Arc::default);
        ALL.clone()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Программа запущена; `known` это окна до запуска.
    pub(crate) fn begin(
        &self,
        app: &AppId,
        pid: u32,
        target: Option<String>,
        known: Vec<WindowRef>,
    ) {
        self.lock().started = Some(Started {
            app: app.clone(),
            pid,
            target,
            known,
            at: Instant::now(),
        });
    }

    /// Запомнить окно, узнанное по пускателю: ярлык с диска второй раз не читаем.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn claim(&self, app: &AppId, window: WindowRef) {
        self.lock().owned.push(Owned {
            app: app.clone(),
            window,
            whole: false,
        });
    }

    /// Кому это окно уже отдано, если с него спрашивали.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn claimed(&self, window: WindowRef) -> Option<AppId> {
        let s = self.lock();
        let own = s.owned.iter().find(|o| o.window == window);
        own.map(|o| o.app.clone())
    }

    /// Чьё окно, если его открыл наш запуск.
    pub(crate) fn owner(&self, window: WindowRef, kin: &dyn Kin) -> Option<AppId> {
        let (app, own) =
            holder(&self.lock().owned, window).map(|o| (o.app.clone(), o.window == window))?;
        (own || !kin.another(window, &app)).then_some(app)
    }

    /// Окна программы `app` среди `all`: признанные раньше и новые от последнего запуска.
    pub(crate) fn windows(&self, app: &AppId, all: &[WindowRef], kin: &dyn Kin) -> Vec<WindowRef> {
        let mut s = self.lock();
        // Закрытые окна забываются: номер процесса достаётся потом другой программе.
        s.owned.retain(|o| {
            all.iter()
                .any(|w| *w == o.window || (o.whole && w.pid == o.window.pid))
        });
        let State { started, owned } = &mut *s;
        if let Some(start) = started
            .as_ref()
            .filter(|l| l.app == *app && l.at.elapsed() < WINDOW)
        {
            for w in all.iter().filter(|w| !start.known.contains(w)) {
                let theirs = || kin.foreign(*w) || kin.another(*w, app);
                if owned.iter().any(|o| o.window == *w) || theirs() {
                    continue;
                }
                let whole = start.pid != 0 && kin.descends(w.pid, start.pid);
                if whole || start.target.as_deref().is_some_and(|t| kin.beside(*w, t)) {
                    owned.push(Owned {
                        app: app.clone(),
                        window: *w,
                        whole,
                    });
                }
            }
        }
        all.iter()
            .copied()
            .filter(|w| {
                let theirs = || kin.foreign(*w) || kin.another(*w, app);
                holder(owned, *w).is_some_and(|o| o.app == *app && (o.window == *w || !theirs()))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Процесс 20 поднят запуском 10; 30 работал раньше и лежит в той же папке; 40 чужой.
    struct Case;

    impl Kin for Case {
        fn descends(&self, pid: u32, launched: u32) -> bool {
            (pid, launched) == (20, 10)
        }
        fn beside(&self, window: WindowRef, target: &str) -> bool {
            target == "writer.exe" && matches!(window.pid, 20 | 30)
        }
        fn foreign(&self, window: WindowRef) -> bool {
            window.handle == 99
        }
        /// Окно 77 подписано «Draw».
        fn another(&self, window: WindowRef, app: &AppId) -> bool {
            window.handle == 77 && app.as_str() != "draw"
        }
    }

    const fn win(handle: u64, pid: u32) -> WindowRef {
        WindowRef { handle, pid }
    }

    fn app(name: &str) -> AppId {
        AppId::new(name).unwrap_or_else(|| unreachable!("имя верное"))
    }

    fn writer() -> AppId {
        app("writer")
    }

    /// 23.12: Writer открылся, а окно рисовал `soffice.bin`, и Альфред ждал его 30 секунд.
    #[test]
    fn a_window_of_the_raised_process_is_ours() {
        let r = Raised::default();
        let (old, new, other) = (win(1, 40), win(2, 20), win(3, 40));
        assert_eq!(r.windows(&writer(), &[old], &Case), []);
        r.begin(&writer(), 10, None, vec![old]);
        assert_eq!(
            r.windows(&writer(), &[old, new, other, win(99, 20)], &Case),
            [new]
        );
        // Диалог того же процесса тоже наш, чужие окна нет.
        assert_eq!(r.owner(win(4, 20), &Case), Some(writer()));
        assert_eq!(r.owner(other, &Case), None);
        // Окно закрыто: номер процесса больше ничего не значит.
        assert_eq!(r.windows(&writer(), &[old], &Case), []);
        assert_eq!(r.owner(win(5, 20), &Case), None);
    }

    /// 24.12: Calc поднял процесс, Draw открылся окном того же процесса, и Альфред 15 секунд ждал
    /// окно, которое стояло перед ним: он считал его окном Calc.
    #[test]
    fn a_second_program_in_the_same_process_gets_its_own_window() {
        let r = Raised::default();
        let (calc, draw) = (win(1, 20), win(2, 20));
        r.begin(&app("calc"), 10, None, Vec::new());
        assert_eq!(r.windows(&app("calc"), &[calc], &Case), [calc]);
        r.begin(&app("draw"), 11, Some("writer.exe".into()), vec![calc]);
        assert_eq!(r.windows(&app("draw"), &[draw, calc], &Case), [draw]);
        assert_eq!(r.owner(draw, &Case), Some(app("draw")));
        // «Закрой Calc» чужого окна не закроет.
        assert_eq!(r.windows(&app("calc"), &[draw, calc], &Case), [calc]);
        assert_eq!(r.owner(win(3, 20), &Case), Some(app("calc")));
    }

    /// 24.12: Альфред открыл Writer, а хозяин следом сам открыл Draw из той же папки. Окно, подписанное
    /// другой программой, делом Альфреда не становится и чужого имени не получает.
    #[test]
    fn a_window_titled_as_another_program_is_not_ours() {
        let r = Raised::default();
        let (doc, theirs) = (win(1, 20), win(77, 20));
        r.begin(&writer(), 10, Some("writer.exe".into()), Vec::new());
        assert_eq!(r.windows(&writer(), &[theirs, doc], &Case), [doc]);
        assert_eq!(r.owner(theirs, &Case), None);
        assert_eq!(r.owner(doc, &Case), Some(writer()));
        // А запуску самого Draw оно подходит.
        r.begin(&app("draw"), 0, Some("writer.exe".into()), vec![doc]);
        assert_eq!(r.windows(&app("draw"), &[theirs, doc], &Case), [theirs]);
    }

    /// Программа уже работала: своё только новое окно, не прежние документы хозяина.
    #[test]
    fn a_running_program_gives_only_its_new_window() {
        let r = Raised::default();
        let (doc, new) = (win(1, 30), win(2, 30));
        r.begin(&writer(), 0, Some("writer.exe".into()), vec![doc]);
        assert_eq!(r.windows(&writer(), &[doc, new], &Case), [new]);
        assert_eq!(r.owner(doc, &Case), None);
        // Одна заставка без заголовка окном программы не считается.
        r.begin(&writer(), 10, None, Vec::new());
        assert_eq!(r.windows(&writer(), &[win(99, 20)], &Case), []);
    }
}
