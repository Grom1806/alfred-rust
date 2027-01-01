//! Чтение окна впереди, пока хозяин ещё говорит: к концу фразы элементы большого окна уже есть.
//!
//! Чтение только местное: наружу отсюда ничего не уходит, результат лежит в памяти до сборки
//! экрана. Готовое чтение годится лишь тому же окну с тем же заголовком и недолго; окно, которое
//! читается быстро, при сборке всё равно читается заново, свежим.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use alfred_desktop::Desktop;
use alfred_domain::{AppId, WindowRef};

use super::seen::{self, Seen};
use super::{LOOK_WAIT, hidden_from_brain};
use crate::{Clock, Executor, IntentLog};

/// Старше этого (от начала чтения) заготовка не берётся: столько же живёт снимок окна в руках.
const TTL: Duration = Duration::from_millis(1500);
/// Окно, прочитанное быстрее, дешевле прочитать заново, чем верить старой заготовке.
const QUICK: Duration = Duration::from_millis(150);
/// Начатая не раньше этого заготовка и быстрого окна ещё свежая.
const FRESH: Duration = Duration::from_millis(300);
/// Не чаще этого перечитывается медленное окно, пока хозяин говорит.
const REFRESH: Duration = Duration::from_millis(700);
/// А быстрое ещё реже: его заготовка всё равно не нужна.
const REFRESH_QUICK: Duration = Duration::from_secs(5);

/// Ответ потока чтения: окно (`None`: прочитать не вышло) и сколько это заняло.
type Answer = (Option<Seen>, Duration);

#[derive(Debug)]
enum State {
    Reading(Receiver<Answer>),
    Ready(Answer),
    /// Поток не поднялся или умер.
    Lost,
}

#[derive(Debug)]
struct Slot {
    window: WindowRef,
    title: String,
    started: Instant,
    /// Во время чтения впереди побывало другое окно или вкладка: прочитано могло быть чужое.
    spoiled: bool,
    state: State,
}

impl Slot {
    /// Забрать ответ, если поток уже закончил.
    fn poll(&mut self) {
        if let State::Reading(rx) = &self.state {
            match rx.try_recv() {
                Ok(answer) => self.state = State::Ready(answer),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.state = State::Lost,
            }
        }
    }

    /// Прочитано не впустую, и верить этому дешевле, чем прочитать заново.
    fn good(&self) -> bool {
        matches!(&self.state, State::Ready((Some(seen), took))
            if !seen.all.is_empty() && (*took >= QUICK || self.started.elapsed() < FRESH))
    }
}

/// Заготовка чтения: одна, для окна впереди.
#[derive(Debug, Default)]
pub(crate) struct Ahead(Mutex<Option<Slot>>);

impl Ahead {
    fn lock(&self) -> MutexGuard<'_, Option<Slot>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Пора ли читать окно `window`. Пока идёт прошлое чтение, второе не начинается, даже для
    /// другого окна: зависшая программа не должна копить потоки. `soon`: экран понадобится вот-вот, и
    /// быстрое окно тоже стоит прочитать.
    fn due(&self, window: WindowRef, title: &str, soon: bool) -> bool {
        let mut slot = self.lock();
        let Some(s) = slot.as_mut() else { return true };
        s.poll();
        let same = s.window == window && s.title == title;
        s.spoiled |= !same;
        let pause = match &s.state {
            State::Reading(_) => return false,
            State::Ready((_, took)) if *took < QUICK && soon => QUICK,
            State::Ready((_, took)) if *took < QUICK => REFRESH_QUICK,
            State::Ready(_) | State::Lost => REFRESH,
        };
        s.spoiled || s.started.elapsed() >= pause
    }

    /// Начать чтение в своём потоке.
    fn begin(
        &self,
        window: WindowRef,
        title: String,
        read: impl FnOnce() -> Option<Seen> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        let started = Instant::now();
        let spawned = std::thread::Builder::new()
            .name("alfred-ahead".into())
            .spawn(move || {
                let got = read();
                let _ = tx.send((got, started.elapsed()));
            });
        *self.lock() = Some(Slot {
            window,
            title,
            started,
            spoiled: false,
            state: if spawned.is_ok() {
                State::Reading(rx)
            } else {
                State::Lost
            },
        });
    }

    /// Окно только что прочли по другому делу, начав в `started`: следующему экрану читать его
    /// второй раз незачем. Начатое чтение остаётся: иначе у зависшей программы копились бы потоки.
    pub(super) fn keep(&self, window: WindowRef, title: &str, seen: Seen, started: Instant) {
        let mut slot = self.lock();
        if slot
            .as_ref()
            .is_some_and(|s| matches!(s.state, State::Reading(_)))
        {
            return;
        }
        *slot = Some(Slot {
            window,
            title: title.to_owned(),
            started,
            spoiled: false,
            state: State::Ready((Some(seen), started.elapsed())),
        });
    }

    /// Заготовка этого окна, вынутая наружу; идущее чтение дожидается не дольше `wait`.
    fn settled(&self, window: WindowRef, title: &str, wait: Duration) -> Option<Slot> {
        let mut slot = self.lock().take()?;
        if slot.spoiled
            || slot.window != window
            || slot.title != title
            || slot.started.elapsed() > TTL
        {
            return None;
        }
        if let State::Reading(rx) = &slot.state {
            match rx.recv_timeout(wait) {
                Ok(answer) => slot.state = State::Ready(answer),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => slot.state = State::Lost,
            }
        }
        Some(slot)
    }

