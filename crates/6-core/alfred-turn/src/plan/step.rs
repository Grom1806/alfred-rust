//! Один шаг плана: решение защиты, отказ, действие и его итог.

use alfred_domain::{EndedBy, FailReason, PdfOp, Reversibility, Target, WebAppOp};
use alfred_exec::{ForeignText, names_passwords};

use crate::provenance::{
    SEVERAL_FILES, drops_reminder, in_his_words, only_host_seen, owners_choice, said_of_name,
};
use crate::reply_world;
use crate::smart::PageAsked;
use crate::unfinished::wants_words;

use alfred_plan::{is_command, lost_word, thinks_aloud};

use super::rounds::BEFORE_TEXT;
use super::spoken::{admits, only_asks, worth_saying};
use super::walk::paper_read;
use super::{
    ActionKind, ActionOutcome, ActionRequest, CancelToken, Clock, DenyReason, Desktop, Detail,
    Flow, InputPlace, IntentLog, MAX_DESIGN_ACTIONS, NotUnderstoodCause, Origin, PlanLine,
    PolicyDecision, Run, Stage, TurnEngine, TurnEvent, from_owner, in_front_window, reply, risky,
    run_one, unproven,
};

/// Слова, которыми мозг ставит вперёд другую программу.
pub(super) const OPENING: [&str; 2] = ["open", "focus"];

/// Сколько вопросов поиску можно задать за один план.
const MAX_ASKED: u8 = 3;

/// Сколько непонятых строк одного ответа называть мозгу.
const MAX_UNREAD: usize = 8;

/// Вопрос, ответ на который Альфред ищет сам.
fn is_lookup(kind: &ActionKind) -> bool {
    matches!(kind, ActionKind::WebApp { op } if matches!(**op, WebAppOp::Lookup(_)))
}

/// Шаг выбирает место, куда лягут следующие текст и клавиши.
const fn leads_to_input(kind: &ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::OpenApp { .. }
            | ActionKind::FocusApp { .. }
            | ActionKind::Press { .. }
            | ActionKind::MenuSelect { .. }
            | ActionKind::Select { .. }
            | ActionKind::SetValue { .. }
            | ActionKind::FrontWindow { .. }
            | ActionKind::ClickPoint { .. }
            | ActionKind::ClickNumber { .. }
            | ActionKind::Mouse { .. }
            | ActionKind::AppCommand { .. }
            | ActionKind::OpenFile { .. }
            | ActionKind::OpenSite { .. }
            | ActionKind::OpenResult { .. }
            | ActionKind::WebSearch { .. }
            | ActionKind::WebTab { .. }
            | ActionKind::UseBrowser { .. }
            | ActionKind::ClickText { .. }
    )
}

/// Текст и клавиши идут туда, где курсор: место выбирает прошлый шаг.
fn is_input(kind: &ActionKind) -> bool {
    match kind {
        ActionKind::Key { .. } | ActionKind::TypeText { .. } => true,
        // Дописать можно в конец любого текста, какой бы ни вышел вперёд.
        ActionKind::EditText { edit } => edit.adds(),
        _ => false,
    }
}

/// Шаг, который только пишет: текст, перевод строки и следующая ячейка.
fn writes(kind: &ActionKind) -> bool {
    match kind {
        ActionKind::TypeText { .. } => true,
        ActionKind::EditText { edit } => edit.adds(),
        ActionKind::Key { key } => matches!(key.as_str(), "enter" | "tab"),
        _ => false,
    }
}

/// Шаг не выходит за окно впереди: общий потолок на файлы, сайты и запуски программ не для него.
pub(super) fn in_own_window(kind: &ActionKind) -> bool {
    in_front_window(kind)
        || match kind {
            ActionKind::FrontWindow { .. }
            | ActionKind::ClickPoint { .. }
            | ActionKind::ClickNumber { .. } => true,
            ActionKind::AppCommand { cmd } => cmd.app.is_none(),
            _ => false,
        }
}

/// Шаг ставит вперёд другое окно; без него следующие строки попали бы в чужое.
const fn opens_window(kind: &ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::OpenApp { .. } | ActionKind::FocusApp { .. } | ActionKind::OpenFile { .. }
    )
}

