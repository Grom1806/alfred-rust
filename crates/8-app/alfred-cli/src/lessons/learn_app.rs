//! `alfred --learn-app ПРОГРАММА`: учёба на заданиях, которые мозг придумал по меню программы.
//!
//! Задание делает тот же движок, что и просьбу хозяина: сперва выученное, потом мозг. Верно оно,
//! только если итог прочитан в окне ([`alfred_lessons::tasks`]). Каждое задание идёт на своём
//! чистом листе, каждая строка плана спрашивается у [`Room`]: впереди ли ещё свой лист.

// Живой урок есть только на Windows; ход урока проверяется и без неё.
#![cfg_attr(not(windows), allow(dead_code))]

mod attempt;
#[cfg(windows)]
mod live;
#[cfg(windows)]
mod probe;
#[cfg(test)]
mod tests;
mod trail;

use std::sync::Arc;
use std::time::{Duration, Instant};

use alfred_desktop::UiHands;
use alfred_domain::{ActionOutcome, AppId, FailReason, Proof, TurnEvent, WindowRef};
use alfred_lessons::tasks::Verdict;
use alfred_lessons::tasks::{Attempt, Case, Course, How, Pupil, homely, may_do, refusal};
use alfred_turn::{CancelToken, PlanReply};

use crate::mind::brain::{Ask, Asked, Brain, Drill, Engine, Gate};

use attempt::Fault;
#[cfg(windows)]
pub(crate) use live::{Study, allowed, run};
#[cfg(windows)]
pub(crate) use probe::run as probe;
pub(crate) use trail::Trace;

/// Почему программа не доучена.
#[derive(Debug)]
pub(crate) enum End {
    /// Не вышло с этой программой, на экране ничего не осталось: можно взять следующую.
    This(&'static str),
    /// Кончается весь запуск: чужое окно, хозяин, незакрытый лист.
    All(String),
}

/// Пройти программы по очереди. Ошибка: запуск оборван, следующие программы не открывались.
fn each(
    apps: &[AppId],
    print: &dyn Fn(&str),
    learn: &mut dyn FnMut(&AppId) -> Result<(), End>,
) -> Result<(), String> {
    for app in apps {
        match learn(app) {
            Ok(()) => {}
            Err(End::This(why)) => print(&format!("learn-app {app}: {why}")),
            Err(End::All(why)) => return Err(format!("{app}: {why}")),
        }
    }
    Ok(())
}

/// Что сейчас впереди.
pub(crate) enum Front {
    /// Свой лист.
    Own,
    /// Окно другой программы: номер процесса и имя его файла, без заголовка.
    Stranger(String),
    /// Поверх своего листа окно, которое уводит с него: выбор файла, запуск программы.
    Away,
    /// Своя программа, но не свой лист.
    Lost,
}

/// Дольше этого окна впереди не сменяются: закрытый диалог отдаёт передний план не сразу.
const FRONT_SETTLE: Duration = Duration::from_millis(600);

/// Что впереди, когда окна перестали сменяться. `look` отдаёт увиденное и твёрдо ли оно: своему
/// листу верим сразу, а чужое окно и нечитаемый диалог бывают на миг. Пока ждём, ничего не
/// нажимается.
fn settled_front(mut look: impl FnMut() -> (Front, bool), stopped: impl Fn() -> bool) -> Front {
    let until = Instant::now() + FRONT_SETTLE;
    loop {
        let (front, sure) = look();
        if sure || Instant::now() >= until || stopped() {
            return front;
        }
        std::thread::sleep(alfred_lessons::POLL);
    }
}

/// Окно урока: своё и доказанно чистое.
pub(crate) trait Room {
    /// Открыть чистый лист. Ошибка: урока дальше не будет.
    fn fresh(&mut self) -> Result<WindowRef, &'static str>;
    /// Закрыть лист. `false`: он остался открытым, и новый не открыть.
    fn leave(&mut self) -> bool;
    fn front(&self) -> Front;
    /// Альфред сейчас напечатает это на листе.
    fn will_type(&self, text: &str);
    /// Ждёт ли программа ответа на вопрос.
    fn asks(&self) -> bool;
    /// Подождать `pause` и убрать своё после сбоя: чужое окно могло уйти само. Ошибка: убрать не
    /// вышло.
    fn recover(&mut self, pause: Duration) -> Result<(), String>;
    /// Снимок своего листа для второго судьи. `None`: впереди не он или снимать нельзя.
    fn shot(&self) -> Option<Vec<u8>>;
    /// Дождаться, что хозяин отошёл, и убрать своё, оставшееся на экране. Ошибка: ждать больше
    /// незачем или убрать не вышло.
    fn resume(&mut self) -> Result<(), String>;
    /// Вернулся хозяин.
    fn stopped(&self) -> bool;
    /// Исполнить `step`; отмена приходит, как только вернулся хозяин.
    fn watched(&self, step: &mut dyn FnMut(&CancelToken));
}

/// Мозг урока.
pub(crate) struct Mind<'a> {
    /// Подписи программы: данные для вопроса о пути короче.
    pub(crate) labels: String,
    /// Новый мозг на каждое задание: память разговора подсказала бы ответ.
    pub(crate) brains: &'a dyn Fn() -> Brain,
    /// Вопрос мозгу вне плана: система и текст.
    pub(crate) ask: &'a dyn Fn(&str, &str) -> Option<String>,
    /// Второй судья: вопрос и снимки. `None`: на испытании он ошибся или его нет.
    pub(crate) referee: Option<&'a Referee<'a>>,
    /// Наставник: вопрос и снимки. `None`: его нет.
    pub(crate) mentor: Option<&'a Referee<'a>>,
    /// Разобрать в листок верные дела, которые накопились. Отдаёт число вопросов мозгу.
    pub(crate) leaf: &'a dyn Fn() -> usize,
    /// Прошла ли испытание проверка кодом: иначе её слово ничего не значит.
    pub(crate) reader: bool,
}

