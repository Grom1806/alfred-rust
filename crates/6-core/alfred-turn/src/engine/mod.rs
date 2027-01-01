//! Движок хода: один путь для финальной фразы.

use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use alfred_app_maps::MapStore;
use alfred_desktop::{Desktop, UiHands};
use alfred_domain::{
    ActionKind, ActionRequest, AppCmd, DenyReason, IdGen, NotUnderstoodCause, Origin,
    PolicyDecision, Stage, TabPlace, TurnEvent, TurnId, WaitOp, WaitUntil, WebTabOp, WindowRef,
};
use alfred_exec::{
    CancelToken, Clock, Executor, FileHands, ForeignText, IntentLog, MemoryHands, OpensLetter,
    SystemSettings, TaskHands, WebHands,
};
use alfred_intent::{AppListing, Parser};
use alfred_policy::{Around, Policy};

use crate::FinalMode;
use crate::early::{self, EarlyState};
use crate::marks::Marker;
use crate::my_data::MineStep;
use crate::provenance::{
    Front, Nearby, asked_after, deed_after, from_owner, keeps_in, said_or_shown, shows_his_file,
};
use crate::reply;
use crate::smart::{PageAsked, Stuck};
use crate::{TurnConfig, TurnInput, TurnReply};

/// Сколько первая фраза ждёт первый индекс программ, если кэша на диске нет.
const APPS_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// Движок хода: владеет защитой, каталогом, исполнителем и состоянием раннего старта.
pub struct TurnEngine<D, C, L> {
    pub(crate) policy: Policy,
    pub(crate) parser: Parser,
    pub(crate) exec: Executor<D, C, L>,
    pub(crate) ids: IdGen,
    pub(crate) cfg: TurnConfig,
    pub(crate) early: EarlyState,
    /// Новые программы из индекса установленных: применяются на границе хода.
    app_updates: Option<Receiver<Vec<AppListing>>>,
    /// Индекса программ ещё не было ни разу: первая фраза дожидается его, а не отвечает «не понял».
    apps_pending: bool,
    /// Контекст экрана и выученные навыки.
    pub(crate) smart: crate::smart::Smart,
    pub(crate) lived: crate::experience::Lived,
    /// Страницы, которые хозяин велел запомнить.
    pub(crate) kept: crate::pages::Kept,
    /// Самопроверка шагов по снимку окна; без неё движок работает как раньше.
    pub(crate) check: Option<std::sync::Mutex<Box<dyn crate::StepCheck>>>,
    /// Кто решает по одним словам хозяина, просил ли он о шаге сам ([`crate::judge`]).
    pub(crate) judge: Option<std::sync::Mutex<crate::judge::Judge>>,
    /// Фраза хозяина текущего задания: без неё окна не снимаются.
    pub(crate) check_task: String,
    /// Прошлая просьба, если нынешняя может быть ответом на слова мозга о ней.
    pub(crate) answered: Option<crate::last_word::Answered>,
    /// Программа прошлого дела: «замени второй пункт» после него говорится о ней.
    pub(crate) worked_in: Option<alfred_domain::AppId>,
    /// Программа, которую хозяин велел открыть в этой просьбе («открой X и …»), и открылась ли она.
    pub(crate) told: Option<(alfred_domain::AppId, bool)>,
    /// Задание пришло издалека (Телеграм): шаги мозга и навыка защищаются так же, как сами слова.
    pub(crate) remote_task: bool,
    /// Что из просьбы хозяин велел сделать позже: до новой фразы этого не трогает и мозг.
    pub(crate) later: crate::later::Later,
    /// Начало отсчёта для `Instant`, который требует защита (часы исполнителя дают `Duration`).
    base: Instant,
    /// Вопрос, ждущий «да»: живёт ровно до следующей фразы.
    asked: Option<Asked>,
    /// Найденные программы, о которых ещё не спросили: вопрос за вопросом.
    packs: std::collections::VecDeque<alfred_exec::Offered>,
    /// Где лежит таблица защиты; сама таблица у `policy`.
    pub(crate) safety: crate::safety_cmd::Table,
    /// Оборванное долгое дело: «продолжи» возвращает мозгу список сделанного.
    pub(crate) checkpoint: std::sync::Mutex<crate::checkpoint::Store>,
    /// Последнее дело: к нему относится «нет, не так, а вот так».
    pub(crate) amend: crate::amend::Amend,
    /// Картина к ответу кода этого хода (см. [`TurnEngine::take_picture`]).
    picture: Vec<String>,
    /// Вся просьба, остаток которой пошёл после «да» (см. [`TurnEngine::whole`]).
    resumed: Option<String>,
    /// Дело, которое мозг доделает после «да» (см. [`TurnEngine::deed_waits`]).
    pub(crate) agreed: Option<crate::Resume>,
    /// См. [`TurnEngine::own_was_alone`].
    pub(crate) own_alone: std::cell::Cell<bool>,
    /// Листки программ и запись идущего дела.
    pub(crate) leaves: crate::leaves::Board,
    /// Коды из писем, о которых спросили «Вставить?», и до каких пор ждём ответа.
    pub(crate) code: Option<(Vec<alfred_pocket::CodeOffer>, Instant)>,
}

