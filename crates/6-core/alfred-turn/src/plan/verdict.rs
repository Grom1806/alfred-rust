//! «Сделал» только с доказательством: что остаётся непроверенным к концу дела, о том честно
//! сказать.
//!
//! Идея NVIDIA NOCA (успех принимается лишь с доказательством): шаг в окне, чей результат руки
//! доказать не могут (нажато, клавиши ушли, текст набран вслепую), считается непроверенным, пока
//! взгляд на окно не ответил `ok` ([`Looked::Ok`](crate::Looked)). Если к последнему кругу дела
//! такие шаги остались, потому что окно нельзя снять (личное) или взгляд ничего не разобрал,
//! хозяину говорится одной фразой, что итог не проверен.
//!
//! Дело в несколько кругов в конце сверяется с самой просьбой: один взгляд на окно со всеми
//! шагами дела ([`TurnEngine::final_check`]), с теми же двумя поправками и теми же запретами, что
//! у взгляда на шаг. Шаги по отдельности могли удаться, а итог не совпасть с тем, что просили. Считается только там, где проверяющий
//! подключён и есть задание хозяина: без них и раньше никто ничего не проверял.

use std::sync::PoisonError;

use alfred_desktop::Desktop;
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, CheckCode, EndedBy, Reversibility,
    TurnEvent, WindowRef,
};
use alfred_exec::{CancelToken, Clock, IntentLog};

use super::check::About;
use super::rounds::UNFINISHED;
use super::step::in_own_window;
use super::steps::Heard;
use super::{Flow, Run};
use crate::check::unproven;
use crate::{TurnEngine, reply};

/// Сколько последних строк шагов показывается итоговому взгляду.
const WHOLE_LINES: usize = 20;

/// С какого числа шагов в окне дело сверяется с просьбой и за один круг. Каждый шаг мог быть
/// доказан, а часть просьбы забыта (23.12: напечатал четыре фамилии из пяти и не отсортировал).
const LONG: usize = 3;

/// Что сказать, если шаги остались без проверки.
pub(crate) const UNVERIFIED: &str = "Не смог проверить, что получилось, посмотрите сами.";

/// Непроверенные шаги одного дела.
#[derive(Debug, Default)]
pub(crate) struct Verdict {
    weak: u32,
    /// Сколько из них сделано после последнего экрана, который видел мозг.
    fresh: u32,
    /// Те из них, которых не вернуть (отправка, оплата, удаление): о них мозг спрашивают иначе.
    gone: Vec<Box<str>>,
    /// Были ли в деле шаги без доказательства рук.
    unsure: bool,
    /// Взгляд этого круга уже сверял дело с просьбой.
    compared: bool,
    /// Окно и последнее действие среди шагов в окне; строки этих шагов.
    last: Option<(WindowRef, ActionId)>,
    lines: Vec<Box<str>>,
    /// Последнее действие дела, даже неудачное.
    tried: Option<ActionId>,
    /// Хозяину уже сказано, что не вышло: вторая фраза о том же только запутает.
    told: bool,
}

impl Verdict {
    /// Шаг сделан, но руки результат не доказали и он ждёт взгляда.
    pub(crate) const fn weak_step(&mut self) {
        self.weak += 1;
        self.fresh += 1;
        self.unsure = true;
    }

    /// Окно снять нельзя, но мозг видел его сам, новым экраном: что было до того экрана, проверено.
    pub(crate) fn seen_by_brain(&mut self) {
        if self.fresh == 0 {
            self.verified();
        }
    }

    /// Остались ли шаги, которых никто не видел.
    pub(super) const fn is_weak(&self) -> bool {
        self.weak > 0
    }

    /// Строки недоказанных шагов, которых не вернуть; пусто, если таких нет.
    pub(super) fn gone_names(&self) -> String {
        let gone = self.gone.iter().filter(|_| self.is_weak());
        let names: Vec<String> = gone.map(|line| format!("`{line}`")).collect();
        names.join(", ")
    }

    /// Всё, что было до сих пор, мозг увидит сам и сам скажет, что вышло.
    pub(super) fn settle(&mut self) {
        self.verified();
        self.unsure = false;
    }