/// Спросить отдельный мозг по снимкам. `None`: он не ответил.
pub(crate) type Referee<'a> = dyn Fn(&str, &[&[u8]]) -> Option<String> + 'a;

/// Куда урок рассказывает о себе.
#[derive(Clone, Copy)]
pub(crate) struct Notes<'a> {
    pub(crate) print: &'a dyn Fn(&str),
    /// Записать пройденное.
    pub(crate) save: &'a dyn Fn(&Course),
    /// Записать попытку в дневник.
    pub(crate) trace: &'a dyn Fn(&Trace),
}

/// Урок: окно, движок и мозг.
pub(crate) struct Classroom<'a, R> {
    pub(crate) room: R,
    pub(crate) engine: Engine,
    pub(crate) hands: Arc<dyn UiHands>,
    pub(crate) app: AppId,
    pub(crate) mind: Mind<'a>,
    notes: Notes<'a>,
    /// Этап урока, для дневника попыток.
    stage: &'static str,
    /// Сбой, после которого ещё не убрано, и сколько их подряд.
    fault: Option<Fault>,
    faults: usize,
    /// Сколько раз подряд дело не засчитано из-за проверки, а не из-за него самого.
    disputes: usize,
    /// Сколько разговоров с мозгом начато.
    asked: usize,
    /// Почему урок дальше не идёт.
    over: Option<String>,
}

/// Чем занялся движок на одном задании.
#[derive(Default)]
struct Done {
    plan: Option<PlanReply>,
    brain: bool,
    ms: u64,
    /// Строка, которую урок не пустил, и причина.
    refused: Option<String>,
    /// Что сорвало задание.
    over: Option<Fault>,
    note: Option<&'static str>,
}

