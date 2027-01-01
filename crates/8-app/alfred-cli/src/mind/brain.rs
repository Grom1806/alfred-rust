//! Мозг для текстового режима: маршрутизатор над подписками и API вместо одного CLI.
//!
//! Тёплая сессия, потоковое исполнение строк плана и учёт токенов остались: строки идут в
//! `run_plan` по мере прихода, а адаптер [`alfred_run::RouterChunks`] читает любой провайдер.

use std::collections::VecDeque;
use std::fmt::Write as _;

use alfred_claude::ErrorKind;
use alfred_run::PromptSource;
use alfred_turn::attach_tokens;
use alfred_turn::{
    BrainOutcome, CancelToken, PlanReply, Rounds, SystemClock, TurnConfig, TurnEngine, TurnReply,
};

use crate::hands::memory::SharedMemory;
use crate::mind::config::{Backend, Env, Job, Plan};
use crate::mind::memory_ctx::{MemoryPrompt, TellerPrompt};
use crate::mind::talker_ctx::TalkerPrompt;
use crate::setup::desktop::CliDesktop;
use crate::setup::log::CliLog;

/// Движок хода, как его собирает `repl`.
pub(crate) type Engine = TurnEngine<CliDesktop, SystemClock, CliLog>;

/// Собрать мозг по порядку и окружению; одна строка в stderr говорит, кто в строю.
///
/// Память приходит уже открытой и общей с руками; нет её - мозг работает без неё.
pub(crate) fn build(
    order: &[Backend],
    cfg: &TurnConfig,
    memory: Option<SharedMemory>,
) -> alfred_run::Brain {
    announced(order, cfg, |free_cloud| {
        MemoryPrompt::new(memory, free_cloud).with_own()
    })
}

/// То же, когда рядом есть рассказчик ([`teller`]): просьбы рассказать мозг отдаёт ему. `talks`:
/// есть и собеседник ([`talker`]), и мозг знает, как начать беседу.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn build_with_teller(
    order: &[Backend],
    cfg: &TurnConfig,
    memory: Option<SharedMemory>,
    talks: bool,
) -> alfred_run::Brain {
    announced(order, cfg, |free_cloud| {
        let prompt = MemoryPrompt::new(memory, free_cloud)
            .with_windows()
            .with_own()
            .with_teller();
        if talks { prompt.with_talker() } else { prompt }
    })
}

fn announced(
    order: &[Backend],
    cfg: &TurnConfig,
    prompt: impl FnOnce(bool) -> MemoryPrompt,
) -> alfred_run::Brain {
    let env = Env::for_the_turn();
    let plan = Plan::decide(order, &env);
    eprintln!("{}", plan.describe());
    if let Some(extra) = plan.describe_extras(&env) {
        eprintln!("{extra}");
    }
    let source: Box<dyn PromptSource> = Box::new(prompt(plan.has_free_cloud(&env)));
    alfred_run::Brain::new(plan.assemble(&env), source, cfg)
}

/// Рассказчик: те же мозги без рук, для ответов с живой картиной. Быстрой модели картина не под
/// силу.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn teller(
    order: &[Backend],
    cfg: &TurnConfig,
    memory: Option<SharedMemory>,
) -> alfred_run::Brain {
    handless(order, cfg, Job::Other, |plan, env| {
        Box::new(TellerPrompt::new(memory, plan.has_free_cloud(env)))
    })
}

/// Собеседник на одну беседу: слушает и отвечает двумя-тремя фразами, рук и экрана у него нет.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn talker(
    order: &[Backend],
    cfg: &TurnConfig,
    memory: Option<SharedMemory>,
) -> alfred_run::Brain {
    handless(order, cfg, Job::Talk, |plan, env| {
        let alone = plan.active.len() == 1 && plan.has_free_cloud(env);
        let recalls = plan.active.first() == Some(&Backend::Claude);
        Box::new(TalkerPrompt::new(memory, recalls, alone))
    })
}

/// Свой процесс рядом с обычным мозгом; у беседы он на несколько минут. Гонка только удвоила бы цену
/// его ответа.
#[cfg_attr(not(windows), allow(dead_code))]
fn handless(
    order: &[Backend],
    cfg: &TurnConfig,
    job: Job,
    prompt: impl FnOnce(&Plan, &Env) -> Box<dyn PromptSource>,
) -> alfred_run::Brain {
    let env = Env {
        race: false,
        brief: job == Job::Talk,
        ..Env::from_process().given(job)
    };
    let plan = Plan::decide(order, &env);
    let source = prompt(&plan, &env);
    let router = alfred_brains::BrainRouter::new(plan.build(&env));
    alfred_run::Brain::new(Box::new(router), source, cfg)
}