    /// Итоговый взгляд впереди: пока он не ответил `ok`, недоказанное остаётся недоказанным.
    const fn awaits_look(&mut self) {
        if self.unsure {
            self.weak += 1;
        }
    }

    /// Новый круг: дело снова не сверено.
    pub(crate) const fn new_round(&mut self) {
        self.compared = false;
        self.fresh = 0;
    }

    /// Дело сверено с просьбой.
    pub(super) const fn compare(&mut self) {
        self.compared = true;
    }

    /// Стоит ли сверять дело с просьбой: шагов в окне несколько и в этом круге ещё не смотрели.
    pub(crate) fn is_long(&self) -> bool {
        self.lines.len() >= LONG
    }

    /// Шаг в окне, исполненный и записанный для итогового взгляда.
    pub(crate) fn record(&mut self, window: WindowRef, action: ActionId, line: &str) {
        self.last = Some((window, action));
        self.lines.push(line.trim().into());
    }

    /// Всё дело для итогового взгляда: окно, последнее действие и строки шагов. `front`: окно
    /// впереди, если в деле что-то пропало; оно годится, когда в окнах ничего не вышло.
    pub(crate) fn whole(&self, front: Option<WindowRef>) -> Option<(WindowRef, ActionId, String)> {
        if self.compared {
            return None;
        }
        let (window, action) = self.last.or_else(|| front.zip(self.tried))?;
        let from = self.lines.len().saturating_sub(WHOLE_LINES);
        Some((window, action, self.lines[from..].join("\n")))
    }

    /// О провале сказано вслух.
    pub(crate) fn told(&mut self) {
        self.told = true;
        self.verified();
    }

    pub(crate) const fn is_told(&self) -> bool {
        self.told
    }

    /// Взгляд ответил `ok`, поправка доказана руками или о провале уже сказано.
    pub(crate) fn verified(&mut self) {
        self.weak = 0;
        self.gone.clear();
    }

    /// Круг кончился. Если дело кончено и непроверенное осталось, сказать об этом один раз.
    pub(crate) fn close(&mut self, more: bool, asked: bool) -> Option<&'static str> {
        if more || asked || self.weak == 0 {
            return None;
        }
        self.weak = 0;
        Some(UNVERIFIED)
    }
}

