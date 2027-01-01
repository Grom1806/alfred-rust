//! Учёба без хозяина и без команд: пока его нет за компьютером, Альфред сам берёт программу,
//! которую уже видел у хозяина (карта, хотя бы мимоходом), открывает её на чистом листе, пробует способы и запоминает рабочие.
//!
//! Хозяин видит, как открывается и закрывается окно программы, поэтому условия строгие
//! ([`may_practise`]): десять минут без ввода, питание от сети, нет игры и видео. Уроки только в
//! программах, которые не открыты, по одной за раз и не больше нескольких в сутки. Любой ввод
//! хозяина, речь или дело останавливают урок. Пока включается только `ALFRED_PRACTICE=1`.

use std::cell::Cell;
use std::path::PathBuf;
use std::time::Duration;

use alfred_lessons::{Book, Diary, Machine, SOLO_IDLE, SoloEnd, may_continue, may_practise};
use alfred_turn::{MASTERY_FILE, MapStore};

use crate::lessons::learn::{Rest, SoloStep, unix_now};
use crate::lessons::practice::LessonPlan;
use crate::mind::config::Backend;

/// Дневник уроков рядом с картами.
const DIARY_FILE: &str = "practice.jsonl";

/// Самостоятельные уроки.
pub(crate) struct Solo {
    order: Vec<Backend>,
    dir: PathBuf,
}

pub(super) fn machine() -> Machine {
    let m = alfred_windows::machine_state();
    Machine {
        idle: m.idle_secs.map(Duration::from_secs),
        on_ac: m.on_ac,
        fullscreen: m.fullscreen,
        watching: alfred_windows::display_required(),
        locked: alfred_windows::screen_locked(),
    }
}

impl Solo {
    /// `None`: уроки выключены.
    pub(crate) fn from_env(order: Vec<Backend>, dir: PathBuf) -> Option<Self> {
        // До ревизии безопасности и живой проверки включается только явно.
        let on = std::env::var_os("ALFRED_PRACTICE").is_some_and(|v| v == "1");
        on.then_some(Self { order, dir })
    }

    /// Урок одной программы, если пора. `called`: Альфреда позвали.
    pub(crate) fn step(&self, called: &dyn Fn() -> bool) -> Rest {
        if MapStore::new(&self.dir).study_off() {
            return Rest::For(SOLO_IDLE);
        }
        let m = machine();
        let busy = || crate::lessons::working::working();
        if !may_practise(m) || busy() {
            // Хозяин за компьютером: заглянуть, когда он мог бы успеть отойти.
            let idle = m.idle.unwrap_or_default();
            return Rest::For(SOLO_IDLE.saturating_sub(idle).max(Duration::from_mins(1)));
        }
        self.lessons(&|| called() || busy())
    }

    /// Уроки подряд, пока есть чему учиться и хозяина нет.
    fn lessons(&self, called: &dyn Fn() -> bool) -> Rest {
        let Some(_alone) = MapStore::new(&self.dir).lock_study() else {
            return Rest::For(SOLO_IDLE);
        };
        // Свои клавиши сбрасывают счётчик простоя, поэтому дальше следит `watch_owner`.
        let _watch = alfred_windows::watch_owner();
        crate::lessons::working::begin();
        let back = Cell::new(false);
        let stop = || {
            if called() || crate::lessons::working::stopped() {
                back.set(true);
            }
            back.get()
        };
        while !stop() && may_continue(machine()) {
            let Some(app) = self.pick() else {
                return Rest::Idle;
            };
            let store = MapStore::new(&self.dir);
            store.mark_lesson();
            let taught = self.plan().teach(&app, &stop);
            store.mark_lesson();
            // В журнале только название программы и умения, текста окон нет.
            let _ = crate::setup::out::print_line(&match &taught {
                Ok(t) => format!("учёба {app}: {}", t.lines.join("; ")),
                Err(why) => format!("учёба {app}: {why}"),
            });
            if back.get()
                && let Ok(mut diary) = self.diary()
            {
                let _ = diary.mark(&app, unix_now(), SoloEnd::Interrupted);
            }
        }
        Rest::For(SOLO_IDLE)
    }

    fn plan(&self) -> LessonPlan<'_> {
        LessonPlan {
            order: &self.order,
            dir: &self.dir,
            only: None,
            again: false,
        }
    }

    fn diary(&self) -> std::io::Result<Diary> {
        Diary::open(&self.dir.join(DIARY_FILE))
    }

    /// Программа для урока; она сразу записывается в дневник: та, на которой урок оборвался
    /// вместе с Альфредом, не откроется снова.
    fn pick(&self) -> Option<String> {
        let maps = MapStore::new(&self.dir);
        let book = Book::open(&self.dir.join(MASTERY_FILE)).ok()?;
        let mut diary = self.diary().ok()?;
        let plan = self.plan();
        let apps: Vec<String> = maps
            .apps()
            .iter()
            .filter(|a| plan.wants(&maps, &book, a))
            .map(|a| a.as_str().to_owned())
            .collect();
        let app = diary.next(&apps, unix_now())?.to_owned();
        diary.mark(&app, unix_now(), SoloEnd::Finished).ok()?;
        Some(app)
    }
}

/// Всё, чему мозг `order` учит без просьб: урок после изучения карты и уроки без хозяина.
pub(crate) fn lessons_of(
    order: Vec<Backend>,
    dir: &std::path::Path,
) -> (Option<alfred_app_maps::AfterExplore>, Option<SoloStep>) {
    let after = crate::lessons::school::after_explore(order.clone(), dir);
    // Учёба на заданиях и уроки умений открывают одни и те же окна: идёт что-то одно.
    if let Some(study) = crate::lessons::learn_app::Study::from_env(&order, dir) {
        return (
            Some(after),
            Some(Box::new(move |called| study.step(called))),
        );
    }
    let step = Solo::from_env(order, dir.to_owned())
        .map(|solo| -> SoloStep { Box::new(move |called| solo.step(called)) });
    (Some(after), step)
}