/// Сколько вопрос «Скажите „да“» ждёт ответа.
pub(crate) const CONSENT_TTL: Duration = Duration::from_secs(30);
/// То же, когда до ответа ещё звучат имена файлов.
const NAMES_TTL: Duration = Duration::from_secs(90);

/// Заданный хозяину вопрос: действие, срок и окно впереди на момент вопроса.
pub(crate) struct Asked {
    req: ActionRequest,
    until: Instant,
    front: Option<WindowRef>,
    /// Что хозяин просил дальше той же фразой: «установи OBS и открой Телеграм».
    rest: Option<Rest>,
    /// Дело мозга, которое на этом вопросе остановилось.
    deed: Option<Box<after_yes::Deed>>,
    /// Снимок, по которому названа точка: без него «да» нажать нечего.
    shot: Option<Box<alfred_exec::Shot>>,
    /// Сайт, на который спросили вписать данные хозяина: «да» только о нём.
    fill: Option<alfred_pocket::Site>,
}

/// Остаток просьбы `text` и вся она: «его» в остатке понятно только из начала.
#[derive(Clone)]
struct Rest {
    whole: String,
    text: String,
}

/// Накопитель итога фразы: ответ по частям, хвост и вопрос о согласии.
#[derive(Default)]
struct Chain {
    text: String,
    tail: Option<String>,
    pending: Option<ActionRequest>,
    /// Изложение прочитанной страницы (чужой текст, только для голоса).
    page: Option<ForeignText>,
}

impl Chain {
    /// Дописать фразу ответа через пробел.
    fn say(&mut self, part: &str) {
        if !self.text.is_empty() {
            self.text.push(' ');
        }
        self.text.push_str(part);
    }
}