impl Run<'_> {
    /// Шаг в окне без доказательства рук: ждёт взгляда.
    pub(super) fn weak_step(&mut self) {
        if let Some(r) = self.rounds.as_mut() {
            r.verdict().weak_step();
        }
    }

    /// Любой удавшийся шаг в окне войдёт в итоговый взгляд.
    pub(super) fn record_step(&mut self, req: &ActionRequest, outcome: &ActionOutcome, line: &str) {
        if let Some(r) = self.rounds.as_mut() {
            let verdict = r.verdict();
            verdict.tried = Some(req.id);
            if unproven(&req.kind, outcome).is_some()
                && req.kind.reversibility() != Reversibility::Reversible
            {
                verdict.gone.push(line.trim().into());
            }
        }
        let (ActionOutcome::Done { evidence } | ActionOutcome::AlreadyDone { evidence }) = outcome
        else {
            return;
        };
        if evidence.window != WindowRef::NONE
            && in_own_window(&req.kind)
            && let Some(r) = self.rounds.as_mut()
        {
            r.verdict().record(evidence.window, req.id, line);
        }
    }

    /// Накопленные шаги записаны для итогового взгляда, и придётся он на то же окно.
    pub(super) fn final_sees_group(&mut self) -> bool {
        let window = self.group.window();
        self.rounds
            .as_mut()
            .is_some_and(|r| r.verdict().last.map(|(w, _)| w) == window)
    }

    /// Последний удавшийся шаг внутри окна и само это окно.
    pub(super) fn last_in_window(&self) -> Option<(WindowRef, ActionId)> {
        let inside = |id: ActionId| {
            self.events.iter().any(|e| {
                matches!(e, TurnEvent::Intent { action, kind, .. }
                    if *action == id && in_own_window(kind))
            })
        };
        self.events.iter().rev().find_map(|e| match e {
            TurnEvent::Outcome {
                action,
                outcome: ActionOutcome::Done { evidence } | ActionOutcome::AlreadyDone { evidence },
            } if evidence.window != WindowRef::NONE && inside(*action) => {
                Some((evidence.window, *action))
            }
            _ => None,
        })
    }

    /// Похоже ли по этому кругу, что дело кончено: всё вышло, и было что-то введено или выбрано.
    /// После одних нажатий оно почти всегда идёт дальше (записи с ПК 23.12: 19 раз из 22). Круг, где
    /// мозг только смотрел, ничего не меняет.
    fn ripens(&mut self) -> bool {
        let failed = self.events.iter().any(|e| match e {
            TurnEvent::Outcome { outcome, .. } => !outcome.is_success(),
            TurnEvent::Checked { code, .. } => !code.is_good(),
            TurnEvent::NotUnderstood { .. } => true,
            _ => false,
        });
        let steps = self.events.iter().filter_map(|e| match e {
            TurnEvent::Intent { kind, .. } if !matches!(kind, ActionKind::LookImage) => Some(kind),
            _ => None,
        });
        // Был ли хоть один шаг и ввёл ли хоть один из них что-то.
        let filled = steps.map(fills).reduce(|a, b| a || b);
        let rounds = self.rounds.as_mut();
        rounds.is_some_and(|r| r.ripens(filled, failed))
    }

    /// Код сверил дело сам: в журнал идёт только итог.
    pub(super) fn checked(&mut self, code: CheckCode) {
        let tried = self.rounds.as_mut().and_then(|r| r.verdict().tried);
        if let Some(action) = tried {
            self.events.push(TurnEvent::Checked { action, code });
        }
    }

    /// Вышло ли в этом деле хоть что-то внутри окна.
    pub(super) fn touched_window(&mut self) -> bool {
        self.rounds
            .as_mut()
            .is_some_and(|r| r.verdict().last.is_some())
    }

    /// О провале шага уже сказано хозяину.
    pub(super) fn told(&mut self) {
        if let Some(r) = self.rounds.as_mut() {
            r.verdict().told();
        }
    }

    pub(super) fn is_told(&mut self) -> bool {
        self.rounds.as_mut().is_some_and(|r| r.verdict().is_told())
    }

    pub(super) fn verified(&mut self) {
        if let Some(r) = self.rounds.as_mut() {
            r.verdict().verified();
        }
    }

    /// Конец круга: честная приписка к итогу. `open`: дело не остановили и ответа хозяина не ждут.
    pub(super) fn close_verdict(&mut self, open: bool) {
        if open && !self.more {
            self.own_lost();
        }
        let (more, asked) = (self.more, self.pending.is_some());
        let note = self
            .rounds
            .as_mut()
            .and_then(|r| r.verdict().close(more, asked));
        if let Some(note) = note {
            self.own_up(note);
        }
    }
}