/// Мозг repl: обёртка, которая помнит, кто вёл прошлый ход.
pub(crate) struct Brain {
    inner: alfred_run::Brain,
    last: Option<Box<str>>,
    /// Дословный ответ мозга: только для замера (`--think`), иначе не копится.
    pub(crate) heard: Option<String>,
    /// Фраза умения, которое мозг узнал в прошлой просьбе.
    own: VecDeque<Box<str>>,
    /// Сейчас исполняется такая фраза.
    own_runs: bool,
    /// Рядом есть рассказчик, и строка `show` своя.
    tells: bool,
    /// О чём его попросили.
    show: Option<Box<str>>,
}

/// О чём спрашивают урок.
#[derive(Clone, Copy)]
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) enum Ask<'a> {
    /// Исполнить эту строку плана.
    Line(&'a str),
    /// Прочитать экран или отдать прочитанное мозгу: спрашивается до снимка и после него.
    Screen,
}

/// Ответ урока.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) enum Gate {
    Go,
    /// Можно, но в таком виде.
    As(String),
    /// Эту строку нельзя, причина для мозга; дело продолжается другим путём.
    Not(String),
    /// Дальше нельзя ничего.
    Stop,
}

/// Столько отказов за одно задание мозг может обойти, дальше задание кончается.
const REFUSALS: usize = 3;

/// Учебное задание: просьбу придумал мозг, поэтому каждая строка плана сперва спрашивается у
/// урока, а навыки и память из ответа сами не пополняются.
pub(crate) struct Drill<'a> {
    /// Разрешение урока. Отказ на снимке кончает ход.
    pub(crate) gate: &'a mut dyn FnMut(Ask<'_>) -> Gate,
    /// Приписка к экрану: что не вышло в прошлый раз.
    pub(crate) note: String,
    /// Снимок учебного листа к первому экрану.
    pub(crate) shot: Option<Vec<u8>>,
}

impl Drill<'_> {
    fn may_look(&mut self) -> bool {
        matches!((self.gate)(Ask::Screen), Gate::Go)
    }
}

/// Куски ответа целыми строками, каждая с разрешения `gate`. Строка спрашивается, когда прошлая
/// уже исполнена: проверка видит окно таким, каким его увидит шаг.
struct Gated<'g, I> {
    chunks: I,
    gate: &'g mut dyn FnMut(Ask<'_>) -> Gate,
    /// Имена элементов по номерам: урок решает по подписи, а не по номеру.
    names: Vec<String>,
    /// Отказы этого задания, последний в конце.
    refused: &'g mut Vec<String>,
    held: String,
    over: bool,
}

impl<I> Gated<'_, I> {
    /// Строка, которую можно исполнить.
    fn pass(&mut self, line: &str) -> Option<Box<str>> {
        let line = line.trim();
        let mut name = |n: u32| {
            let i = usize::try_from(n).ok()?.checked_sub(1)?;
            self.names.get(i).cloned()
        };
        let named = alfred_plan::substitute_refs(line, &mut name).ok().flatten();
        let line = named.unwrap_or_else(|| line.to_owned());
        match (self.gate)(Ask::Line(&line)) {
            Gate::Go => Some(format!("{line}\n").into()),
            Gate::As(line) => Some(format!("{line}\n").into()),
            Gate::Not(why) => {
                self.over = true;
                self.refused.push(why);
                // Не конец дела: мозг смотрит на экран, узнаёт причину и идёт другим путём.
                (self.refused.len() <= REFUSALS).then(|| "look\n".into())
            }
            Gate::Stop => {
                self.over = true;
                None
            }
        }
    }
}

impl<I: Iterator<Item = Box<str>>> Iterator for Gated<'_, I> {
    type Item = Box<str>;

    fn next(&mut self) -> Option<Box<str>> {
        while !self.over {
            if let Some(end) = self.held.find('\n') {
                let rest = self.held.split_off(end + 1);
                let line = std::mem::replace(&mut self.held, rest);
                // Отменённую строку спрашивать не о чем.
                if line.trim_end().ends_with(alfred_plan::CUT) {
                    continue;
                }
                return self.pass(&line);
            }
            match self.chunks.next() {
                Some(chunk) => self.held.push_str(&chunk),
                // Недописанную строку движок и сам не исполнит, решает он.
                None if self.held.is_empty() => return None,
                None => {
                    let line = std::mem::take(&mut self.held);
                    let line = self.pass(&line);
                    self.over = true;
                    return line;
                }
            }
        }
        None
    }
}

