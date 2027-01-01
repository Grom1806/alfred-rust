//! Сцена дела, которая стоит в углу: чем она продолжается и поспевает ли за руками.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::super::deed::{Act, Work, placed};
use super::super::play::Cue;
use super::{BRIEF, Line, PHRASE, Seen, State, Wish};
use crate::script::cut;
use crate::shape::Relief;

/// Столько собирается новая сцена.
const GATHERS: Duration = Duration::from_secs(1);
/// На столько картинке можно отстать от рук.
const LAG: Duration = Duration::from_secs(1);
/// Столько сцен ждёт своей очереди. Наделают руки больше, и картинка их не догонит: видно будет
/// первую из ждущих и самую новую.
const WAITING: usize = 2;

pub(super) struct Scene {
    work: Work,
    /// Которая по счёту: по ней из нескольких сцен одного дела выбирается своя.
    pub(super) turn: usize,
    /// Чем дело кончилось, если кончилось. После неудачи вещи стоят криво.
    ended: Option<Act>,
    /// Такая же сцена уже стоит или ждёт прямо перед ней.
    is_repeat: bool,
    /// Что под ней уже сказано.
    pub(super) said: Box<str>,
    /// Когда кончатся все движения, которые ей уже заданы.
    until: Instant,
    /// Дела идут быстрее картинки, и об этом говорят одни подписи.
    is_brief: bool,
    /// Что на картине стоит.
    stands: Vec<Box<str>>,
}

impl Scene {
    /// Начать сцену дела. `None`: у него её нет.
    pub(super) fn begin(work: Work, turn: usize, now: Instant) -> Option<(Self, Vec<Cue>)> {
        let cues = work.act(Act::Begins, turn)?;
        let mut scene = Self {
            work,
            turn,
            ended: None,
            is_repeat: false,
            said: Box::default(),
            until: now + GATHERS,
            is_brief: false,
            stands: Vec::new(),
        };
        let cues = scene.paced(cues, now);
        Some((scene, cues))
    }

    /// Стоит ли на экране ровно это дело, и оно ещё идёт.
    pub(super) fn shows(&self, work: &Work) -> bool {
        self.ended.is_none() && self.work == *work
    }

    /// То же дело ещё раз подряд. `None`: продолжить этой сценой его нельзя. После неудачи пробуют
    /// заново, и вещи снова должны стоять ровно.
    pub(super) fn again(&mut self, work: &Work, now: Instant) -> Option<Vec<Cue>> {
        if self.ended == Some(Act::Fails) || self.work.what != work.what {
            return None;
        }
        let work = Work {
            onward: self.work.onward,
            before: self.work.gathers(work),
            ..work.clone()
        };
        let cues = work.act(Act::Again, self.turn)?;
        self.goes_on(work, now);
        Some(self.paced(cues, now))
    }

    /// Другое дело с той же вещью: страница одна, а он на ней то ищет, то читает. `None`: такой вещи
    /// на картине нет, и начинать надо с чистого места.
    pub(super) fn next(&mut self, work: &Work, now: Instant) -> Option<Vec<Cue>> {
        if self.ended != Some(Act::Done) {
            return None;
        }
        let (stays, scene) = work.follows(|thing| self.stands.iter().any(|own| **own == *thing))?;
        let onward = Some(scene);
        let work = Work {
            onward,
            ..work.clone()
        };
        let gone = self.stands.iter().filter(|own| ***own != *stays);
        let mut cues: Vec<Cue> = gone.map(|own| line(format!("drop {own}"))).collect();
        cues.push(line(format!("label {stays}")));
        cues.extend(work.act(Act::Begins, 0)?);
        self.goes_on(work, now);
        Some(self.paced(cues, now))
    }

    fn goes_on(&mut self, work: Work, now: Instant) {
        self.work = work;
        self.ended = None;
        self.is_brief = self.until > now + LAG;
    }

    /// Ждёт ли сцена итога этого дела.
    pub(super) fn awaits(&self, what: &str) -> bool {
        self.ended.is_none() && *self.work.what == *what
    }

    /// Дело кончилось, и `told` называет его так, как узнали руки.
    pub(super) fn finish(&mut self, act: Act, told: Work, now: Instant) -> Vec<Cue> {
        // Итог значка не повторяет, а сцена с ним уже стоит.
        let own = std::mem::take(&mut self.work);
        self.work = Work {
            icon: own.icon,
            onward: own.onward,
            before: own.before,
            ..told
        };
        self.ended = Some(act);
        // Неудачу видно и тогда, когда руки обогнали картинку.
        self.is_brief &= act != Act::Fails;
        let cues = self.work.act(act, self.turn).unwrap_or_default();
        self.paced(cues, now)
    }

    /// Не дать картинке отстать: руки нажмут пять кнопок за секунду, а она нажимает каждую почти
    /// столько же, и без этого показывала бы дело, которое давно кончено.
    fn paced(&mut self, mut cues: Vec<Cue>, now: Instant) -> Vec<Cue> {
        if self.is_brief {
            cues.retain(|cue| !matches!(cue, Cue::Line(line) if !line.starts_with("label ")));
        } else {
            self.until = self.until.max(now) + moves(&cues);
        }
        for cue in &cues {
            if let Cue::Line(line) = cue {
                self.stands.extend(placed(line).map(Box::from));
                let gone = line.strip_prefix("drop ");
                self.stands.retain(|own| Some(&**own) != gone);
            }
        }
        cues
    }
}

