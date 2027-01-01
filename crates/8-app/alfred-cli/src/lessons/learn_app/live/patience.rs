//! Урок уступает хозяину и продолжает: он сидит за соседним экраном и трогает мышь.

use std::cell::Cell;
use std::time::{Duration, Instant};

use alfred_desktop::Desktop as _;
use alfred_lessons::may_practise;
use alfred_windows::{OwnerWatch, WindowsDesktop};

use super::print;
use crate::lessons::working::{self, called_off};

/// Столько секунд тишины нужно, чтобы продолжить после первого, второго и следующих возвратов
/// хозяина: без ввода он может и читать, а новый лист заберёт у него фокус.
const BACK_IDLE: [u64; 3] = [30, 60, 120];
/// Столько раз урок уступает и продолжает.
pub(super) const RETURNS: usize = 20;
/// Дольше этого урок с ожиданиями не длится.
const LESSON_MAX: Duration = Duration::from_hours(2);

/// Занят ли экран урока окном во весь экран: игра или видео на соседнем экране не мешают.
pub(super) fn watching(desktop: &WindowsDesktop, main: bool) -> bool {
    crate::lessons::solo::machine().fullscreen
        && desktop
            .foreground()
            .ok()
            .flatten()
            .is_none_or(|w| main || desktop.on_second_screen(w))
}

/// Сколько урок готов уступать. Общее на весь запуск.
pub(super) struct Patience<'a> {
    watch: &'a OwnerWatch,
    /// Сколько возвратов осталось; ноль: первый же ввод кончает урок.
    left: Cell<usize>,
    /// Сколько уже было.
    used: Cell<usize>,
    until: Instant,
}

impl<'a> Patience<'a> {
    pub(super) fn new(watch: &'a OwnerWatch, returns: usize) -> Self {
        Self {
            watch,
            left: Cell::new(returns),
            used: Cell::new(0),
            until: Instant::now() + LESSON_MAX,
        }
    }

    /// Вышел ли срок: новый урок не начинается.
    pub(super) fn over(&self) -> bool {
        Instant::now() > self.until
    }

    /// Дождаться, что хозяин отошёл, и следить заново. Пока ждём, ничего не нажимается.
    pub(super) fn wait(&self, main: bool) -> Result<(), String> {
        let why = working::why_stopped().unwrap_or_else(|| "вернулся хозяин".to_owned());
        let Some(left) = self.left.get().checked_sub(1) else {
            return Err(why);
        };
        self.left.set(left);
        let used = self.used.replace(self.used.get() + 1);
        let back = Duration::from_secs(BACK_IDLE[used.min(BACK_IDLE.len() - 1)]);
        print(&format!("уступаю ({why}); продолжу, когда станет тихо"));
        loop {
            if called_off() {
                return Err(working::why_stopped().unwrap_or(why));
            }
            let m = crate::lessons::solo::machine();
            if Instant::now() > self.until {
                return Err("время урока вышло".to_owned());
            }
            // Заблокированный экран и видео на экране урока когда-нибудь кончатся: ждём.
            let quiet = if main {
                may_practise(m)
            } else {
                m.idle.is_some_and(|i| i >= back)
                    && !m.locked
                    && !watching(&WindowsDesktop::new(), main)
            };
            if quiet {
                self.watch.again();
                print("продолжаю");
                return Ok(());
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}