/// Результат обращения к мозгу.
pub(crate) enum Asked {
    /// План исполнен; вторым - короткая русская пометка о сбое хода, если он был.
    Plan(PlanReply, Option<&'static str>),
    /// Мозг недоступен; для первого отказа здесь строка для хозяина.
    Unavailable(Option<&'static str>),
}

impl Brain {
    /// Обёртка над готовым мозгом (замер `--bench-brain` с поддельными мозгами).
    pub(crate) fn from_inner(inner: alfred_run::Brain) -> Self {
        Self {
            inner,
            last: None,
            heard: None,
            own: VecDeque::new(),
            own_runs: false,
            tells: false,
            show: None,
        }
    }

    /// Мозг по порядку `--brain-order`.
    pub(crate) fn new(order: &[Backend], memory: Option<SharedMemory>) -> Self {
        Self {
            inner: build(order, &TurnConfig::default(), memory),
            last: None,
            heard: None,
            own: VecDeque::new(),
            own_runs: false,
            tells: false,
            show: None,
        }
    }

    /// Мозг стола `--think`: просьбы понимает как в живой сборке, где рядом есть свои окна и
    /// рассказчик.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn at_the_desk(order: &[Backend]) -> Self {
        let cfg = TurnConfig::default();
        Self {
            tells: true,
            ..Self::from_inner(build_with_teller(order, &cfg, None, false))
        }
    }

    /// О чём мозг попросил рассказчика в прошлой просьбе.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn take_show(&mut self) -> Option<Box<str>> {
        self.show.take()
    }

    /// Отдаёт фразу мозгу и исполняет его план построчно.
    ///
    /// Фраза набрана хозяином, поэтому чужого текста в плане нет (`foreign_seen = false`).
    pub(crate) fn ask(&mut self, engine: &mut Engine, text: &str, cancel: &CancelToken) -> Asked {
        self.ask_rest(engine, text, text, cancel)
    }

    /// Остаток `text` фразы `whole`, начало которой код уже сделал.
    pub(crate) fn ask_rest(
        &mut self,
        engine: &mut Engine,
        whole: &str,
        text: &str,
        cancel: &CancelToken,
    ) -> Asked {
        self.ask_with(engine, whole, text, cancel, None)
    }

    #[cfg(any(windows, test))]
    /// Учебное задание `text` тем же путём, что и просьба хозяина.
    pub(crate) fn ask_drill(
        &mut self,
        engine: &mut Engine,
        text: &str,
        drill: Drill<'_>,
        cancel: &CancelToken,
    ) -> Asked {
        self.ask_with(engine, text, text, cancel, Some(drill))
    }

    /// Просьбу исполнил код или навык: мозг узнаёт о ней, а «забудь» доходит и до него.
    pub(crate) fn done_without(&mut self, phrase: &str, events: &[alfred_domain::TurnEvent]) {
        self.inner.done_without(phrase, events);
        self.forget_if_asked(events);
    }

    /// В ходе было «забудь»: стереть и живой разговор мозга.
    pub(crate) fn forget_if_asked(&mut self, events: &[alfred_domain::TurnEvent]) {
        use alfred_domain::{ActionKind, TurnEvent};
        let forget = |e: &TurnEvent| {
            matches!(
                e,
                TurnEvent::Intent {
                    kind: ActionKind::Forget { .. },
                    ..
                }
            )
        };
        if events.iter().any(forget) {
            self.inner.forget_talk();
        }
    }

    /// Фраза умения, которое мозг узнал в словах хозяина: её исполняет код. Во время неё мозг
    /// умений не зовёт.
    pub(crate) fn take_own(&mut self) -> Option<Box<str>> {
        let phrase = self.own.pop_front();
        self.own_runs = phrase.is_some();
        phrase
    }