fn landed(outcome: &ActionOutcome) -> bool {
    matches!(
        outcome,
        ActionOutcome::Done { evidence } | ActionOutcome::AlreadyDone { evidence }
            if evidence.proof != Proof::Dispatched
    )
}

/// Почему шаг не вышел, коротко.
fn reason(outcome: &ActionOutcome) -> String {
    match outcome {
        ActionOutcome::Failed(FailReason::LaunchFailed { detail }) => detail.clone(),
        ActionOutcome::Failed(why) => format!("{why:?}"),
        ActionOutcome::Ambiguous { .. } => "several elements with this name".to_owned(),
        ActionOutcome::Cancelled { .. } => "cancelled".to_owned(),
        _ => "its result is unknown".to_owned(),
    }
}

/// Сорвано ли на этом задание: вперёд вышло чужое окно или окно файлов.
fn ends(front: &Front) -> Option<Fault> {
    match front {
        Front::Stranger(who) => Some(Fault::new(
            "stranger",
            format!("вперёд вышло чужое окно ({who})"),
        )),
        Front::Away => Some(Fault::new(
            "away",
            "программа открыла окно файлов или запуска",
        )),
        Front::Own | Front::Lost => None,
    }
}

/// Удавшиеся действия и были ли сорванные.
fn steps(plan: &PlanReply) -> (Vec<String>, bool) {
    let outcomes: Vec<bool> = plan
        .events
        .iter()
        .filter_map(|e| match e {
            TurnEvent::Outcome { outcome, .. } => Some(landed(outcome)),
            _ => None,
        })
        .collect();
    let lost = |e: &TurnEvent| matches!(e, TurnEvent::NotUnderstood { .. });
    let paired = outcomes.len() == plan.lines.len();
    let clean = paired
        && !outcomes.is_empty()
        && outcomes.iter().all(|ok| *ok)
        && plan.pending_consent.is_none()
        && !plan.events.iter().any(lost);
    // Итог без своей строки: неизвестно, какой шаг сорвался, поэтому берутся все.
    let kept = plan.lines.iter().enumerate();
    let lines = kept
        .filter(|(i, l)| may_do(l) && (!paired || outcomes[*i]))
        .map(|(_, l)| l.to_string())
        .collect();
    (lines, clean)
}

impl<'a, R: Room> Classroom<'a, R> {
    pub(crate) fn new(
        room: R,
        engine: Engine,
        hands: Arc<dyn UiHands>,
        app: AppId,
        mind: Mind<'a>,
        notes: Notes<'a>,
    ) -> Self {
        Self {
            room,
            engine,
            hands,
            app,
            mind,
            notes,
            stage: "",
            fault: None,
            faults: 0,
            disputes: 0,
            asked: 0,
            over: None,
        }
    }

    /// Почему урок кончился раньше времени.
    pub(crate) fn ended(&self) -> Option<&str> {
        self.over.as_deref()
    }

    /// Сколько разговоров с мозгом стоил урок.
    pub(crate) const fn asked(&self) -> usize {
        self.asked
    }