    /// Элементы окна из заготовки; идущее чтение дожидается не дольше `wait`. `None`: заготовки
    /// для этого окна нет, она стара или окно быстрое, читать надо самим.
    ///
    /// `Some` с пустым списком: чтение ещё идёт, а срок вышел (как и без заготовки).
    pub(super) fn take(&self, window: WindowRef, title: &str, wait: Duration) -> Option<Seen> {
        let mut slot = self.settled(window, title, wait)?;
        let good = slot.good();
        match &mut slot.state {
            State::Ready((seen, _)) if good => seen.take(),
            State::Reading(_) => Some(Seen::default()),
            State::Ready(_) | State::Lost => None,
        }
    }

    /// То же, но заготовка остаётся: о странице спрашивают дважды подряд, PDF ли она и что в ней.
    pub(super) fn copy(&self, window: WindowRef, title: &str, wait: Duration) -> Option<Seen> {
        let slot = self.settled(window, title, wait)?;
        let got = match &slot.state {
            State::Ready((seen, _)) if slot.good() => seen.clone(),
            State::Reading(_) => Some(Seen::default()),
            State::Ready(_) | State::Lost => None,
        };
        *self.lock() = Some(slot);
        got
    }

    /// Окно могло измениться от нашего действия: заготовка не годится.
    pub(crate) fn forget(&self) {
        *self.lock() = None;
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Хозяин ещё говорит: начать читать окно впереди. Возвращается сразу. Личные окна и
    /// программы, скрытые от мозга, не читаются. `soon`: он замолчал, и экран понадобится мозгу вот-вот.
    pub fn read_ahead(&self, soon: bool) {
        let Some(hands) = self.hands.clone() else {
            return;
        };
        let Some(window) = self.desktop.foreground().ok().flatten() else {
            return;
        };
        let title = self.desktop.window_title(window).ok().flatten();
        if !(self.ahead).due(window, title.as_deref().unwrap_or_default(), soon) {
            return;
        }
        let Some(title) = title.filter(|t| !alfred_app_maps::surely_private(t)) else {
            return;
        };
        let app = self.desktop.observe(window).ok().map(|s| s.app);
        if hidden_from_brain(app.as_ref().map(AppId::as_str)) {
            return;
        }
        if let (Some(d), Some(app)) = (&self.draw, &app) {
            d.warm_for(app);
        }
        let browser = self.browser_in(window);
        self.ahead.begin(window, title.into(), move || {
            seen::read(&hands, window, LOOK_WAIT, browser).ok()
        });
    }
}

#[cfg(test)]
mod tests {
    use alfred_desktop::{UiElement, UiRole};

    use super::*;

    const LONG: Duration = Duration::from_secs(10);

    fn win(n: u64) -> WindowRef {
        WindowRef { handle: n, pid: 1 }
    }

    fn one() -> Seen {
        vec![UiElement::new(Box::from([1]), "Пуск", UiRole::Button, true)].into()
    }

    /// Заготовка окна 1, которое читается `ms`.
    fn slow(ms: u64) -> Ahead {
        let a = Ahead::default();
        a.begin(win(1), "т".into(), move || {
            std::thread::sleep(Duration::from_millis(ms));
            Some(one())
        });
        a
    }

    #[test]
    fn a_slow_window_read_during_speech_is_only_waited_for_the_rest() {
        let a = slow(400);
        assert!(
            !a.due(win(1), "т", false),
            "второе чтение рядом не начинается"
        );
        std::thread::sleep(Duration::from_millis(300));
        let t = Instant::now();
        assert_eq!(a.take(win(1), "т", LONG).map(|v| v.all.len()), Some(1));
        assert!(
            t.elapsed() < Duration::from_millis(300),
            "{:?}",
            t.elapsed()
        );
        // Берётся один раз.
        assert!(a.take(win(1), "т", LONG).is_none());
    }

    #[test]
    fn another_window_title_age_or_our_action_drop_the_reading() {
        assert!(slow(200).take(win(2), "т", LONG).is_none());
        assert!(slow(200).take(win(1), "другой", LONG).is_none());
        // Пока читалось, хозяин заглянул в другое окно и вернулся.
        let a = slow(200);
        assert!(!a.due(win(2), "банк", true), "второй поток не копится");
        assert!(a.take(win(1), "т", LONG).is_none());
        let a = slow(200);
        a.forget();
        assert!(a.take(win(1), "т", LONG).is_none());
        let a = slow(200);
        std::thread::sleep(TTL + Duration::from_millis(50));
        assert!(a.take(win(1), "т", LONG).is_none());
    }

    #[test]
    fn a_quick_window_is_read_again_and_a_hung_one_keeps_the_limit() {
        let a = slow(0);
        std::thread::sleep(FRESH + Duration::from_millis(50));
        assert!(!a.due(win(1), "т", false), "хозяин ещё говорит");
        assert!(a.due(win(1), "т", true), "а теперь замолчал");
        assert!(a.take(win(1), "т", LONG).is_none());
        let got = slow(2000).take(win(1), "т", Duration::from_millis(50));
        assert_eq!(got.map(|v| v.all.len()), Some(0));
    }
}