    /// Что сказать хозяину о памяти после этого хода.
    pub(crate) fn take_notice(&mut self) -> Option<&'static str> {
        self.inner.take_notice()
    }

    /// Поднять мозг заранее, пока открывается окно или ещё нет первой просьбы.
    pub(crate) fn warm(&mut self) {
        self.inner.warm();
    }

    fn ask_with(
        &mut self,
        engine: &mut Engine,
        whole: &str,
        text: &str,
        cancel: &CancelToken,
        mut drill: Option<Drill<'_>>,
    ) -> Asked {
        let said = TurnReply::half_done(whole, text);
        // Свежий экран собирается, только когда фраза уходит мозгу заново (не при спекуляции).
        // Учебное задание незаконченных дел хозяина не продолжает и своих не оставляет.
        let real = drill.is_none();
        let resume = real.then(|| engine.checkpoint_resume(text)).flatten();
        // Мозгу просьба с пояснением, памяти и навыкам только слова хозяина.
        let words = resume.as_ref().map_or(text, |r| r.words.as_str());
        let text = resume.as_ref().map_or(text, |r| r.request.as_str());
        let ask = resume.as_ref().map_or(&*said, |r| r.request.as_str());
        if real && resume.is_none() {
            engine.think_ahead(text);
        }
        // Экран урока собирается заранее: не свой лист впереди, и мозгу не уходит ничего.
        let mut practice = None;
        if let Some(d) = &mut drill {
            if !d.may_look() {
                return Asked::Unavailable(None);
            }
            let mut built = engine.lesson_screen_for(text);
            if !d.may_look() {
                return Asked::Unavailable(None);
            }
            built.full.push_str(&d.note);
            built.image = d.shot.take().map(Into::into);
            practice = Some(alfred_run::screen_text(built));
        }
        let mut screen = || {
            if practice.is_some() {
                return practice.take();
            }
            let built = match &resume {
                Some(r) => engine.screen_context_resume(r),
                None => engine.screen_context_for(text),
            };
            Some(alfred_run::screen_text(built))
        };
        if self.inner.prepare_with(ask, &mut screen).is_err() {
            engine.forget_ahead();
            self.inner.note(words, None);
            return Asked::Unavailable(Some("Мозг недоступен: ни один провайдер не отвечает."));
        }
        engine.draft_ahead();
        self.tell_who_leads();
        let mut rounds = self.new_rounds(real);
        let mut refused = Vec::new();
        let (mut outcome, mut plan) =
            self.round(engine, &mut rounds, cancel, drill.as_mut(), &mut refused);
        if real {
            engine.checkpoint_round(words, &rounds, &plan, false);
        }
        // Дело не кончено: мозг смотрит на новый экран и пишет следующие шаги.
        let mut left = None;
        // О скольких отказах мозгу уже сказано и сколько шагов уже в записи пробы.
        let (mut told, mut traced) = (0, 0);
        while plan.more && !cancel.is_cancelled() {
            traced = self.trace(&rounds, traced);
            let mut may_look = || match &mut drill {
                Some(d) => d.may_look(),
                None => true,
            };
            let screen = may_look()
                .then(|| engine.screen_context_round(words, &rounds))
                .flatten()
                .filter(|_| may_look());
            let Some(mut screen) = screen else {
                left = Some(plan.left_to_owner());
                break;
            };
            if let Some(why) = refused.last().filter(|_| refused.len() > told) {
                let _ = write!(screen.full, "\nnot executed {why}. Do it another way.\n");
                told = refused.len();
            }
            if !self.inner.next_round(ask, screen) {
                outcome = BrainOutcome::Failed;
                break;
            }
            let (o, next) = self.round(engine, &mut rounds, cancel, drill.as_mut(), &mut refused);
            outcome = o;
            plan.join(next);
            if real {
                engine.checkpoint_round(words, &rounds, &plan, false);
            }
        }
        self.trace(&rounds, traced);
        let told = Self::ends(engine, &mut rounds, &mut plan, cancel);
        let done = left.is_none()
            && match &outcome {
                BrainOutcome::Finished(s) => !s.is_error,
                // План дописан строкой `done`: ошибки хода после неё уже ничего не меняют.
                other => *other == BrainOutcome::Ended,
            };
        if real {
            engine.deed_waits((ask, words), &rounds);
            engine.checkpoint_round(words, &rounds, &plan, done);
        }
        // Удачный план запоминается навыком: в следующий раз без модели. План продолжения это
        // только хвост дела, навыком он не станет; остаток фразы запоминается под всей фразой.
        self.keep_asked(&mut rounds, cancel);
        if done && resume.is_none() && real && !rounds.named_own() {
            engine.learn_done(whole != text, text, &plan);
        }
        if matches!(
            outcome,
            BrainOutcome::Cancelled | BrainOutcome::DeadlineExceeded
        ) {
            // Хвост недочитанного хода достался бы следующему.
            self.inner.abort_turn();
        }
        self.inner.note(words, done.then_some(&plan));
        Asked::Plan(plan, left.or(failure_note(outcome)).filter(|_| !told))
    }

    /// Круги кончились. Истина: сорвался сам вопрос, всё ли сделано. Итог дела уже есть, и хозяин
    /// слышит его, а не сбой мозга.
    fn ends(
        engine: &Engine,
        rounds: &mut Rounds,
        plan: &mut PlanReply,
        cancel: &CancelToken,
    ) -> bool {
        engine.end_rounds();
        if cancel.is_cancelled() {
            return false;
        }
        let _ = rounds.untold(plan);
        rounds.last_words(plan).is_some()
    }

    /// Свои фразы и рассказ, о которых мозг попросил в этом деле. Отменённое дело фраз не оставляет.
    fn keep_asked(&mut self, rounds: &mut Rounds, cancel: &CancelToken) {
        self.own = std::iter::from_fn(|| rounds.take_own()).collect();
        self.show = rounds.take_show();
        if cancel.is_cancelled() {
            self.own.clear();
        }
    }

    /// Сменилась модель: в окне программы видно, кто ведёт ход.
    fn tell_who_leads(&mut self) {
        let name = self.inner.model_name();
        if self.last.as_deref() != Some(&*name) {
            eprintln!("(мозг ведёт ход: {name})");
            self.last = Some(name);
        }
    }

    /// Начало дела. Во время фразы умения и в уроке мозг умений не зовёт.
    fn new_rounds(&self, real: bool) -> Rounds {
        let rounds = if self.tells {
            Rounds::with_show()
        } else {
            Rounds::default()
        };
        if real && !self.own_runs {
            rounds.with_own()
        } else {
            rounds
        }
    }

    /// Замеру видно и то, что код ответил на строки мозга: без этого причину срыва приходилось угадывать.
    /// `traced` строк уже записано; возвращает, сколько их теперь.
    fn trace(&mut self, rounds: &Rounds, traced: usize) -> usize {
        let Some(heard) = &mut self.heard else {
            return 0;
        };
        let block = rounds.steps_block();
        // Первая строка это заголовок.
        let steps = block.lines().skip(1);
        let told: Vec<&str> = steps.clone().skip(traced).collect();
        let _ = write!(heard, "\n[код: {}]\n", told.join(" | "));
        steps.count()
    }

    /// Один ответ мозга, исполненный построчно; время и токены каждого круга идут в события.
    fn round(
        &mut self,
        engine: &mut Engine,
        rounds: &mut Rounds,
        cancel: &CancelToken,
        drill: Option<&mut Drill<'_>>,
        refused: &mut Vec<String>,
    ) -> (BrainOutcome, PlanReply) {
        let mut chunks = self.inner.chunks(cancel, Vec::new());
        // Длинный макет с самопроверкой идёт дольше минуты; отмена действует как прежде.
        chunks.deadline = std::time::Duration::from_secs(600);
        let heard = &mut self.heard;
        let tapped = chunks.by_ref().inspect(|c| {
            if let Some(h) = heard.as_mut() {
                h.push_str(c);
            }
        });
        let mut plan = match drill {
            None => engine.run_round(tapped, rounds, cancel, &mut |_| {}),
            Some(d) => {
                let gated = Gated {
                    chunks: tapped,
                    gate: &mut *d.gate,
                    names: engine.screen_names(),
                    refused,
                    held: String::new(),
                    over: false,
                };
                engine.run_round(gated, rounds, cancel, &mut |_| {})
            }
        };
        let outcome = chunks.release();
        if let Some(story) = engine.executor().input_story() {
            eprintln!("({story})");
        }
        let judged = engine.take_judged();
        if let Some(heard) = &mut self.heard {
            for event in &judged {
                if let alfred_domain::TurnEvent::Judged { deed, said, ms } = event {
                    let _ = write!(heard, "\n[судья: {deed} - {said:?}, {ms} мс]");
                }
            }
        }
        plan.events.splice(0..0, judged);
        plan.events.insert(0, chunks.round());
        if let BrainOutcome::Finished(stats) = &outcome {
            attach_tokens(&mut plan.events, stats, false);
        }
        (outcome, plan)
    }
}