    /// Исполнить задание на открытом листе.
    fn act(&mut self, case: &Case, how: How<'_>, brain: Option<Brain>) -> Done {
        let mut done = Done::default();
        let way = match how {
            How::Way(lines) => Some(lines.to_vec()),
            How::Fix(_) => None,
            How::Usual => self
                .engine
                .skill_way(&case.phrase)
                .filter(|lines| lines.iter().all(|l| may_do(l))),
        };
        let note = match how {
            How::Fix(why) => format!(
                "\nпрошлая попытка такого дела на другом листе не вышла, эти пути не повторяй:\n- {why}\n\
                 сейчас лист снова чистый; в конце должно быть видно: {}\n\
                 итог делает команда программы, готовый ответ не печатай; не знаешь, где команда: \
                 `look <слово>` ищет её, `look image` показывает снимок окна\n",
                case.check
            ),
            _ => String::new(),
        };
        done.brain = way.is_none();
        // Просьба хозяина картинки не несёт, и замеры до и после идут как она. На учёбе мозг видит
        // лист сразу.
        let mut shot = matches!(how, How::Fix(_))
            .then(|| self.room.shot())
            .flatten();
        let (room, engine) = (&self.room, &mut self.engine);
        let (refused, over) = (&mut done.refused, &mut done.over);
        let app = self.app.as_str();
        let mut gate = |ask: Ask<'_>| {
            let front = room.front();
            if room.stopped() {
                *refused = Some("the owner came back".to_owned());
                return Gate::Stop;
            }
            if !matches!(front, Front::Own) {
                *over = ends(&front);
                *refused = Some("the practice sheet is no longer in front".to_owned());
                return Gate::Stop;
            }
            let Ask::Line(said) = ask else {
                return Gate::Go;
            };
            let line = homely(said, app);
            if let Some(why) = refusal(&line) {
                *refused = Some(why.clone());
                return Gate::Not(why);
            }
            if let Some(text) = line.strip_prefix("type ") {
                room.will_type(text);
            }
            if line == said {
                Gate::Go
            } else {
                Gate::As(line)
            }
        };
        let began = Instant::now();
        let mut brain = brain;
        let (mut plan, mut said) = (None, None);
        room.watched(&mut |cancel| {
            if let Some(way) = &way {
                let lines = way.iter().map_while(|l| match gate(Ask::Line(l)) {
                    Gate::Go => Some(format!("{l}\n")),
                    Gate::As(l) => Some(format!("{l}\n")),
                    Gate::Not(_) | Gate::Stop => None,
                });
                // Как в работе: на листе дело бывает длиннее обычного потолка действий.
                engine.set_task(&case.phrase);
                plan = Some(engine.run_known(lines, cancel));
                return;
            }
            let mut mind = brain.take().unwrap_or_else(|| (self.mind.brains)());
            let drill = Drill {
                gate: &mut gate,
                note: note.clone(),
                shot: shot.take(),
            };
            match mind.ask_drill(engine, &case.phrase, drill, cancel) {
                Asked::Plan(p, n) => (plan, said) = (Some(p), n),
                Asked::Unavailable(n) => said = n.or(Some("мозг недоступен")),
            }
        });
        done.ms = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
        done.plan = plan;
        done.note = said;
        done
    }
}

/// Последняя строка отчёта: было и стало.
pub(crate) fn total(pupils: &[Pupil]) -> String {
    let line = |name: &str, all: &[&Attempt]| {
        let right: Vec<_> = all.iter().filter(|a| a.verdict == Verdict::Pass).collect();
        let ms: u64 = right.iter().map(|a| a.ms).sum();
        let count = u64::try_from(right.len()).unwrap_or(1).max(1);
        let steps: usize = right.iter().map(|a| a.lines.len()).sum();
        format!(
            "{name}: верно {} из {}, в среднем {} мс на верное, шагов в верных {steps}, верно без мозга {}, с мозгом {}",
            right.len(),
            all.len(),
            ms / count,
            right.iter().filter(|a| !a.brain).count(),
            right.iter().filter(|a| a.brain).count(),
        )
    };
    // Сорвавшееся не по своей вине ни верно, ни неверно: о нём сказано отдельно.
    let lost = pupils.iter().filter(|p| p.before.lost).count();
    let before: Vec<_> = pupils
        .iter()
        .map(|p| &p.before)
        .filter(|a| !a.lost)
        .collect();
    let after: Vec<_> = pupils.iter().filter_map(|p| p.after.as_ref()).collect();
    format!(
        "{}\n{}\nзапомнено дел: {}, отложено из-за сбоев: {lost}",
        line("до учёбы", &before),
        line("после учёбы, новые данные", &after),
        pupils.iter().filter(|p| p.learned.is_some()).count()
    )
}
