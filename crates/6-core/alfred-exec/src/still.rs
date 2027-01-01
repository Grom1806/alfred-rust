//! Ожидание программы. Срок в `wait N` мозг называет наугад, а окно обычно готово раньше. Ждём,
//! пока после шага оно переменится и замрёт. Пока в нём что-то движется (полоса загрузки), пока
//! перемены нет или окно снять нельзя, ждём весь срок. Кадры остаются на этом компьютере.

use std::time::Duration;

use alfred_desktop::{Desktop, WindowFrame};
use alfred_domain::WindowRef;

use crate::ui_ops::busy;
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Столько окно стоит неподвижно, чтобы считаться готовым; при долгом сроке пятая часть его.
const STILL: Duration = Duration::from_millis(600);
/// Как часто смотреть на окно.
const GLANCE: Duration = Duration::from_millis(200);
/// Между проверками «стоп».
const STEP: Duration = Duration::from_millis(100);

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Подождать `limit`. Ложь: отменено.
    pub fn wait_all(&self, limit: Duration, cancel: &CancelToken) -> bool {
        let until = self.clock.now().saturating_add(limit);
        while !cancel.is_cancelled() {
            let left = until.saturating_sub(self.clock.now());
            if left.is_zero() {
                return true;
            }
            self.clock.sleep(STEP.min(left));
        }
        false
    }

    /// Ждать, пока окно дела переменится и замрёт, не дольше `limit`. `showed`: последний шаг уже
    /// показал своё действие. Истина: окно готово раньше срока.
    pub fn wait_still(&self, limit: Duration, showed: bool, cancel: &CancelToken) -> bool {
        let began = self.clock.now();
        let need = STILL.max(limit / 5);
        let mut changed = showed;
        let mut last = self.glance();
        let mut since = began;
        loop {
            let left = limit.saturating_sub(self.clock.now().saturating_sub(began));
            if !self.wait_all(GLANCE.min(left), cancel) {
                return false;
            }
            let now = self.clock.now();
            if now.saturating_sub(began) >= limit {
                return false;
            }
            // Окно шага закрылось, а нового нет: впереди чужое, и его покой ничего не значит.
            let ours = self.raise_left();
            let seen = self.glance();
            let same = ours
                && matches!((&last, &seen), (Some((a, before)), Some((b, after)))
                    if a == b && after.is_still(before));
            if same {
                changed = changed || self.press_showed();
                if changed && now.saturating_sub(since) >= need {
                    return true;
                }
            } else {
                changed = true;
                since = now;
                last = seen;
            }
        }
    }

    /// Кадр окна дела. `None`: впереди чужое, окно личное или занято, глаз нет.
    pub(crate) fn glance(&self) -> Option<(WindowRef, WindowFrame)> {
        let eyes = self.eyes.as_ref()?;
        let window = self.settle()?;
        let ready = self.picture_allowed(window) && !busy(&self.desktop, window);
        Some((window, ready.then(|| eyes.frame(window))??))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use alfred_desktop::{FakeDesktop, UiRect, WindowEyes};
    use alfred_domain::{ActionId, ActionKind, ActionOutcome, ActionRequest, AppId};
    use alfred_domain::{Channel, Origin, Target, TurnId};

    use super::*;
    use crate::{ExecConfig, ManualClock, MemoryIntentLog};

    /// Окно 100x10, в котором закрашены клетки `paint(номер взгляда)`.
    struct Film {
        paint: fn(usize) -> std::ops::Range<usize>,
        glances: AtomicUsize,
        /// После третьего взгляда этот стол открывает позади окно той же программы, что и это.
        behind: Option<(&'static FakeDesktop, WindowRef)>,
    }

    impl WindowEyes for Film {
        fn frame(&self, _: WindowRef) -> Option<WindowFrame> {
            let n = self.glances.fetch_add(1, Ordering::Relaxed);
            if let Some((desk, question)) = self.behind.filter(|_| n == 3) {
                let main = desk.add_sibling(question, app("dxdiag"));
                desk.set_title(main, "Сведения").set_exe(main, "dxdiag.exe");
            }
            let mut bgrx = vec![255; 100 * 10 * 4];
            bgrx[(self.paint)(n)].fill(0);
            Some(WindowFrame {
                rect: UiRect {
                    left: 0,
                    top: 0,
                    right: 100,
                    bottom: 10,
                },
                width: 100,
                bgrx,
            })
        }
    }

    fn app(name: &str) -> AppId {
        AppId::new(name).unwrap_or_else(|| unreachable!())
    }

    /// Сколько ждали `wait 5`, мс.
    fn waited(title: &str, showed: bool, paint: fn(usize) -> std::ops::Range<usize>) -> u128 {
        let desk = FakeDesktop::new();
        let win = desk.add_window(app("notepad"));
        desk.set_foreground(win);
        desk.set_title(win, title).set_exe(win, "notepad.exe");
        let log = MemoryIntentLog::new();
        let ex = Executor::new(desk, ManualClock::new(), log, ExecConfig::default());
        let ex = ex.with_eyes(Arc::new(Film {
            paint,
            glances: AtomicUsize::new(0),
            behind: None,
        }));
        let limit = Duration::from_secs(5);
        let early = ex.wait_still(limit, showed, &CancelToken::new());
        let took = ex.clock.now();
        assert_eq!(early, took < limit);
        took.as_millis()
    }

    #[test]
    fn a_wait_ends_when_the_window_has_changed_and_stands_still() {
        // Вкладка уже выбрана, окно стоит.
        assert_eq!(waited("Лист", true, |_| 0..0), 1000);
        // Окно переменилось через полсекунды и замерло; мигает только курсор.
        let opens = |n: usize| if n < 3 { 0..0 } else { 0..80 + 4 * (n % 2) };
        assert_eq!(waited("Лист", false, opens), 1600);
        // Полоса загрузки движется, перемены нет, окно личное: весь срок.
        assert_eq!(waited("Лист", true, |n| 0..40 * (n % 9)), 5000);
        assert_eq!(waited("Лист", false, |_| 0..0), 5000);
        assert_eq!(waited("Входящие - Почта", true, |_| 0..0), 5000);
    }

    /// 24.12, dxdiag на ПК: «Да» закрыло вопрос, вперёд вышла чужая программа, а своё окно
    /// открылось за ней. Ждём его, а не покоя чужого.
    #[test]
    fn a_wait_is_for_the_program_of_the_last_step() {
        // Окно пришло позади; не пришло совсем; программа закончилась.
        for (comes, alive, took) in [
            (true, true, 1800),
            (false, true, 5000),
            (false, false, 1000),
        ] {
            let desk: &'static FakeDesktop = Box::leak(Box::default());
            let (paint, question) = (
                desk.add_window(app("paint")),
                desk.add_window(app("dxdiag")),
            );
            desk.set_title(paint, "Рисунок")
                .set_exe(paint, "mspaint.exe");
            desk.set_foreground(question);
            if alive {
                desk.keep_launch_alive();
            }
            let log = MemoryIntentLog::new();
            let ex = Executor::new(desk, ManualClock::new(), log, ExecConfig::default());
            let ex = ex.with_eyes(Arc::new(Film {
                paint: |_| 0..0,
                glances: AtomicUsize::new(0),
                behind: comes.then_some((desk, question)),
            }));
            ex.turn_events(true);
            let press = ActionRequest {
                id: ActionId::new(1),
                turn: TurnId::new(1),
                kind: ActionKind::Press {
                    app: None,
                    target: Target::new("Да"),
                },
                origin: Origin::Owner {
                    channel: Channel::Text,
                },
            };
            assert!(desk.close(question).is_ok());
            desk.set_foreground(paint);
            ex.aim_after(&press, &ActionOutcome::Unknown, desk.owner_hand());
            ex.wait_still(Duration::from_secs(5), true, &CancelToken::new());
            assert_eq!(ex.clock.now().as_millis(), took);
            let front = desk.foreground().ok().flatten();
            assert_eq!(front != Some(paint), comes);
            assert_eq!(ex.aimed().ok(), front);
        }
    }
}