/// Шаг, который оставляет в окне просимое: текст, значение, выбор.
const fn fills(kind: &ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::TypeText { .. }
            | ActionKind::EditText { .. }
            | ActionKind::SetValue { .. }
            | ActionKind::Select { .. }
            | ActionKind::Toggle { .. }
    )
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Мозг сейчас посмотрит на экран сам и, похоже, скажет, что всё готово: взгляд на всё дело
    /// начинается сразу, пока мозг думает (по записям 1,3-2 с). Дело пошло дальше: этот взгляд
    /// пропадает, и в конце будет новый.
    pub(super) fn look_ahead(&self, run: &mut Run<'_>) {
        let ripe = run.ripens();
        // Названное мозгом код сверит сам и быстрее.
        let idle = !ripe || !run.more || run.has_needs();
        let asked = run.rounds.as_ref().is_some_and(|r| r.doubted());
        if idle || asked || run.on_site() || run.in_debt() || self.check_task.is_empty() {
            return;
        }
        let whole = run.rounds.as_mut().and_then(|r| r.verdict().whole(None));
        if let Some((window, _, steps)) = whole
            && let Some(check) = &self.check
            && self.exec.capture_allowed(window)
        {
            check
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .look_ahead(window, &self.check_task, &steps);
        }
    }

    /// Текст ушёл, а руки его в поле не увидели: его должен увидеть итоговый взгляд.
    pub(super) fn record_unseen(
        &self,
        req: &ActionRequest,
        outcome: &ActionOutcome,
        line: &str,
        run: &mut Run<'_>,
    ) {
        let typing = matches!(
            req.kind,
            ActionKind::TypeText { .. } | ActionKind::EditText { .. }
        );
        if typing
            && *outcome == ActionOutcome::Unknown
            && self.check.is_some()
            && !self.check_task.is_empty()
            && let Ok(Some(front)) = self.exec.desktop().foreground()
            && let Some(r) = run.rounds.as_mut()
        {
            r.verdict().weak_step();
            r.verdict().record(front, req.id, line);
        }
    }

    /// Последний круг дела из нескольких: один взгляд на окно со всеми шагами дела против
    /// просьбы хозяина. Одно-круговое дело уже смотрели в конце плана, тем же взглядом.
    ///
    /// Не смотрит, если дело оборвано (отказ, стоп, хозяин вернулся) или о провале уже сказано.
    pub(super) fn final_check(&self, cancel: &CancelToken, run: &mut Run<'_>, ended: bool) -> Flow {
        if !ended || cancel.is_cancelled() {
            return Flow::Go;
        }
        let Some((window, action, steps)) = self.last_look(run) else {
            return Flow::Go;
        };
        // Пока взгляд не ответил `ok`, итог не проверен: слепой взгляд оставляет приписку.
        if let Some(r) = run.rounds.as_mut() {
            r.verdict().awaits_look();
        }
        self.self_check(window, action, &steps, About::Task, cancel, run)
    }

    /// Окно, последнее действие и шаги для итогового взгляда, если дело на этом кончится.
    fn last_look(&self, run: &mut Run<'_>) -> Option<(WindowRef, ActionId, String)> {
        // Рассказа на экране ещё нет, и взгляд назвал бы дело незаконченным.
        if run.more
            || run.wants_show()
            || run.wants_own()
            || run.pending.is_some()
            || run.is_told()
            || run.confirmed()
            || self.exec.owner_took_over()
        {
            return None;
        }
        // Пропавший шаг за сделанный не сходит, пока взгляд не увидит просимое: смотрим, даже если
        // в окнах не вышло ничего.
        let owes = run.in_debt();
        let front = owes.then(|| self.plain_front()).flatten();
        run.rounds
            .as_mut()
            .filter(|r| owes || r.is_long())
            .and_then(|r| r.verdict().whole(front))
    }

    /// Накопленные шаги увидит итоговый взгляд, если дело на этом кончится: отдельный им не нужен.
    pub(super) fn sees_group_later(&self, run: &mut Run<'_>) -> bool {
        let Some(window) = run.group.window() else {
            return false;
        };
        self.check.is_some()
            && !self.check_task.is_empty()
            && self.last_look(run).is_some_and(|(last, ..)| last == window)
    }

    /// Просимого на экране ещё нет: мозг продолжает дело по новому экрану и знает, чего взгляду не
    /// хватило (`lacks`), а если продолжать нельзя, хозяин слышит, что сделано не всё.
    pub(super) fn not_all(&self, lacks: &str, run: &mut Run<'_>) -> Flow {
        if !self.hand_back(UNFINISHED, Heard::lacks(lacks), run) {
            run.not_whole(reply::NOT_ALL);
        }
        run.stop_for(EndedBy::Check)
    }

    /// Вернуть дело мозгу с новым экраном и причиной `why`. Ложь: продолжать нельзя.
    pub(super) fn hand_back(&self, why: &str, heard: Option<Heard>, run: &mut Run<'_>) -> bool {
        let allowed = self.may_go_on();
        let rounds = run.rounds.as_mut();
        let goes = rounds.is_some_and(|r| r.go_on(allowed, why, heard));
        run.more |= goes;
        goes
    }
}