/// Шаг делается с тем, что сейчас впереди: окно, страница или папка хозяина, если свою
/// программу открыть не вышло. Названное место (программа, папка, адрес) сюда не входит.
fn acts_in_front(kind: &ActionKind) -> bool {
    if in_front_window(kind) {
        return true;
    }
    match kind {
        ActionKind::FrontWindow { .. }
        | ActionKind::ClickPoint { .. }
        | ActionKind::ClickNumber { .. }
        | ActionKind::Draw { app: None, .. }
        | ActionKind::ReadValue { app: None, .. }
        | ActionKind::ReadPage
        | ActionKind::FindOnPage { .. }
        | ActionKind::ClickText { .. }
        | ActionKind::WebBack
        | ActionKind::WebScroll { .. }
        | ActionKind::WebTab { .. } => true,
        ActionKind::AppCommand { cmd } => cmd.app.is_none(),
        // Без имени и `here` это папка, открытая у хозяина в Проводнике.
        ActionKind::SortFiles { folder, .. } => {
            matches!(folder.as_str().trim(), "" | "here")
        }
        ActionKind::EachFile { rule } => {
            matches!(rule.folder.as_str().trim(), "" | "here")
        }
        ActionKind::WebApp { op } => {
            matches!(&**op, WebAppOp::Form { page, .. } if page.as_str().trim().is_empty())
                || matches!(**op, WebAppOp::Attach { .. })
        }
        _ => false,
    }
}