const fn is_close(kind: &ActionKind) -> bool {
    matches!(kind, ActionKind::CloseApp { .. })
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Первого индекса программ нет (нет кэша на диске): первая фраза подождёт его.
    #[must_use]
    pub const fn with_apps_pending(mut self, pending: bool) -> Self {
        self.apps_pending = pending;
        self
    }

    /// Забрать картину к ответу последней фразы: строки языка живого показа по настоящим числам
    /// и именам. Пусто: ответ идёт только словами.
    pub fn take_picture(&mut self) -> Vec<String> {
        std::mem::take(&mut self.picture)
    }

    /// Просьба, к которой относится ответ на `said`: после «да» с остатком это вся прежняя фраза.
    /// Мозгу нужна она: по одному «да» не понять, кого «закрой его».
    #[must_use]
    pub fn whole(&self, said: &str) -> String {
        self.resumed.as_deref().unwrap_or(said).to_owned()
    }

    /// Каталог программ: слова и названия для ответов.
    pub const fn catalog(&self) -> &alfred_intent::AppCatalog {
        self.parser.catalog()
    }

    /// Исполнитель (для проверок и журнала).
    pub const fn executor(&self) -> &Executor<D, C, L> {
        &self.exec
    }

    /// Защита (смена уровня, согласия).
    pub const fn policy_mut(&mut self) -> &mut Policy {
        &mut self.policy
    }

    /// Разобрать действия, начатые до сбоя, без повторного запуска.
    pub fn recover(&self) -> Vec<TurnEvent> {
        self.exec
            .recover()
            .into_iter()
            .map(|(req, outcome)| TurnEvent::Outcome {
                action: req.id,
                outcome,
            })
            .collect()
    }

    /// Момент «сейчас» для защиты: начало отсчёта плюс часы исполнителя.
    pub(crate) fn now(&self) -> Instant {
        self.base
            .checked_add(self.exec.clock().now())
            .unwrap_or(self.base)
    }

    /// Решение защиты по просьбе.
    pub(crate) fn decide(&self, req: &ActionRequest) -> PolicyDecision {
        self.decide_as(req, false)
    }

    /// То же. `asked`: о шаге просил сам хозяин, это уже выяснено ([`crate::judge`]).
    pub(crate) fn decide_as(&self, req: &ActionRequest, asked: bool) -> PolicyDecision {
        let model = matches!(req.origin, Origin::Model { .. });
        if self.later.forbids(&req.kind, !model) {
            return PolicyDecision::Deny(DenyReason::PutOff);
        }
        // Отчёт о переписке мозг только рассказывает.
        if model && self.smart.page() == Some(PageAsked::Chats) {
            return PolicyDecision::Deny(DenyReason::ForeignOrigin);
        }
        // Дальше слова мозга могут быть словами чужого письма или чужой страницы.
        let letters = self.exec.only_reading() || self.smart.page() == Some(PageAsked::Letters);
        let read = letters || self.smart.page() == Some(PageAsked::Read);
        // Открыть переписку, которую назвал хозяин, это тоже прочитать.
        if read && model {
            match self.exec.opens_letter(&req.kind) {
                OpensLetter::Named => return PolicyDecision::Allow,
                OpensLetter::Which => return PolicyDecision::Deny(DenyReason::WhichChat),
                OpensLetter::No => {}
            }
        }
        // Данные хозяина встают на сайт, только если он сам об этом просил или сказал «да».
        let his = if letters && model {
            MineStep::Other
        } else {
            self.mine_step(req, read)
        };
        if his == MineStep::Ask {
            return PolicyDecision::Ask;
        }
        let after =
            read || self.smart.answers_now() || req.origin == Origin::Model { foreign_seen: true };
        let own;
        let req = if after && model && !self.smart.replays() {
            if self.shows_place(&req.kind) {
                return PolicyDecision::Allow;
            }
            if !asked && his != MineStep::Asked && !self.asked_after(&req.kind, letters) {
                return PolicyDecision::Deny(DenyReason::ForeignOrigin);
            }
            // Об этом просил сам хозяин: дальше правила те же, что и без прочитанного.
            own = ActionRequest {
                origin: Origin::Model {
                    foreign_seen: false,
                },
                ..req.clone()
            };
            &own
        } else {
            req
        };
        let day = match &req.kind {
            ActionKind::Remind { .. } => Some(None),
            ActionKind::RemindAt { day, .. } => Some(Some(*day)),
            ActionKind::Wait { op } => match &**op {
                WaitOp::Start(plan) => Some(match plan.until {
                    WaitUntil::Day { day, .. } => Some(day),
                    _ => None,
                }),
                _ => None,
            },
            _ => None,
        };
        // Поставленное на сегодня вместо пятницы было бы неправдой.
        let settled = model && self.later.day_is_settled();
        if !settled && day.is_some_and(|day| !alfred_intent::day_fits(&self.check_task, day)) {
            return PolicyDecision::Deny(DenyReason::AnotherDay);
        }
        let blind = self.exec.sends_blind(&req.kind);
        // Окно спрашивается только у таких дел: обычное решение остаётся мгновенным.
        let around = Around {
            site: req.kind.deletes_part() && self.in_browser(&req.kind),
            letter: blind
                || model && (self.exec.letter_asks(&req.kind) || self.carries_out(&req.kind)),
        };
        // Мозг и навык пересказывают просьбу хозяина: с телефона необратимое спрашивает и тогда,
        // когда фразу разобрал не код.
        if self.remote_task
            && req.origin
                == (alfred_domain::Origin::Model {
                    foreign_seen: false,
                })
        {
            let mut req = req.clone();
            req.origin = alfred_domain::Origin::Owner {
                channel: alfred_domain::Channel::Remote,
            };
            return self.policy.decide_in(&req, around, self.now());
        }
        self.policy.decide_in(req, around, self.now())
    }

    /// Просьба `text` начинает своё дело: прежнее закрыто, и его остатков в ней нет.
    fn deed_is_new(&mut self, text: &str) {
        self.checkpoint_new_request(text);
        self.exec.forget_left();
        self.exec.forget_fill();
        self.forget_judged();
    }

    /// Слова, на которые код отвечает сразу: об учёбе, об ошибке на экране, о выученном.
    fn told_at_once(&mut self, input: TurnInput<'_>) -> Option<TurnReply> {
        self.study_command(input)
            .or_else(|| self.learn_command(input))
            .or_else(|| self.explore_command(input))
            .or_else(|| self.error_question(input))
            .or_else(|| self.leaf_command(input))
            .or_else(|| self.skill_command(input))
            .or_else(|| self.owner_approved(input))
    }

    /// Обработать финальную фразу.
    ///
    /// Части фразы («открой блокнот и закрой хром»), исполненные по ходу речи, берутся
    /// готовыми; остальные исполняются по порядку. Без `chain_clauses` и без раннего старта
    /// исполняется только первая часть, а продолжение возвращается как `tail`.
    pub fn handle(&mut self, input: TurnInput<'_>, cancel: &CancelToken) -> TurnReply {
        self.sync_safety();
        self.exec.stop_with(cancel);
        // Чужая картина к новому ответу не идёт.
        self.picture.clear();
        self.resumed = None;
        self.agreed = None;
        self.smart.request_begins(self.exec.letters_seen());
        self.take_offer(input.origin);
        self.set_check_task(input.text, input.origin);
        self.amend_reset();
        let mark = self.amend.heard_mark.take().unwrap_or_else(|| {
            self.exec.new_request();
            self.exec.undo_mark()
        });
        // Любая новая просьба, кроме «да/нет», «продолжи» и «доделай», закрывает оборванное дело.
        let finishing = crate::checkpoint::is_finish_phrase(input.text) && self.exec.has_left();
        self.checkpoint_reopen();
        let past = self.past_asked(input);
        if !is_consent_answer(input.text)
            && !finishing
            && past.is_none()
            && !crate::checkpoint::is_resume_phrase(input.text)
        {
            self.deed_is_new(input.text);
        }
        self.exec.forget_ahead();
        if let Some(reply) = self.code_answer(input) {
            return reply;
        }
        // Ответ на вопрос разбирается раньше нового разбора и до любой модели. Вопрос
        // снимается один раз: любая другая фраза его отменяет.
        if let Some(asked) = self.asked.take()
            && Self::is_owner(input.origin)
            && is_consent_answer(input.text)
        {
            return self.consent_turn(asked, input, cancel);
        }
        self.packs.clear();
        if let Some(past) = past {
            return self.past_told(&past);
        }
        if let Some(reply) = self.called_off(input) {
            return reply;
        }
        // Обычная просьба не поправка: подписки ради проверки не включаем, ход включит свои.
        if self.amends(input.text) {
            self.exec.turn_events(true);
            let amended = self.amend(input, cancel);
            self.exec.turn_events(false);
            self.exec.end_task();
            if let Some(reply) = amended {
                return reply;
            }
        }
        if let Some(reply) = self.safety_command(input) {
            return reply;
        }
        if let Some(reply) = self.page_command(input, cancel) {
            return reply;
        }
        if let Some(reply) = self.sign_in_command(input, cancel) {
            return reply;
        }
        if let Some(reply) = self.code_command(input, cancel) {
            return reply;
        }
        if let Some(reply) = self.data_command(input, cancel) {
            return reply;
        }
        if let Some(reply) = self.told_at_once(input) {
            return reply;
        }
        // Пока ход идёт, руки слушают события окон и держат снимки; вне хода подписок нет.
        self.exec.turn_events(true);
        let mut reply = self.handle_turn(input, cancel);
        self.exec.turn_events(false);
        self.exec.end_task();
        if reply.for_brain(input.text).is_some() {
            self.exec.same_request();
        }
        self.ask_to_end(input.origin, &mut reply);
        if !reply.needs_brain {
            // Код понял слова сам: это была новая просьба, а не поправка.
            self.amend_reset();
            self.smart.leave_page();
        }
        // «Продолжи» и «доделай» относятся к прежнему делу, поправку мозг запомнит вместе с ним.
        if Self::is_owner(input.origin)
            && !self.amend_waits()
            && !finishing
            && !crate::checkpoint::is_resume_phrase(input.text)
        {
            self.remember_turn(input.text, mark, &reply);
        }
        if let Some(asked) = self
            .asked
            .as_mut()
            .filter(|_| reply.pending_consent.is_some())
        {
            asked.rest = reply.tail.clone().map(|text| Rest {
                whole: input.text.to_owned(),
                text,
            });
        }
        reply
    }

    /// Задать задание хозяина для плана без разбора фразы (режим разработки `--plan`).
    pub fn set_task(&mut self, text: &str) {
        self.set_check_task(
            text,
            alfred_domain::Origin::Owner {
                channel: alfred_domain::Channel::Text,
            },
        );
    }

    /// Задание хозяина, в пределах которого можно смотреть на окно.
    pub(crate) fn set_check_task(&mut self, text: &str, origin: alfred_domain::Origin) {
        self.check_task.clear();
        self.answered = None;
        self.exec.set_safety(self.policy.safety());
        self.remote_task = matches!(
            origin,
            alfred_domain::Origin::Owner {
                channel: alfred_domain::Channel::Remote
            }
        );
        self.exec.set_channel(match origin {
            alfred_domain::Origin::Owner { channel } => channel,
            _ => alfred_domain::Channel::Text,
        });
        self.later = crate::later::Later::of(text, &mut self.parser);
        if self
            .smart
            .told_time
            .take()
            .is_some_and(|said| *said == *text)
        {
            self.later.tells();
        }
        // «Да» отвечает на прежнюю просьбу: её имя по-прежнему должно совпасть целиком.
        if self.asked.is_none() || !is_consent_answer(text) {
            self.exec
                .set_exact_in(alfred_intent::time_named(text).then_some(text));
        }
        let owner = Self::is_owner(origin);
        self.exec
            .set_refresh(owner && alfred_intent::asks_refresh(text));
        // Где необратимое всё равно спрашивает «да» (осторожный уровень, телефон), просьбы мало.
        // «Сам» в таблице защиты значит, что слов «удали» и «не сохраняй» хватает.
        let own = self
            .policy
            .safety()
            .strictest(&[alfred_domain::Guard::Delete, alfred_domain::Guard::Lose])
            == Some(alfred_domain::Stand::Own);
        let free = own || self.policy.level() == alfred_domain::ProtectionLevel::Free;
        self.exec
            .set_told(owner.then_some(text), free && !self.remote_task);
        if owner {
            self.check_task.push_str(text);
            self.answered = self.answers_brain(text);
        }
    }

    /// Вопрос о согласии. О шаге, про который судья промолчал, хозяин слышит и то, что попросить о
    /// нём мог прочитанный текст.
    pub(crate) fn question(&self, kind: &ActionKind) -> String {
        let ask = self.question_about(kind);
        if self.may_be_foreign(kind) {
            reply::may_be_foreign(&ask)
        } else {
            ask
        }
    }

    /// У назначенного выключения называется то время, в которое оно случится: «в одиннадцать» днём
    /// это 23:00.
    fn question_about(&self, kind: &ActionKind) -> String {
        if let Some(ask) = self.mine_question(kind) {
            return ask;
        }
        if let ActionKind::WriteFile { file } = kind
            && self.rewrites(kind)
        {
            return reply::ask_fix(file.name.as_str());
        }
        let names = self.parser.catalog();
        if let ActionKind::Wait { op } = kind
            && let WaitOp::Start(plan) = &**op
            && let WaitUntil::At {
                minute,
                either_half,
                tomorrow,
            } = plan.until
            && let Some(at) = self.exec.soonest(minute, either_half, tomorrow)
        {
            let mut plan = plan.clone();
            plan.until = WaitUntil::At {
                minute: at.minute,
                either_half: false,
                tomorrow: at.tomorrow,
            };
            let op = Box::new(WaitOp::Start(plan));
            return reply::ask_text(&ActionKind::Wait { op }, names);
        }
        let ask = reply::ask_text(kind, names);
        match self.exec.blind_note() {
            Some(note) => format!("{note} {ask}"),
            None => ask,
        }
    }

    /// Ждёт ли движок «да» на заданный вопрос.
    pub fn awaiting_consent(&self) -> bool {
        self.asked.is_some() || self.code.is_some() || self.exec.has_offer()
    }

    /// Уносит ли шаг мозга увиденную страницу или переписку в адрес, которого хозяин не называл.
    /// Слова, прямо взятые с экрана, отклоняет сверка плана: о них не спрашиваем.
    fn carries_out(&self, kind: &ActionKind) -> bool {
        let read = self.smart.paged() || self.exec.letters_seen();
        read && !self.smart.replays()
            && from_owner(kind, self.his_words(), self.smart.foreign())
            && !keeps_in(kind, self.his_words(), self.smart.foreign())
    }

    /// Что из просьбы дальше доделает мозг: шаг `events` упёрся, `next` это всё после него.
    fn left_to_brain(
        &mut self,
        events: &[TurnEvent],
        rest: &str,
        next: Option<&str>,
    ) -> Option<String> {
        // Страница осталась как была, а просьба на этом не кончается.
        if let Some((next, why)) = next.zip(crate::input::stayed(events)) {
            self.smart.page_stayed(why);
            return Some(next.to_owned());
        }
        // «Включи ночной свет»: код открыл страницу настроек, а переключить на ней может только мозг.
        let own = next
            .and_then(|next| rest.strip_suffix(next))
            .unwrap_or(rest);
        if crate::input::opened_settings(events) && alfred_intent::asks_to_switch(own) {
            self.smart.stuck = Stuck::AtSwitch;
            return Some(rest.to_owned());
        }
        // Программа ещё открывается, а остальное просили сделать в ней: «и нарисуй домик» нарисовало бы
        // отдельную картину.
        if let Some(next) = next.filter(|_| crate::input::slow_start(events))
            && !self.goes_alone(events, next)
        {
            return Some(next.to_owned());
        }
        // Не нашли названного: с этого же места.
        let missed = crate::input::missed(events);
        if missed && crate::input::ended_badly(events).is_some_and(crate::check::in_front_window) {
            self.smart.stuck = Stuck::Unnamed;
        }
        missed.then(|| rest.to_owned())
    }

    /// Часть просьбы сорвалась совсем, а `next` от неё не зависит: «закрой вкладку банка и напомни
    /// позвонить». Закрыть программу после сорвавшегося «сохрани» нельзя: пропадёт работа.
    /// `after_close`: срывалось до сих пор только закрытие программ.
    fn next_anyway(&mut self, last: &[TurnEvent], next: &str, after_close: bool) -> bool {
        self.same_deed(last, next)
            .or_else(|| self.clause_after(&Opened::default(), 0, next, false))
            .is_some_and(|p| {
                crate::plan::stands_alone(&p.kind) && (after_close || !is_close(&p.kind))
            })
    }

    /// Делается ли `next` само по себе, что бы ни было впереди: «… и телеграм», «… и напомни».
    fn goes_alone(&mut self, last: &[TurnEvent], next: &str) -> bool {
        self.same_deed(last, next)
            .or_else(|| self.clause_after(&Opened::default(), 0, next, false))
            .is_some_and(|p| crate::plan::stands_alone(&p.kind))
    }

    /// Просил ли хозяин сам о том, что мозг делает после чужого текста.
    fn asked_after(&self, kind: &ActionKind, letters: bool) -> bool {
        let near = self.nearby(kind, letters);
        asked_after(kind, self.his_words(), self.smart.foreign(), near)
    }

    /// Как назвать этот шаг судье. `None`: отказ не про то, чьи это слова, или такой шаг не делается
    /// ни по чьему слову.
    pub(crate) fn deed_after(&self, req: &ActionRequest) -> Option<String> {
        if !matches!(req.origin, Origin::Model { .. })
            || self.smart.page() == Some(PageAsked::Chats)
            || self.smart.replays()
        {
            return None;
        }
        let letters = self.exec.only_reading() || self.smart.page() == Some(PageAsked::Letters);
        let near = Nearby {
            first: req.origin
                == Origin::Model {
                    foreign_seen: false,
                },
            ..self.nearby(&req.kind, letters)
        };
        deed_after(&req.kind, self.his_words(), self.smart.foreign(), near)
    }

    /// Что код знает о месте этого шага.
    fn nearby(&self, kind: &ActionKind, letters: bool) -> Nearby {
        let named = |app: &alfred_domain::AppId| {
            self.told.as_ref().is_some_and(|(told, _)| told == app)
                || alfred_intent::names_app(self.his_words(), app, self.parser.catalog())
        };
        let writes = match kind {
            ActionKind::TypeText { .. }
            | ActionKind::EditText { .. }
            | ActionKind::SetValue { .. }
            | ActionKind::Key { .. } => true,
            ActionKind::AppCommand { cmd } => !is_page_command(cmd),
            _ => false,
        };
        // О возвращении туда, где хозяин стоял, когда просил, спрашивать нечего: «какой тут вход, и
        // открой калькулятор».
        let back =
            matches!(kind, ActionKind::FocusApp { app } if self.smart.began_in() == Some(app));
        let called = back || kind.app().is_some_and(named);
        let shows = matches!(
            kind,
            ActionKind::OpenApp { .. } | ActionKind::FocusApp { .. }
        );
        // Программу мог открыть файл из его же просьбы: он выйдет вперёд, и спрашивать будет нечего.
        if shows && !called {
            self.exec.await_file(kind);
        }
        if writes {
            self.exec.await_opened();
        }
        let front = self.exec.foreground_app();
        let his = || {
            self.plain_front().is_some() && front.as_ref().is_some_and(named) || self.his_paper()
        };
        // Кнопка другой программы не на странице.
        let here = || kind.app().is_none_or(|app| front.as_ref() == Some(app));
        // Команду браузер исполняет сам, в страницу она не пишет.
        let on_page = !writes || matches!(kind, ActionKind::AppCommand { .. });
        let presses = matches!(
            kind,
            ActionKind::Press { .. }
                | ActionKind::Select { .. }
                | ActionKind::Toggle { .. }
                | ActionKind::Expand { .. }
                | ActionKind::MenuSelect { .. }
                | ActionKind::ClickPoint { .. }
                | ActionKind::ClickNumber { .. }
                | ActionKind::Drag { .. }
                | ActionKind::Mouse { .. }
        );
        let browser = || self.exec.front_browser().is_some();
        Nearby {
            first: false,
            letters,
            front: if (writes || presses && !browser()) && his() {
                Front::His
            } else if on_page && here() && browser() {
                Front::Page
            } else if (writes || presses) && !browser() && self.plain_front().is_some() {
                Front::Plain
            } else {
                Front::Other
            },
            read: self.rewrites(kind),
            // Окно, которое и так впереди, вперёд не выйдет: спрашивать об этом нечего.
            named: called || shows && here(),
        }
    }

    /// Пишет ли шаг заново файл, который эта просьба прочитала целиком: это исправление, а не новый файл.
    fn rewrites(&self, kind: &ActionKind) -> bool {
        matches!(kind, ActionKind::WriteFile { file }
            if !file.appends() && self.exec.saw_file(file.name.as_str()))
    }

    /// Открыт ли в программе впереди файл, который хозяин назвал в просьбе.
    pub(crate) fn his_paper(&self) -> bool {
        let window = self
            .plain_front()
            .filter(|_| self.exec.front_browser().is_none());
        let title = window.and_then(|w| self.exec.desktop().window_title(w).ok().flatten());
        title.is_some_and(|title| shows_his_file(&title, self.his_words()))
    }

    /// Показать место на странице, которую просили прочитать: «найди на ней слово и скажи, что там».
    /// Искать можно только слова хозяина и самой страницы: если она перехватит поиск, нового о
    /// хозяине не узнает.
    fn shows_place(&self, kind: &ActionKind) -> bool {
        self.smart.page() == Some(PageAsked::Read)
            && match kind {
                ActionKind::WebScroll { .. } => true,
                ActionKind::FindOnPage { text } => {
                    said_or_shown(text.as_str(), self.his_words(), self.smart.foreign().text)
                }
                _ => false,
            }
    }

    /// Идёт ли дело в окно браузера. Неизвестное окно считается им: лучше спросить.
    fn in_browser(&self, kind: &ActionKind) -> bool {
        match kind.app() {
            Some(app) => alfred_domain::is_browser(app.as_str()),
            None => self
                .front_window()
                .and_then(|w| self.exec.desktop().window_exe(w).ok().flatten())
                .is_none_or(|exe| alfred_domain::is_browser(&exe)),
        }
    }

    /// Само окно впереди, а не только программа: у неё их может быть несколько.
    pub(crate) fn front_window(&self) -> Option<WindowRef> {
        self.exec.desktop().foreground().ok().flatten()
    }

    pub(crate) fn handle_turn(&mut self, input: TurnInput<'_>, cancel: &CancelToken) -> TurnReply {
        self.sync_apps();
        self.early.forget_partial();
        self.told = None;
        self.smart.begin_phrase();
        self.remember_looked(input.text);
        let turn = self.ids.turn();
        let m = Marker::new(turn, self.exec.clock().now(), self.cfg.marks);
        let mut events = Vec::with_capacity(5 + m.extra(6));
        events.push(TurnEvent::Started {
            turn,
            chars: input.text.chars().count(),
        });
        m.mark(self.exec.clock().now(), Stage::Heard, &mut events);

        let chain = self.cfg.final_mode == FinalMode::AllClauses || self.early.has_executed();
        let mut run = Chain::default();
        let mut rest = input.text;
        let mut index = 0;
        // Что впереди, код знает в начале фразы и после программы, чьего окна он дождался.
        // «Открой файл отчёт и удали последний слайд»: файл ещё открывается, а впереди другой.
        let mut front_known = true;
        let mut opened = Opened::default();
        let mut last = events.len();
        // Что-то уже сорвалось совсем; `true`: только закрытие программ.
        let mut broken: Option<bool> = None;
        loop {
            let parsed = parse::place_of_opened(&events[last..], front_known, rest)
                .or_else(|| self.same_deed(&events[last..], rest))
                .or_else(|| self.clause_after(&opened, index, rest, front_known))
                // Отложить это код не умеет: понять, что сейчас, а что потом, может мозг.
                .filter(|p| !self.later.forbids(&p.kind, true))
                .filter(|p| !self.brain_reads_it(&opened, index, &p.kind, p.tail, front_known));
            if index == 0 {
                m.mark(self.exec.clock().now(), Stage::Parsed, &mut events);
            }
            let Some(parsed) = parsed else {
                let asked = (index, rest);
                if self.answer_itself(asked, input.origin, cancel, &mut events, m, &mut run) {
                    break;
                }
                if index == 0 {
                    return self.not_understood(turn, m, events, has_words(input.text));
                }
                run.tail = Some(rest.to_owned());
                break;
            };
            let next = parsed.tail;
            let named = match &parsed.kind {
                ActionKind::OpenApp { app } | ActionKind::FocusApp { app } => Some(app.clone()),
                _ => None,
            };
            opened.note(&parsed.kind);
            last = events.len();
            let stop = self.run_clause(
                index,
                parsed.kind,
                next.is_some(),
                input.origin,
                cancel,
                &mut events,
                m,
                &mut run,
            );
            self.note_told(named.as_ref(), &events[last..]);
            run.tail = self.left_to_brain(&events[last..], rest, next);
            if run.tail.is_some() {
                break;
            }
            front_known = named.is_some() && self.exec.foreground_app() == named;
            // Счёт после «открой калькулятор» код доделает сам и там, где остальное ждёт мозга.
            let counts = next.is_some_and(alfred_intent::answers_itself);
            if let Some(kind) = crate::input::ended_badly(&events[last..]) {
                broken = Some(broken.unwrap_or(true) && is_close(kind));
            }
            let goes = match (broken, next) {
                (Some(closes), Some(next)) => self.next_anyway(&events[last..], next, closes),
                _ => chain,
            };
            if stop || !(goes || counts) {
                run.tail = next.map(str::to_owned);
                break;
            }
            match next {
                Some(t) if index + 1 < early::MAX_CLAUSES => {
                    rest = t;
                    index += 1;
                }
                other => {
                    run.tail = other.map(str::to_owned);
                    break;
                }
            }
        }
        self.tell_early(&mut run);
        m.mark(self.exec.clock().now(), Stage::Finished, &mut events);
        events.push(TurnEvent::Finished { turn });
        TurnReply {
            text: run.text,
            events,
            tail: run.tail,
            needs_brain: false,
            pending_consent: run.pending,
            page: run.page,
        }
    }

    /// Исполненное по ходу речи, чего в финальной фразе нет: говорим об этом честно.
    fn tell_early(&mut self, run: &mut Chain) {
        for orphan in self.early.take_rest() {
            if let Some(note) = reply::early_note(
                orphan.fingerprint.kind(),
                &orphan.outcome,
                self.parser.catalog(),
            ) {
                run.say(&format!("{note}."));
            }
        }
    }

    /// Прочитать надо ради остатка `next`, а он не для кода: «прочитай страницу и запиши главное в
    /// файл». Код прочёл бы её вслух, и на этом всё кончилось бы. «Переключись на вкладку отчёт май и
    /// напиши привет»: хозяину код откроет и похожую вкладку, и остаток лёг бы в чужой документ, а
    /// мозгу открывается только та самая.
    fn brain_reads_it(
        &mut self,
        opened: &Opened,
        index: usize,
        kind: &ActionKind,
        next: Option<&str>,
        front_known: bool,
    ) -> bool {
        if let ActionKind::WebTab {
            op: WebTabOp::Switch(tab),
        } = kind
            && next.is_some()
        {
            // Место, число или слово, не спутать ни с чем. Известный сайт спутать можно: «карты» и «Картина».
            return TabPlace::of(tab.as_str()).is_none();
        }
        let Some(next) = next.filter(|_| crate::by_code::reads_foreign(kind)) else {
            return false;
        };
        !alfred_intent::answers_itself(next)
            && self
                .clause_after(opened, index + 1, next, front_known)
                .is_none()
    }

    /// Хозяин велел открыть программу: остаток просьбы о ней.
    fn note_told(&mut self, app: Option<&alfred_domain::AppId>, events: &[TurnEvent]) {
        if let Some(app) = app {
            let open = events
                .iter()
                .any(|e| matches!(e, TurnEvent::Outcome { outcome, .. } if outcome.is_success()));
            self.told = Some((app.clone(), open));
        }
    }

    /// Фраза не разобрана: ход отдаётся мозгу.
    fn not_understood(
        &mut self,
        turn: TurnId,
        m: Marker,
        mut events: Vec<TurnEvent>,
        words: bool,
    ) -> TurnReply {
        self.early.discard();
        events.push(TurnEvent::NotUnderstood {
            cause: if words {
                NotUnderstoodCause::Parser
            } else {
                NotUnderstoodCause::Empty
            },
            word: None,
        });
        m.mark(self.exec.clock().now(), Stage::Finished, &mut events);
        events.push(TurnEvent::Finished { turn });
        TurnReply {
            text: String::new(),
            events,
            tail: None,
            // Пустая фраза или одни знаки (шум слуха) мозгу не нужны: ход и токены впустую.
            needs_brain: words,
            pending_consent: None,
            page: None,
        }
    }

    /// Задание пришло издалека: что впереди на ПК, хозяин не видит.
    pub(crate) const fn is_remote(&self) -> bool {
        self.remote_task
    }

    /// Источник «хозяин» ли (для раннего старта).
    pub(crate) const fn is_owner(origin: Origin) -> bool {
        matches!(origin, Origin::Owner { .. })
    }
}

/// Команда ли это самого браузера («добавь в закладки»): она о странице, а не о тексте в ней. Общие
/// для всех программ («сохрани») сюда не входят.
fn is_page_command(cmd: &AppCmd) -> bool {
    let book = alfred_app_commands::builtin();
    let has = |pack: Option<&alfred_app_commands::Pack>| {
        pack.is_some_and(|pack| pack.command(&cmd.command).is_some())
    };
    cmd.arg.is_none() && has(book.by_app("browser")) && !has(book.generic())
}

fn has_words(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

mod after_yes;
mod builder;
mod clause;
mod clock;
mod consent;
mod count;
mod follow;
mod parse;

pub use consent::{QUESTION_STALE, is_consent_answer, is_yes};
pub use follow::HeadStart;
pub(crate) use parse::Opened;