impl Seen {
    /// Строка о деле, которое показывают сценой. Ответ: есть ли в ней новое. `None`: сцены нет, и
    /// строка значит то же, что всегда.
    pub(super) fn work(&mut self, line: &mut Line, icon: Option<Arc<Relief>>) -> Option<bool> {
        let given = |line: &mut Line, what| Work {
            what,
            names: std::mem::take(&mut line.names),
            big: line.big.take().unwrap_or_default(),
            icon,
            ..Work::default()
        };
        match line.state.as_ref()? {
            // У этого дела сцена в самом окне.
            State::Do if line.window.is_some() => None,
            State::Do => {
                let what = line.what.clone()?;
                self.busy = false;
                self.begin(given(line, what))
            }
            state @ (State::Done | State::Fail) => {
                let is_done = matches!(state, State::Done);
                let act = if is_done { Act::Done } else { Act::Fails };
                let told = line.what.take().map(|what| given(line, what));
                self.finish(act, told)
            }
            State::Say if !line.talk => {
                let scene = self.scene.as_mut()?;
                let text = line.text.as_deref().unwrap_or_default();
                if text.is_empty() || text.chars().count() > BRIEF {
                    return None;
                }
                // Альфред шлёт сказанное целиком: под сценой нужно только новое.
                let new = text.strip_prefix(&*scene.said).unwrap_or(text).trim();
                let text = cut(new, PHRASE);
                scene.said = line.text.take().unwrap_or_default();
                self.busy = line.busy;
                if !text.is_empty() {
                    let seconds = None;
                    self.cues.push_back(Cue::Phrase { text, seconds });
                }
                Some(true)
            }
            _ => None,
        }
    }

    /// Дело началось: продолжить стоящую сцену, сменить её или открыть первую.
    fn begin(&mut self, work: Work) -> Option<bool> {
        let now = Instant::now();
        if let Some(scene) = &mut self.scene {
            if scene.shows(&work) {
                return Some(false);
            }
            if let Some(cues) = scene.again(&work, now).or_else(|| scene.next(&work, now)) {
                self.cues.extend(cues);
                return Some(true);
            }
        }
        let last = self.scene.take();
        let turn = last.as_ref().map_or(self.show as usize, |last| last.turn);
        let (mut scene, cues) = Scene::begin(work, turn.wrapping_add(1), now)?;
        if let Some(last) = last {
            let is_alike = last.work.what == scene.work.what;
            let is_late = self.make_room(is_alike || last.is_repeat);
            scene.is_repeat = is_alike && (last.is_repeat || !is_late);
            scene.said = last.said;
        } else {
            self.open(Wish::Work);
        }
        self.cues.push_back(Cue::Anew);
        self.cues.extend(cues);
        self.scene = Some(scene);
        Some(true)
    }

    /// Убрать последнюю из ждущих сцен, если очередь длинна или без этой сцены можно обойтись
    /// (`is_spare`): следом идёт такая же, или такая же стоит перед ней. Дважды подряд одну картину
    /// показывают, только когда торопиться некуда. Слова Альфреда остаются, их уже слышно. Ответ:
    /// ушла ли она.
    fn make_room(&mut self, is_spare: bool) -> bool {
        let begins = |cue: &Cue| *cue == Cue::Anew;
        let waiting = self.cues.iter().filter(|cue| begins(cue)).count();
        let last = self.cues.iter().rposition(begins);
        let last = last.filter(|_| is_spare || waiting >= WAITING);
        if let Some(last) = last {
            let late = self.cues.split_off(last);
            self.cues.extend(late.into_iter().filter(Cue::is_said));
        }
        last.is_some()
    }

    /// Кончилось дело `told` или, если его не назвали, вся работа. `None`: сцена об этом не скажет.
    fn finish(&mut self, act: Act, told: Option<Work>) -> Option<bool> {
        match (told, &mut self.scene) {
            (Some(told), Some(scene)) if scene.awaits(&told.what) => {
                self.cues.extend(scene.finish(act, told, Instant::now()));
                self.cues.push_back(Cue::End);
                Some(true)
            }
            // Дело своей сцены не показывало, а галочка обещала бы, что кончена вся работа.
            (Some(_), _) => Some(false),
            (None, Some(scene)) if scene.ended.is_some() => Some(false),
            // Окно на месте, и галочка к этому ничего не добавит.
            (None, None) if self.carried.is_some() && act == Act::Done => Some(false),
            (None, _) => None,
        }
    }
}

fn line(text: String) -> Cue {
    Cue::Line(text.into())
}

/// Сколько идут движения этих строк: у одной части друг за другом по секунде, у разных вместе.
fn moves(cues: &[Cue]) -> Duration {
    fn part(cue: &Cue) -> Option<&str> {
        match cue {
            Cue::Line(line) => line.strip_prefix("go ")?.split(' ').next(),
            _ => None,
        }
    }
    let parts: Vec<&str> = cues.iter().filter_map(part).collect();
    let same = |part: &&str| parts.iter().filter(|other| *other == part).count();
    let longest = parts.iter().map(same).max().unwrap_or_default();
    Duration::from_secs(longest as u64)
}
