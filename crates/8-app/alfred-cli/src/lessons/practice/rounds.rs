//! Урок одного умения кругами: сначала опыт других программ и рецепты, мозг только запасом.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use alfred_lessons::obstacle::Cures;
use alfred_lessons::{
    Budget, Drill, Learned, Lesson, Lexicon, Skill, WAYS_SYSTEM, parse_ways, practice, twice,
    ways_user,
};
use alfred_windows::WindowsDesktop;

use super::{LessonPlan, LiveSheet, Outcome, Syllabus};
use crate::lessons::own_sheet::OwnSheet;
use crate::setup::engine::CliEngine;

/// Просьб к мозгу на умение: вторая уже знает, на чём встали первые способы.
const ASKS: usize = 2;
/// Пауза перед повторной просьбой, когда мозг промолчал.
const RETRY_PAUSE: Duration = Duration::from_secs(3);

/// Где идёт урок.
pub(super) struct Room<'a> {
    pub(super) engine: &'a mut CliEngine,
    pub(super) desktop: &'a WindowsDesktop,
    pub(super) own: &'a OwnSheet,
    pub(super) lex: &'a Lexicon,
    /// Пора уступить компьютер.
    pub(super) stop: &'a dyn Fn() -> bool,
    /// Мозг уже отказал так, что спрашивать снова незачем: код причины.
    pub(super) mute: Option<&'static str>,
    /// Способы, которые забраковал хозяин: их не пробуют.
    pub(super) rejected: Vec<String>,
}

/// Способы без мыши и отдельно те, где ею ведут по листу. Без мыши нет ни одного: мышь идёт первой.
fn without_mouse(ways: Vec<String>) -> (Vec<String>, Vec<String>) {
    let (mouse, rest): (Vec<_>, Vec<_>) = ways
        .into_iter()
        .partition(|w| w.lines().any(|l| l.starts_with("drag ")));
    if rest.is_empty() {
        (mouse, rest)
    } else {
        (rest, mouse)
    }
}

impl LessonPlan<'_> {
    /// Испытать `first` (способы без мозга), а не вышло — способы мозга с учётом того, где встали
    /// прежние. Внутренняя ошибка: мозг не ответил, в ней только код причины; граница умения
    /// тогда не доказана, и в книгу ничего не пишется.
    pub(super) fn skill(
        &self,
        skill: &Skill,
        course: &Syllabus,
        mut first: Vec<String>,
        room: &mut Room<'_>,
    ) -> Result<Result<Outcome, &'static str>, &'static str> {
        let stop = room.stop;
        first.retain(|w| !room.rejected.contains(w));
        let misses = RefCell::new(Vec::new());
        let mut last = None;
        let mut asked = 0;
        // Мышь последняя (слово хозяина 22.12): способы с протяжкой ждут, пока не откажут остальные
        // и мозг. Где без мыши способа нет вовсе (мазок кистью), она идёт сразу.
        let (mut ways, mut mouse) = without_mouse(first);
        // Почему мозга больше не спросить. Не ответил ни разу: неудача мыши границу не доказывает.
        let mut silent = room.mute;
        loop {
            if !ways.is_empty() {
                let sheet = LiveSheet {
                    engine: &mut *room.engine,
                    desktop: room.desktop,
                    own: room.own,
                    lex: room.lex,
                    began: Instant::now(),
                    stop,
                    misses: &misses,
                    seen: None,
                    place: None,
                    edges: None,
                    editing: false,
                    cells: false,
                    pending: false,
                    blind: None,
                    doubt: String::new(),
                    cures: Cures::open(&self.dir.join(super::CURES_FILE)).unwrap_or_default(),
                };
                let Some(lesson) = Lesson::new(sheet) else {
                    return Err("окно не снять: оценивать нечем");
                };
                let mut lesson = lesson.expecting(skill.expect).swapping(skill.swap);
                let learned = practice(&mut lesson, &ways, skill.goal, Budget::default());
                let clean = !stop() && lesson.reset();
                // Проверенный победитель важнее пропуска проверки у другого способа.
                let unverified =
                    lesson.had_unread_result() && !matches!(learned, Learned::Best { .. });
                let done = !clean || unverified || !matches!(learned, Learned::Limit(_));
                last = Some(Outcome {
                    learned,
                    unverified,
                    ways: std::mem::take(&mut ways),
                    asked,
                    clean,
                    misses: Vec::new(),
                });
                if done {
                    break;
                }
            }
            if asked == ASKS || silent.is_some() {
                if !mouse.is_empty() && !stop() {
                    ways = std::mem::take(&mut mouse);
                    continue;
                }
                match silent {
                    Some(why) if asked == 0 => return Ok(Err(why)),
                    _ => break,
                }
            }
            let user = ways_user(skill, &course.labels, &misses.borrow());
            let reply = match twice(RETRY_PAUSE, stop, &crate::lessons::school::hopeless, || {
                crate::lessons::school::ask(self.order, WAYS_SYSTEM, &user, stop)
            }) {
                Ok(reply) => reply,
                Err(why) => {
                    silent = Some(why);
                    continue;
                }
            };
            asked += 1;
            let refused;
            let more;
            (ways, refused) = parse_ways(&reply);
            ways.retain(|w| !room.rejected.contains(w));
            (ways, more) = without_mouse(ways);
            mouse.extend(more);
            if ways.is_empty() {
                // Годного в ответе нет: во второй раз мозг уже знает, чего на уроке нельзя.
                misses.borrow_mut().extend(refused);
            }
        }
        let mut end = last.unwrap_or(Outcome {
            learned: Learned::Limit(None),
            unverified: false,
            ways: Vec::new(),
            asked,
            clean: true,
            misses: Vec::new(),
        });
        end.asked = asked;
        end.misses = misses.into_inner();
        Ok(Ok(end))
    }
}