/// Короткая русская пометка, если ход мозга закончился плохо.
fn failure_note(outcome: BrainOutcome) -> Option<&'static str> {
    match outcome {
        BrainOutcome::Finished(s) if s.is_error => Some(match s.error_kind {
            Some(ErrorKind::RateLimited) => "Мозг упёрся в лимит запросов.",
            Some(ErrorKind::Overloaded) => "Мозг перегружен, попробуйте позже.",
            Some(ErrorKind::Auth) => "Мозг не вошёл в аккаунт.",
            _ => "Мозг ответил ошибкой.",
        }),
        BrainOutcome::Closed | BrainOutcome::Failed => Some("Мозг завершился."),
        BrainOutcome::DeadlineExceeded => Some("Мозг не ответил вовремя."),
        BrainOutcome::Finished(_)
        | BrainOutcome::Ended
        | BrainOutcome::Cancelled
        | BrainOutcome::Running => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::time::Duration;

    use alfred_brains::{Brain as Model, BrainRequest, BrainRouter, ModelError, ModelInfo, Trust};
    use alfred_claude::{BrainEvent, ErrorKind, TurnStats};
    use alfred_run::{Brain as RunBrain, Prepared, StaticPrompt};

    use super::*;

    /// Поддельный мозг: отдаёт заготовленные события и помнит, что его запускали.
    struct Fake {
        name: &'static str,
        trust: Trust,
        events: VecDeque<BrainEvent>,
        started: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl Model for Fake {
        fn start(&mut self, _req: &BrainRequest) -> Result<(), ModelError> {
            self.started
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
        fn next_event(&mut self, _t: Duration) -> Option<BrainEvent> {
            self.events.pop_front()
        }
        fn interrupt(&mut self) {}
        fn info(&self) -> ModelInfo {
            ModelInfo {
                name: self.name.into(),
                trust: self.trust,
                ctx_tokens: 1000,
            }
        }
    }

    type Counter = std::sync::Arc<std::sync::atomic::AtomicUsize>;

    fn fake(
        name: &'static str,
        trust: Trust,
        events: Vec<BrainEvent>,
    ) -> (Box<dyn Model>, Counter) {
        let started = Counter::default();
        let b = Fake {
            name,
            trust,
            events: events.into(),
            started: Counter::clone(&started),
        };
        (Box::new(b), started)
    }

    fn ok(text: &str) -> Vec<BrainEvent> {
        vec![
            BrainEvent::TextDelta(text.into()),
            BrainEvent::Done(TurnStats::default()),
        ]
    }

    fn limited() -> Vec<BrainEvent> {
        vec![BrainEvent::Done(TurnStats {
            is_error: true,
            error_kind: Some(ErrorKind::RateLimited),
            ..TurnStats::default()
        })]
    }

    fn brain(providers: Vec<Box<dyn Model>>) -> RunBrain {
        RunBrain::new(
            Box::new(BrainRouter::new(providers)),
            Box::new(StaticPrompt::new("sys")),
            &TurnConfig::default(),
        )
    }

    fn run(b: &mut RunBrain, text: &str) -> (String, BrainOutcome) {
        let cancel = CancelToken::new();
        assert!(matches!(b.prepare(text), Ok(Prepared::Sent)));
        let mut chunks = b.chunks(&cancel, Vec::new());
        let got: String = chunks.by_ref().map(|c| c.to_string()).collect();
        (got, chunks.finish())
    }

    #[test]
    fn first_backend_in_order_answers_and_others_stay_idle() {
        let (claude, c1) = fake("claude", Trust::Subscription, ok("say a\n"));
        let (codex, c2) = fake("codex", Trust::Subscription, ok("say b\n"));
        let mut b = brain(vec![claude, codex]);
        let (text, _) = run(&mut b, "привет");
        assert_eq!(text, "say a\n");
        assert_eq!(&*b.model_name(), "claude");
        assert_eq!(c1.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(c2.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    #[test]
    fn limit_before_text_falls_through_claude_codex_openai_in_order() {
        let (claude, _) = fake("claude", Trust::Subscription, limited());
        let (codex, _) = fake("codex", Trust::Subscription, limited());
        let (free, c3) = fake("openai", Trust::FreeCloud, ok("say c\n"));
        let (paid, c4) = fake("anthropic", Trust::PaidKey, ok("say d\n"));
        let mut b = brain(vec![claude, codex, free, paid]);
        let (text, outcome) = run(&mut b, "привет");
        assert_eq!(text, "say c\n");
        assert!(matches!(outcome, BrainOutcome::Finished(s) if !s.is_error));
        assert_eq!(&*b.model_name(), "openai");
        assert_eq!(c3.load(std::sync::atomic::Ordering::SeqCst), 1);
        // Платный ключ не тронут, пока бесплатное отвечает.
        assert_eq!(c4.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    #[test]
    fn paid_key_is_last_resort() {
        let (free, _) = fake("openai", Trust::FreeCloud, limited());
        let (paid, c) = fake("anthropic", Trust::PaidKey, ok("say d\n"));
        let mut b = brain(vec![free, paid]);
        let (text, _) = run(&mut b, "привет");
        assert_eq!(text, "say d\n");
        assert_eq!(c.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn no_providers_is_an_error_not_a_hang() {
        let mut b = brain(Vec::new());
        assert!(b.prepare("привет").is_err());
    }

    /// Мозг, который запоминает, что ему прислали, и отвечает заданным планом.
    struct Recorder {
        trust: Trust,
        plan: &'static str,
        seen: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
        queue: VecDeque<BrainEvent>,
    }

    impl Model for Recorder {
        fn start(&mut self, req: &BrainRequest) -> Result<(), ModelError> {
            self.seen
                .lock()
                .unwrap()
                .push(req.for_trust(self.trust).user.clone());
            self.queue = ok(self.plan).into();
            Ok(())
        }
        fn next_event(&mut self, _t: Duration) -> Option<BrainEvent> {
            self.queue.pop_front()
        }
        fn interrupt(&mut self) {}
        fn info(&self) -> ModelInfo {
            ModelInfo {
                name: "rec".into(),
                trust: self.trust,
                ctx_tokens: 1000,
            }
        }
    }

    type Seen = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

    /// Мозг, у которого на каждый вопрос свой план.
    struct Script {
        plans: VecDeque<String>,
        seen: Seen,
        queue: VecDeque<BrainEvent>,
    }

    impl Model for Script {
        fn start(&mut self, req: &BrainRequest) -> Result<(), ModelError> {
            self.seen.lock().unwrap().push(req.user.clone());
            self.queue = ok(&self.plans.pop_front().unwrap_or_default()).into();
            Ok(())
        }
        fn next_event(&mut self, _t: Duration) -> Option<BrainEvent> {
            self.queue.pop_front()
        }
        fn interrupt(&mut self) {}
        fn info(&self) -> ModelInfo {
            ModelInfo {
                name: "прежний".into(),
                trust: Trust::Subscription,
                ctx_tokens: 1000,
            }
        }
    }

    fn ask_rig(trust: Trust, plan: &'static str) -> (Brain, Engine, Seen) {
        use alfred_turn::{FakeSettings, MemoryIntentLog, SkillBook};
        let seen = Seen::default();
        let model = Recorder {
            trust,
            plan,
            seen: Seen::clone(&seen),
            queue: VecDeque::new(),
        };
        let brain = Brain {
            inner: brain(vec![Box::new(model)]),
            last: None,
            heard: None,
            own: VecDeque::new(),
            own_runs: false,
            tells: false,
            show: None,
        };
        let desk = CliDesktop::fake();
        #[allow(irrefutable_let_patterns)]
        if let CliDesktop::Fake(d) = &desk {
            let w = d.add_window(alfred_domain::AppId::new("notepad").unwrap());
            d.set_foreground(w);
            d.set_title(w, "Секретная переписка — Блокнот");
        }
        let engine = TurnEngine::new(
            desk,
            SystemClock::new(),
            CliLog::Memory(MemoryIntentLog::new()),
            TurnConfig::default(),
        )
        .with_settings(std::sync::Arc::new(FakeSettings::new()))
        .with_skills(SkillBook::in_memory());
        (brain, engine, seen)
    }

    #[test]
    fn brain_gets_the_screen_block_then_the_plan_becomes_a_skill_and_the_model_is_skipped() {
        let (mut b, mut engine, seen) = ask_rig(Trust::Subscription, "set dark on\nsay Готово.\n");
        let cancel = CancelToken::new();
        let phrase = "сделай потемнее вокруг";
        let Asked::Plan(plan, _) = b.ask(&mut engine, phrase, &cancel) else {
            panic!("мозг не ответил");
        };
        assert!(
            plan.text.contains("тём") || !plan.text.is_empty(),
            "{}",
            plan.text
        );
        {
            let seen = seen.lock().unwrap();
            assert_eq!(seen.len(), 1);
            assert!(seen[0].contains("<<<экран") && seen[0].contains("программа: notepad"));
            assert!(seen[0].contains("Секретная переписка"), "{}", seen[0]);
            assert!(seen[0].ends_with(phrase), "{}", seen[0]);
        }
        assert_eq!(engine.skills_len(), 1);
        // Похожая фраза: выученный навык, мозг не трогается.
        let run = engine.run_skill("сделай потемней вокруг", &cancel);
        assert!(matches!(run, alfred_turn::SkillRun::Done(_)), "{run:?}");
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    /// Мозг оборвался посреди ответа: запасной ведёт дело дальше, а сделанное не повторяется.
    #[test]
    fn a_spare_brain_goes_on_and_does_nothing_twice() {
        const LINE: &str = "type Уважаемый Иван Петрович, отчёт готов\n";
        const END: &str = "say Готово.\n";
        let cases = [
            // Недописанной строки в окне нет, запасной печатает её целиком сам.
            (
                LINE[..LINE.len() - 9].to_owned(),
                vec![format!("{LINE}{END}")],
            ),
            // Строка уже в окне: ответ запасного на тот же вопрос не исполняется, он идёт дальше с
            // нового экрана.
            (
                format!("{LINE}say Го"),
                vec![format!("{LINE}{END}"), END.to_owned()],
            ),
        ];
        for (cut, plans) in cases {
            let (_, mut engine, _) = ask_rig(Trust::Subscription, "");
            let cut = BrainEvent::TextDelta(cut);
            let events = [vec![cut], limited()].concat();
            let (first, _) = fake("новый", Trust::Subscription, events);
            let (seen, rounds) = (Seen::default(), plans.len());
            let spare = Script {
                plans: plans.into(),
                seen: Seen::clone(&seen),
                queue: VecDeque::new(),
            };
            let mut b = Brain::from_inner(brain(vec![first, Box::new(spare)]));
            let phrase = "напиши Ивану Петровичу, что отчёт готов";
            let asked = b.ask(&mut engine, phrase, &CancelToken::new());
            assert!(matches!(asked, Asked::Plan(_, None)));
            let typed = engine.executor().desktop().typed();
            assert_eq!(typed, ["Уважаемый Иван Петрович, отчёт готов".into()]);
            let seen = seen.lock().unwrap();
            assert_eq!(seen.len(), rounds);
            let done = "type Уважаемый Иван Петрович, отчёт готов - ";
            assert!(rounds == 1 || seen[1].contains(done), "{seen:?}");
        }
    }

    /// Мозг, который после своих планов срывается: не берёт следующий вопрос или кончает его ошибкой.
    struct Falls {
        plans: VecDeque<&'static str>,
        last: Option<Vec<BrainEvent>>,
        queue: VecDeque<BrainEvent>,
    }

    impl Model for Falls {
        fn start(&mut self, _req: &BrainRequest) -> Result<(), ModelError> {
            let last = || self.last.take().ok_or(ModelError::NoProvider);
            self.queue = self
                .plans
                .pop_front()
                .map_or_else(last, |p| Ok(ok(p)))?
                .into();
            Ok(())
        }
        fn next_event(&mut self, _t: Duration) -> Option<BrainEvent> {
            self.queue.pop_front()
        }
        fn interrupt(&mut self) {}
        fn info(&self) -> ModelInfo {
            ModelInfo {
                name: "срывается".into(),
                trust: Trust::Subscription,
                ctx_tokens: 1000,
            }
        }
    }

    /// Строка пропала, мозг кончил дело, и код спросил его, всё ли сделано. Ответа не будет: хозяин
    /// слышит готовый итог один раз, а не «Мозг завершился».
    #[test]
    fn ready_words_are_heard_when_the_question_itself_fails() {
        let cut = [vec![BrainEvent::TextDelta("say Го".into())], limited()].concat();
        let mut heard = Vec::new();
        // Чем кончился вопрос и сколько раз мозгу ещё показали экран.
        for (case, last, looks) in [
            ("вопрос не взят", None, usize::MAX),
            ("окно занял хозяин", None, 4),
            ("ошибка вместо ответа", Some(limited()), usize::MAX),
            ("ответ оборван", Some(cut), usize::MAX),
        ] {
            let (_, mut engine, _) = ask_rig(Trust::Subscription, "");
            let model = Falls {
                plans: ["key ctrl+w\n", "say Заметка на месте.\ndone\n"].into(),
                last,
                queue: VecDeque::new(),
            };
            let mut b = Brain::from_inner(brain(vec![Box::new(model)]));
            let mut left = looks;
            let mut gate = |ask: Ask<'_>| match ask {
                Ask::Screen if left == 0 => Gate::Stop,
                Ask::Screen => {
                    left -= 1;
                    Gate::Go
                }
                Ask::Line(_) => Gate::Go,
            };
            let drill = Drill {
                gate: &mut gate,
                note: String::new(),
                shot: None,
            };
            let asked = b.ask_drill(&mut engine, "запиши заметку", drill, &CancelToken::new());
            let Asked::Plan(plan, note) = asked else {
                panic!("{case}: мозг не ответил");
            };
            heard.push((plan.text, note));
        }
        let unseen = "Заметка на месте. Не смог проверить, что получилось, посмотрите сами.";
        let once = (unseen.to_owned(), None);
        assert_eq!(heard, vec![once; 4]);
    }

    #[test]
    fn free_cloud_never_sees_titles_or_names() {
        let (mut b, mut engine, seen) = ask_rig(Trust::FreeCloud, "say Готово.\n");
        let cancel = CancelToken::new();
        let _ = b.ask(&mut engine, "что на экране", &cancel);
        let seen = seen.lock().unwrap();
        assert!(seen[0].contains("<<<экран"), "{}", seen[0]);
        assert!(
            !seen[0].contains("Секретная") && !seen[0].contains("Блокнот"),
            "{}",
            seen[0]
        );
    }

    #[test]
    fn plan_with_a_say_only_is_not_learned() {
        let (mut b, mut engine, _) = ask_rig(Trust::Subscription, "say Привет.\n");
        let _ = b.ask(&mut engine, "поздоровайся со мной", &CancelToken::new());
        assert_eq!(engine.skills_len(), 0);
    }

    #[test]
    fn failure_notes_are_russian() {
        let s = TurnStats {
            is_error: true,
            error_kind: Some(ErrorKind::Auth),
            ..TurnStats::default()
        };
        assert_eq!(
            failure_note(BrainOutcome::Finished(s)),
            Some("Мозг не вошёл в аккаунт.")
        );
        assert_eq!(failure_note(BrainOutcome::Cancelled), None);
    }
}