impl Run<'_> {
    /// Непонятая строка для журнала: одно слово команды, без текста.
    pub(super) fn log_lost(&mut self, text: &str) {
        self.events.push(TurnEvent::NotUnderstood {
            cause: NotUnderstoodCause::PlanLine,
            word: lost_word(text),
        });
    }

    /// Строка мозга не разобралась: что она должна была подготовить, того нет.
    pub(super) fn lost_line(&mut self, text: &str) {
        let word = text.split_whitespace().next().unwrap_or_default();
        let opening = OPENING.iter().any(|w| word.eq_ignore_ascii_case(w));
        if !thinks_aloud(text) {
            self.input = if opening || self.input == InputPlace::NoWindow {
                InputPlace::NoWindow
            } else {
                InputPlace::Lost
            };
        }
        // Потерянный шаг важнее слов вокруг плана: переписывать просят его.
        let command = is_command(text);
        if command {
            self.unread.retain(|had| is_command(had));
        }
        if self.unread.is_empty() || (command && self.unread.len() < MAX_UNREAD) {
            self.unread.push(text.into());
        }
    }

    /// Несколько кругов подряд шаги делались, а экран тот же: ещё один ничего не даст, слышны только
    /// слова мозга.
    pub(super) fn no_more_steps(&mut self) -> Flow {
        if !self.rounds.as_ref().is_some_and(|r| r.stalled()) {
            return Flow::Go;
        }
        if self.text.is_empty() {
            self.say(super::guards::NO_PROGRESS);
        }
        self.stop()
    }

    /// Некуда делать этот шаг: нужное ему место или окно не появилось.
    fn nowhere_for(&self, kind: &ActionKind) -> bool {
        match self.input {
            InputPlace::Current => false,
            InputPlace::Lost => is_input(kind),
            InputPlace::NoWindow => is_input(kind) || acts_in_front(kind),
        }
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Одна разобранная строка. Когда в этом же ответе уже прочитан документ, ещё один судится так, как
    /// судился бы первым. Один не дался: остальные от него не зависят и читаются, а о нём мозг узнает из
    /// итогов.
    pub(super) fn step(
        &self,
        line: PlanLine,
        text: &str,
        cancel: &CancelToken,
        run: &mut Run<'_>,
    ) -> Flow {
        let reads = |kind: &ActionKind| matches!(kind, ActionKind::Pdf { op } if matches!(**op, PdfOp::Read { .. }));
        match (&line, run.before_text) {
            (PlanLine::Act(kind), _) if reads(kind) => {
                if run.page_ahead {
                    self.put_back(kind, text, run);
                    return Flow::Go;
                }
            }
            (_, Some(first)) => return self.beside_reading(line, text, first, cancel, run),
            (_, None) => return self.step_now(line, text, cancel, run),
        }
        let after = run.origin;
        let first = run.before_text.unwrap_or(after);
        run.origin = first;
        let (stopped, told) = (run.stopped, run.text.len());
        let flow = self.step_now(line, text, cancel, run);
        if run.origin == first {
            run.origin = after;
        }
        let back_to_brain = run.more
            && run.pending.is_none()
            && run.text.len() == told
            && !cancel.is_cancelled()
            && !self.exec.owner_took_over();
        if flow == Flow::Go || !back_to_brain {
            return flow;
        }
        run.before_text = Some(first);
        run.stopped = stopped;
        Flow::Go
    }

    /// Рассказ ведёт рассказчик, когда план кончится. Дела, записанные после рассказа, это другая
    /// часть просьбы: «а где идёт темновая фаза, и открой вкладку про дыхание».
    fn show_line(&self, about: Box<str>, cancel: &CancelToken, run: &mut Run<'_>) -> Flow {
        let flow = self.check_group(cancel, run);
        if flow == Flow::Go && !run.wants_show() {
            run.m
                .mark(self.exec.clock().now(), Stage::EndLine, &mut run.events);
            run.ask_show(about);
        }
        flow
    }

    /// Строка после той, что попросила текст. Текста мозг ещё не видел, значит, она не из него: это
    /// другая часть просьбы хозяина, и судится она так, как судилась бы до чтения. 25.12 такие строки
    /// молча пропадали, а мозг считал их сделанными: «во сколько сеанс? и тему сделай тёмную».
    fn beside_reading(
        &self,
        line: PlanLine,
        text: &str,
        first: Origin,
        cancel: &CancelToken,
        run: &mut Run<'_>,
    ) -> Flow {
        match &line {
            PlanLine::Act(kind) if run.text_first(kind) => {
                self.put_back(kind, text, run);
                return Flow::Go;
            }
            PlanLine::Act(_) | PlanLine::Need(_) => {}
            // Слова и конец дела писались вслепую: мозг скажет их по тексту.
            _ => return run.stop(),
        }
        let after = std::mem::replace(&mut run.origin, first);
        let flow = self.step_now(line, text, cancel, run);
        if run.origin == first {
            run.origin = after;
        }
        flow
    }

    /// Слова мозга хозяину; `line`: строка целиком.
    fn say_line(
        &self,
        said: Box<str>,
        line: &str,
        cancel: &CancelToken,
        run: &mut Run<'_>,
    ) -> Flow {
        let Some(text) = self.true_figures(said, line, run) else {
            return Flow::Go;
        };
        // Итог говорится только после взгляда на сделанное: на последние шаги, а если дело
        // на этом кончается и его сверят с просьбой, то сразу на всё.
        // Ответа руки мозг ещё не видел: слова прозвучат, только если просьба на этом кончена.
        let blind = self.parts_wait(run);
        let soon = self.asks_too_soon(&text, run);
        let later = soon
            || !(admits(&text) || only_asks(&text))
                && (blind || run.has_needs() || self.sees_group_later(run));
        if !later && self.check_group(cancel, run) == Flow::Stop {
            return Flow::Stop;
        }
        if let Some(r) = run.rounds.as_mut().filter(|_| !blind && !soon) {
            r.answered();
            r.answers.told(&text);
            let task = self.for_the_brain();
            let one = alfred_intent::parts(task) < 2 || wants_words(task);
            run.found_told(&text, one);
        }
        match worth_saying(&text, &self.check_task, &run.text) {
            Some(text) if later => run.tell_later(&text, blind),
            Some(text) => run.tell(&text),
            None => {}
        }
        Flow::Go
    }

    fn step_now(
        &self,
        line: PlanLine,
        text: &str,
        cancel: &CancelToken,
        run: &mut Run<'_>,
    ) -> Flow {
        let Some(line) = self.note_line(line, run) else {
            return Flow::Go;
        };
        match line {
            PlanLine::Done => {
                // Явный конец плана: хвост ответа мозга ждать не нужно.
                run.m
                    .mark(self.exec.clock().now(), Stage::EndLine, &mut run.events);
                run.finished = true;
                Flow::Stop
            }
            PlanLine::Need(line) => {
                run.need(&line);
                Flow::Go
            }
            PlanLine::Look(about) => self.look_line(about, cancel, run),
            PlanLine::Wait(secs) => match self.speak_first(cancel, run) {
                Flow::Go => self.wait_line(secs, cancel, run),
                Flow::Stop => Flow::Stop,
            },
            // Говорить будет рассказчик: слова мозга о том же прозвучали бы раньше рассказа.
            PlanLine::Say(_) if run.wants_show() => Flow::Go,
            PlanLine::Say(said) => self.say_line(said, text, cancel, run),
            PlanLine::Show(about) if run.may_show() => self.show_line(about, cancel, run),
            PlanLine::Talk(line) => {
                self.talk_line(line, cancel, run);
                Flow::Go
            }
            PlanLine::Own(skill) if self.own_line(&skill, run) => Flow::Go,
            PlanLine::Unknown | PlanLine::Show(_) | PlanLine::Own(_) => {
                run.log_lost(text);
                run.lost_line(text);
                Flow::Go
            }
            PlanLine::Act(kind) => {
                if self.before_step(cancel, run) == Flow::Stop {
                    return Flow::Stop;
                }
                let Some(kind) = self.by_name_on_shot(kind, text, run) else {
                    return run.stop();
                };
                if run.nowhere_for(&kind) {
                    return self.no_place_to_type(text, run);
                }
                if run.full(&kind) && !self.long_plan_step(&kind, run) {
                    return self.over_limit(&kind, text, run);
                }
                if self.words_for_picture(&kind, text, run) {
                    return self.look_line(Box::default(), cancel, run);
                }
                // Тот же шаг при том же экране или шаг с неясным прошлым исходом не повторяем:
                // мозгу нужен новый экран, а не ещё одно такое же нажатие.
                if run.rounds.as_mut().is_some_and(|r| r.blocked(&kind, text)) {
                    run.more |= self.may_go_on();
                    if !run.more {
                        // Круга больше не будет: хозяину говорится, почему дело стоит.
                        run.say(super::guards::NO_PROGRESS);
                    }
                    return run.stop();
                }
                if self.already_read(&kind, text, run) || self.reads_front(&kind, text, cancel, run)
                {
                    return Flow::Go;
                }
                if self.strays(&kind, text, run)
                    || self.starves(&kind, text, run)
                    || self.too_early(&kind, text, run)
                    || self.consents_for_him(&kind, text, run)
                {
                    return run.stop();
                }
                let Some(kind) = self.owners_fact(kind, text, run) else {
                    return Flow::Go;
                };
                run.count(&kind);
                // Снимок окна мозг получит только со следующим кругом: строки после него писались
                // бы вслепую, а ответ из одного снимка кончил бы дело молча (23.12, Writer).
                let looks = matches!(kind, ActionKind::LookImage);
                match self.step_action(kind, text, cancel, run) {
                    Flow::Go if looks => self.look_line(Box::default(), cancel, run),
                    flow => flow,
                }
            }
        }
    }

    /// Можно ли это действие сверх обычного потолка: задание хозяина, модель не видела чужой
    /// текст, действие внутри окна впереди, и впереди неличная программа. На листе годится любое
    /// такое действие, в прочих программах сам текст с переводом строки и выученный способ:
    /// остальное мозг продолжает со свежим экраном ([`Self::over_limit`]). Свободная мышь тоже
    /// идёт дальше: в рисунке штрихов больше восьми, и круг на каждые восемь был бы дольше их всех.
    /// Всё прочее (файлы, сайты, другие программы) остаётся под общим потолком.
    pub(super) fn long_plan_step(&self, kind: &ActionKind, run: &Run<'_>) -> bool {
        run.total() < MAX_DESIGN_ACTIONS
            && !self.check_task.is_empty()
            && run.origin
                == Origin::Model {
                    foreign_seen: false,
                }
            && in_own_window(kind)
            && (in_front_window(kind) && self.exec.sheet_in_front()
                || (writes(kind) || self.smart.replays() || by_mouse(kind, run))
                    && self.plain_front().is_some())
    }

    /// То же для строки, которая уходит в поток: написанное до текста, который мозг попросил, не из него.
    pub(super) fn decide_beside(
        &self,
        kind: ActionKind,
        cancel: &CancelToken,
        run: &mut Run<'_>,
    ) -> (ActionRequest, PolicyDecision) {
        let after = run.origin;
        run.origin = run.before_text.unwrap_or(after);
        let decided = self.decide_action(kind, cancel, run);
        run.origin = after;
        decided
    }

    /// Запрос действия и решение защиты; события и отметка записываются здесь.
    pub(super) fn decide_action(
        &self,
        kind: ActionKind,
        cancel: &CancelToken,
        run: &mut Run<'_>,
    ) -> (ActionRequest, PolicyDecision) {
        // «Погода на выходных» это два вопроса подряд. Строки одного ответа мозг написал раньше,
        // чем пришёл первый ответ поиска, поэтому чужого в них нет.
        // Отложенное ради текста мозг тоже написал до него.
        let held = run.rounds.as_ref().is_some_and(|r| r.holds(&kind));
        let origin = if held || is_lookup(&kind) && run.answers > 0 && run.rounds.is_none() {
            BEFORE_TEXT
        } else {
            run.origin
        };
        let req = ActionRequest {
            id: self.ids.action(),
            turn: run.turn,
            kind,
            origin,
        };
        run.events.push(TurnEvent::Intent {
            action: req.id,
            kind: req.kind.clone(),
            has_tail: false,
        });
        // Прежнее «нет» судьи к этому шагу не относится.
        let _ = self.take_denied();
        let (mut decision, vouched) = if held {
            (self.decide_as(&req, true), true)
        } else {
            self.decide_or_ask(&req, cancel)
        };
        // Мозг видел экран: слова оттуда не становятся адресом, файлом, отправкой и удалением.
        let seen = self.smart.foreign();
        // Сайты-админки сверяются со словами хозяина всегда, и без экрана у мозга.
        // Снять напоминание мозг может только по слову хозяина, что бы он ни видел.
        let always = matches!(
            req.kind,
            ActionKind::WebApp { .. } | ActionKind::Wait { .. } | ActionKind::Pdf { .. }
        );
        if decision == PolicyDecision::Allow
            && !vouched
            && (seen.pictured || !seen.text.is_empty() || always)
            && !from_owner(&req.kind, self.words_for(&req.kind), seen)
            // Файл из списка руки: после прочитанного список мог попросить и сам документ.
            && (run.origin == Origin::Model { foreign_seen: true }
                || !run
                    .rounds
                    .as_ref()
                    .is_some_and(|r| r.answers.lists(&req.kind)))
        {
            // Необратимое не запрещается, а спрашивается, как всегда.
            let forever = req.kind.reversibility() == Reversibility::Irreversible;
            decision = if forever || self.address_from_title(&req) {
                PolicyDecision::Ask
            } else if self.beside_him(&req)
                || self.confirmed(&req, run)
                || self.one_more_file(&req.kind, cancel, run)
            {
                PolicyDecision::Allow
            } else {
                // Знакомые коду слова только разрешают сразу. Нет их: решает смысл всей просьбы.
                self.decide_by_sense(&req, cancel).0
            };
        }
        if decision != PolicyDecision::Deny(DenyReason::ForeignOrigin)
            && self.keeps_foreign(&req.kind)
        {
            decision = PolicyDecision::Deny(DenyReason::ForeignOrigin);
        }
        // Шаг по названному сайту только читает, поэтому он один доступен и после чужой страницы.
        // Всё остальное с этого места отклонено общим правилом.
        if let Some(step) = super::walk::step_of(&req.kind) {
            decision =
                if self.walk_allowed(step, run) && from_owner(&req.kind, self.his_words(), seen) {
                    PolicyDecision::Allow
                } else {
                    PolicyDecision::Deny(DenyReason::ForeignOrigin)
                };
        }
        run.events.push(TurnEvent::Policy {
            action: req.id,
            decision: decision.clone(),
        });
        run.m.mark(
            self.exec.clock().now(),
            Stage::PolicyDecided,
            &mut run.events,
        );
        (req, decision)
    }

    /// Мозг чужого текста не читал, о сомнении защиты узнал и написал ту же строку снова: дело нужно просьбе
    /// ([`super::answer`]).
    fn confirmed(&self, req: &ActionRequest, run: &Run<'_>) -> bool {
        let clean = Origin::Model {
            foreign_seen: false,
        };
        let page = self.smart.page().is_some() || self.exec.letters_seen();
        let rounds = run.rounds.as_ref();
        req.origin == clean && !page && rounds.is_some_and(|r| r.answers.confirms(&req.kind))
    }

    /// «Что у меня первым уроком во вторник», а перед хозяином папка, где лежит «расписание». Имени
    /// файла он не говорил, но файл перед ним, и прочитать его мозг решил по его словам: чужого текста
    /// он ещё не видел.
    fn beside_him(&self, req: &ActionRequest) -> bool {
        let first = matches!(
            req.origin,
            Origin::Model {
                foreign_seen: false
            }
        );
        let ActionKind::Pdf { op } = &req.kind else {
            return false;
        };
        let PdfOp::Read { file } = &**op else {
            return false;
        };
        first && self.exec.file_in_front(file.as_str())
    }

    /// «Сравни две таблицы в папке»: список папки мозг получил раньше всякого чужого текста, первый файл
    /// уже прочитан, нужен второй. Имени его хозяин не говорил, поэтому решают его слова целиком.
    fn one_more_file(&self, kind: &ActionKind, cancel: &CancelToken, run: &Run<'_>) -> bool {
        let ActionKind::Pdf { op } = kind else {
            return false;
        };
        if run.rounds.as_ref().is_some_and(|r| r.answers.lists(kind)) {
            return self.he_asked(SEVERAL_FILES, cancel);
        }
        // «В записке сказано, где рецепт, прочитай его»: имя второго стоит в первом. Пока мозг ничего
        // чужого не читал, это просто свой файл хозяина, и назовёт его [`Self::decide_by_sense`].
        let PdfOp::Read { file } = &**op else {
            return false;
        };
        run.origin == Origin::Model { foreign_seen: true }
            && !names_passwords(file.as_str())
            && in_his_words(file.as_str(), self.smart.foreign().text)
            && self.he_asked(
                "read one more file that is named in what he told the assistant to read",
                cancel,
            )
    }

    /// Имя сайта стоит на экране, но чужого текста мозг не читал и картинки не видел: только
    /// заголовки и подписи. «Открой сайт питона» при окне «Python 3.12» решает хозяин.
    fn address_from_title(&self, req: &ActionRequest) -> bool {
        only_host_seen(&req.kind, self.his_words())
            && matches!(
                req.origin,
                Origin::Model {
                    foreign_seen: false
                }
            )
            && self.smart.page().is_none()
            && !self.smart.foreign().pictured
            && !self.exec.letters_seen()
    }

    /// Отказ или вопрос хозяину вместо исполнения строки `text`; план на этом останавливается.
    pub(super) fn refuse_action(
        &self,
        req: ActionRequest,
        text: &str,
        decision: &PolicyDecision,
        run: &mut Run<'_>,
    ) -> Flow {
        if let PolicyDecision::Deny(why) = decision
            && self.denied_back(*why, &req.kind, text, run)
        {
            return run.stop();
        }
        run.heard_refusal(text);
        match decision {
            PolicyDecision::Ask => {
                // Вопрос звучит последним: о пропаже хозяин слышит до него.
                run.own_lost_before_asking();
                run.say(&self.question(&req.kind));
                // Вопрос запоминается движком по окончании плана (там он единственный хозяин).
                run.pending = Some(req);
                run.asks(text, self.smart.foreign());
            }
            PolicyDecision::Deny(
                why @ (DenyReason::PutOff
                | DenyReason::AnotherDay
                | DenyReason::ClosedByOwner
                | DenyReason::WhichChat),
            ) => {
                run.say(reply::denied(*why));
            }
            _ if super::walk::step_of(&req.kind).is_some() => run.say(reply::NOT_NAMED),
            _ if run.read_text() => {
                let why = run.rounds.as_ref().map(|r| r.read_only());
                run.say(why.unwrap_or(reply::SITE_READ_ONLY));
            }
            _ if matches!(&req.kind, ActionKind::Pdf { op } if matches!(**op, PdfOp::Read { .. })) =>
            {
                run.say(reply::PDF_NOT_NAMED);
            }
            // Ещё один взгляд ничего не меняет: об ответе или его отсутствии скажет конец плана.
            _ if drops_reminder(&req.kind) => run.say(reply::REMINDER_KEPT),
            _ if self.smart.page().is_some() && matches!(req.kind, ActionKind::LookImage) => {}
            _ if self.smart.page() == Some(PageAsked::Error) => run.say(reply::ERROR_READ_ONLY),
            _ if self.smart.page().is_some() => run.say(reply::PAGE_READ_ONLY),
            _ => run.say(reply::DENIED),
        }
        run.stop()
    }

    /// Мозг забыл назвать программу («draw увеличь цены в таблице»), а впереди документ: это
    /// правка документа, а не картинка поверх него.
    fn aim_at_document(&self, kind: ActionKind) -> ActionKind {
        let ActionKind::Draw {
            app,
            by_hand: false,
            topic,
        } = &kind
        else {
            return kind;
        };
        if app.is_some() {
            // «Плата теперь пять тысяч» перед договором: слов о документе нет, но речь о нём.
            if *app == self.exec.foreground_app()
                && !self.check_task.is_empty()
                && !alfred_intent::may_want_picture(self.his_words())
                && !alfred_intent::wants_picture(topic.as_str())
            {
                self.exec.about_open();
            }
            return kind;
        }
        let front = self.exec.foreground_app().filter(|_| {
            !alfred_intent::wants_picture(topic.as_str())
                && !alfred_intent::wants_picture(self.his_words())
        });
        match front {
            Some(app) if matches!(app.as_str(), "excel" | "word" | "powerpoint") => {
                ActionKind::Draw {
                    app: Some(app),
                    by_hand: false,
                    topic: topic.clone(),
                }
            }
            _ => kind,
        }
    }

    /// «Нажми на странице» там, где страница не Альфреда, это нажатие в окне впереди. Мозг путает
    /// `click` и `press`, а браузер Альфреда этой страницы не знает и поднимал ради щелчка второе,
    /// пустое окно (24.12). `planned`: строка мозга, а он видел экран: страницы Альфреда там не было,
    /// значит, речь об окне впереди, какое бы оно ни было.
    pub(crate) fn click_in_front(&self, kind: ActionKind, planned: bool) -> ActionKind {
        match kind {
            ActionKind::ClickText { text }
                if !self.exec.on_site()
                    && (self.exec.page_in_front()
                        || planned && self.exec.page_site().is_none()) =>
            {
                ActionKind::Press {
                    app: None,
                    target: text,
                }
            }
            kind => kind,
        }
    }

    /// «Удали один герб», а гербов три: мозг взял первый попавшийся, и тот ушёл в Корзину (25.12).
    /// Подходят по словам хозяина и другие файлы, а из просьбы не видно, который из них: удаляется
    /// названное им самим, и о выборе спросят его.
    fn as_he_called(&self, kind: ActionKind, cancel: &CancelToken) -> ActionKind {
        /// Дело для судьи: файлов он не видит, но слышит, отличил ли хозяин один от других.
        const PICKED: &str = "move files to the Recycle Bin, where he said which of several alike \
            files he means: all of them, this one, or the one with some name, age, order, size, \
            place or content";
        let ActionKind::DeleteFile { query } = &kind else {
            return kind;
        };
        let Some(said) = said_of_name(query.as_str(), self.his_words()) else {
            return kind;
        };
        let alike = self.exec.files_called(&said);
        // Подошёл один: выбирать не из чего, а если это другой файл («кот.jpg» вместо «кот и море.mp3»),
        // то в Корзину ушёл бы не тот, без вопроса.
        if alike.names.len() < 2 || self.he_asked(PICKED, cancel) {
            return kind;
        }
        ActionKind::DeleteFile {
            query: Target::new(&said),
        }
    }

    /// Защита и исполнение одного действия.
    pub(super) fn step_action(
        &self,
        kind: ActionKind,
        text: &str,
        cancel: &CancelToken,
        run: &mut Run<'_>,
    ) -> Flow {
        let kind = self.aim_at_document(self.start_of_site(kind, run));
        let kind = self.click_in_front(kind, !run.on_site());
        let kind = self.as_he_called(owners_choice(kind, self.his_words()), cancel);
        // Каждый вопрос это секунды ожидания, и неудачный тоже.
        if is_lookup(&kind) && run.asked >= MAX_ASKED {
            if run.rounds.is_some() {
                return self.over_limit(&kind, text, run);
            }
            run.say(reply::ASK_THE_REST);
            return run.stop_for(EndedBy::Limit);
        }
        // Перед рискованным шагом, после него и перед действием вне окна впереди — взгляд на
        // сделанное.
        let risk = risky(&kind, text);
        let due = risk || run.group.is_risky() || !in_front_window(&kind);
        if due && self.check_group(cancel, run) == Flow::Stop {
            return Flow::Stop;
        }
        if risk && let Ok(Some(front)) = self.exec.desktop().foreground() {
            self.warm_check(front, run);
        }
        let (req, decision) = self.decide_action(kind, cancel, run);
        match decision {
            PolicyDecision::Allow => {
                run.m.mark(
                    self.exec.clock().now(),
                    Stage::ActionStarted,
                    &mut run.events,
                );
                // Поиск ответа длится секунды: хозяин слышит, что дело идёт. Ответ, который искали, пока
                // мозг думал, прозвучит раньше этих слов.
                let early = run.asked == 0 && self.exec.answer_ready(&req.kind);
                if is_lookup(&req.kind) {
                    if run.asked == 0 && !early {
                        run.say(reply::LOOKING_UP);
                    }
                    run.asked += 1;
                }
                let (outcome, detail) = run_one(&self.exec, &req, cancel);
                let detail = self.fact_or_page(detail);
                run.m
                    .mark(self.exec.clock().now(), Stage::ActionDone, &mut run.events);
                let look = unproven(&req.kind, &outcome);
                // Шаг не вышел: об этом уже сказано, смотреть на накопленное незачем.
                if !outcome.is_success() {
                    run.group.take();
                }
                let flow = self.finish_action(&req, text, outcome, detail, run);
                self.answered_whole(&req.kind, early, run);
                let Some(window) = look.filter(|_| flow == Flow::Go) else {
                    return flow;
                };
                if self.check.is_none() || self.check_task.is_empty() {
                    return flow;
                }
                run.weak_step();
                // Один снимок показывает одно окно: шаги прежнего окна смотрим до новых. Мозг, который
                // работает по снимкам, увидит их и сам, в следующем же круге: второй взгляд посреди
                // дела только держал бы его.
                if run.group.other_window(window) {
                    if run.rounds.is_some() && self.smart.foreign().pictured {
                        run.group.take();
                    } else if self.check_group(cancel, run) == Flow::Stop {
                        return Flow::Stop;
                    }
                }
                self.warm_check(window, run);
                run.group.push(window, req.id, text.trim(), risk);
                flow
            }
            other => {
                // Не спрашиваем «да» на следующий шаг, не проверив предыдущие.
                if self.check_group(cancel, run) == Flow::Stop {
                    return Flow::Stop;
                }
                if super::walk::step_of(&req.kind)
                    .is_some_and(|step| self.walk_redirected(step, text, run))
                {
                    return run.stop();
                }
                self.refuse_action(req, text, &other, run)
            }
        }
    }

    /// Итог исполненного действия: строка навыка, речь, прочитанная страница, событие.
    pub(super) fn finish_action(
        &self,
        req: &ActionRequest,
        text: &str,
        outcome: ActionOutcome,
        detail: Option<Detail>,
        run: &mut Run<'_>,
    ) -> Flow {
        if matches!(&detail, Some(Detail::Drawn(drew)) if !drew.whole()) {
            run.partly.push(run.lines.len());
        }
        run.lines.push(text.trim().into());
        run.record_step(req, &outcome, text);
        self.record_unseen(req, &outcome, text, run);
        if outcome.is_success() {
            run.pay(&req.kind, text);
            if leads_to_input(&req.kind) {
                run.input = InputPlace::Current;
            }
        } else if !matches!(outcome, ActionOutcome::Unknown)
            && (leads_to_input(&req.kind) || matches!(req.kind, ActionKind::AppCommand { .. }))
        {
            run.input = if opens_window(&req.kind) {
                InputPlace::NoWindow
            } else {
                InputPlace::Lost
            };
        }
        self.exec.note_screen_action(&req.kind, &outcome);
        let again = self.look_again(&req.kind, text, &outcome, run);
        run.hand_answers(&req.kind, &outcome, detail.as_ref());
        self.leaf_step(&req.kind, text, &outcome, detail.as_ref());
        if outcome.is_success() {
            run.deed_done(&req.kind, detail.as_ref(), text);
            self.turned_page(&req.kind, run);
        }
        if again {
            // Не нашёл: не жалуемся, а смотрим заново. Остаток плана писался под другой экран.
            run.events.push(TurnEvent::Outcome {
                action: req.id,
                outcome,
            });
            return run.stop();
        }
        if outcome.is_success()
            && let Some(from) = self.moved_away(&req.kind, run)
        {
            run.say(&from);
        }
        self.tell_step(req, &outcome, detail.as_ref(), run);
        // Страница прочитана. План без кругов считает всё дальнейшее возможным её отголоском, а в деле
        // по кругам мозг прочтёт её только со следующим ответом ([`Answers::after_foreign`]).
        //
        // [`Answers::after_foreign`]: super::answer::Answers::after_foreign
        match detail {
            Some(Detail::Page(page)) => {
                let answer = is_lookup(&req.kind) && (run.answers > 0 || run.page.is_none());
                run.answers = if answer { run.answers + 1 } else { 0 };
                run.page = Some(match run.page.take() {
                    Some(first) if run.answers > 1 => {
                        ForeignText::new(format!("{} {}", first.expose(), page.expose()))
                    }
                    _ => page,
                });
                if run.rounds.is_none() {
                    run.origin = Origin::Model { foreign_seen: true };
                }
            }
            Some(Detail::Pdf(document)) => return paper_read(*document, req, text, outcome, run),
            // Список результатов только озвучивается: что открыть, модель решила до него.
            Some(Detail::Results(list)) => run.page = Some(list),
            Some(Detail::Folder(told)) if !told.names.is_empty() => {
                run.hears_names(&req.kind, told);
            }
            // Ответ о документе собран из его ячеек: в историю и к мозгу он не идёт.
            // И ответ после удачной правки, и имена того, что уйдёт в Корзину: слышны до «да».
            Some(d @ (Detail::Drawn(_) | Detail::Each(_))) => reply_world::hear(d, &mut run.page),
            _ => {}
        }
        // Ввод идёт по порядку: после сорванной клавиши или текста остаток лёг бы не туда
        // («раз», Enter не прошёл, «два» вышло бы «раздва»).
        let broken = !outcome.is_success() && is_input(&req.kind);
        // Готовый способ писался под экран, на котором каждый шаг вышел: без одного из них
        // остальные попали бы уже не туда. «Программа ещё думает» тоже не вышел.
        let off_script = self.smart.replays() && !crate::smart::proven(&outcome);
        // Хозяин занял окно или печатает: остаток плана не его, и экран мозгу не отдаём.
        let waits = matches!(outcome, ActionOutcome::Failed(FailReason::WaitingForOwner));
        let stop = broken
            || off_script
            || waits
            || matches!(outcome, ActionOutcome::Cancelled { .. })
            || self.exec.owner_took_over();
        run.events.push(TurnEvent::Outcome {
            action: req.id,
            outcome,
        });
        match (stop, waits) {
            (false, _) => Flow::Go,
            (true, true) => run.stop_for(EndedBy::Question),
            (true, false) => run.stop(),
        }
    }
}

/// Шаг свободной мыши или клавиша между такими шагами (сменить кисть, отпустить выделение).
fn by_mouse(kind: &ActionKind, run: &Run<'_>) -> bool {
    match kind {
        ActionKind::Mouse { .. } => true,
        ActionKind::Key { .. } => run.rounds.as_ref().is_some_and(|r| r.by_eye()),
        _ => false,
    }
}
