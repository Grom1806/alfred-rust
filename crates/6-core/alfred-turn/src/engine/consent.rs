//! Согласие: слова «да» и отказа, запомнить вопрос, снять согласие, разобрать ответ.

use alfred_domain::{ActionKind, Origin};
use alfred_exec::Offered;

use super::{
    ActionRequest, Asked, CONSENT_TTL, CancelToken, Chain, Clock, Desktop, IntentLog, Marker,
    NAMES_TTL, PolicyDecision, Rest, Stage, TurnEngine, TurnEvent, TurnInput, TurnReply, reply,
};
use crate::last_word::CallOff;

/// Ответ на «да» и «повтори», когда вопрос уже не ждёт.
pub const QUESTION_STALE: &str = "Вопрос уже устарел, повторите просьбу.";

/// Ответ на «нет».
const NOT_DOING: &str = "Хорошо, не делаю.";

/// Фраза без знаков в нижнем регистре.
fn plain(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Ясное согласие: «да» и слова, которые его только усиливают («да, конечно»); имя рядом не мешает
/// («Альфред, да»). Переспрос («да?») согласием не считается, и «да, давай», «да, делай», «да,
/// можно» тоже: так говорят и другому человеку, а спрашивает Альфред об удалении, оплате и прочем,
/// чего не вернуть.
#[must_use]
pub fn is_yes(text: &str) -> bool {
    const SURE: &[&str] = &[
        "да",
        "подтверждаю",
        "конечно",
        "точно",
        "уверен",
        "уверена",
        "пожалуйста",
    ];
    let said = plain(text);
    let mut words = said
        .split(' ')
        .filter(|w| !crate::is_own_name(&w.replace('ё', "е")));
    !text.contains('?')
        && words
            .next()
            .is_some_and(|w| w == "да" || w == "подтверждаю")
        && words.all(|w| SURE.contains(&w))
}

/// Ответ на вопрос: согласие или прямой отказ.
#[must_use]
pub fn is_consent_answer(text: &str) -> bool {
    is_yes(text) || is_refusal(text)
}

/// Отказ любыми словами: «нет, не надо», «не стоит, спасибо», «передумал». Все слова должны быть
/// об отказе: «нет, закрой хром» это уже новая просьба. Согласие так не расширяется: ошибка в
/// отказе ничего не делает, ошибка в согласии необратима.
pub(crate) fn is_refusal(text: &str) -> bool {
    const NO: &[&str] = &[
        "нет",
        "не",
        "отмена",
        "отмени",
        "отбой",
        "передумал",
        "передумала",
    ];
    const AROUND: &[&str] = &[
        "надо",
        "нужно",
        "стоит",
        "спасибо",
        "пожалуйста",
        "я",
        "альфред",
    ];
    let said = plain(text);
    let mut words = said.split(' ').peekable();
    words.clone().any(|w| NO.contains(&w) && w != "не")
        && words
            .clone()
            .all(|w| NO.contains(&w) || AROUND.contains(&w))
        || (words.next() == Some("не")
            && words.peek().is_some()
            && words.all(|w| NO.contains(&w) || AROUND.contains(&w)))
}

/// Действие идёт в окно впереди: если окно сменилось, согласие относилось не к нему.
fn aims_at_front(kind: &ActionKind) -> bool {
    kind.app().is_none()
        && matches!(
            kind,
            ActionKind::Press { .. }
                | ActionKind::TypeText { .. }
                | ActionKind::EditText { .. }
                | ActionKind::MenuSelect { .. }
                | ActionKind::Toggle { .. }
                | ActionKind::Select { .. }
                | ActionKind::Expand { .. }
                | ActionKind::SetValue { .. }
                | ActionKind::Drag { .. }
                | ActionKind::Mouse { .. }
                | ActionKind::Key { .. }
                | ActionKind::AppCommand { .. }
        )
}

/// Что делать после «да»: программу из каталога поставить, стоящую удалить, посчитанные файлы
/// убрать в Корзину.
fn offered(what: Offered) -> ActionKind {
    match what {
        Offered::Package(pack) if pack.source.stands() => ActionKind::RemovePackage { pack },
        Offered::Package(pack) => ActionKind::InstallPackage { by_id: false, pack },
        Offered::Files(rule) => ActionKind::EachFile { rule },
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Хозяин ответил на вопрос `asked`: спрошенное и то, что он просил после него.
    pub(super) fn consent_turn(
        &mut self,
        mut asked: Asked,
        input: TurnInput<'_>,
        cancel: &CancelToken,
    ) -> TurnReply {
        self.exec.turn_events(true);
        let kind = asked.req.kind.clone();
        let (rest, deed) = (asked.rest.take(), asked.deed.take());
        let mut reply = self.answer(asked, input, cancel);
        self.exec.turn_events(false);
        // Снимки мозга по картинке не переживают ход, как и подписки.
        self.exec.end_task();
        self.remember_answer(&kind, &reply);
        self.amend.word = None;
        // Согласие было, а дело не вышло. Своё дело мозг знает и сам.
        if deed.is_none() {
            let asked = self.amend.last.as_ref().map(|l| l.request.clone());
            self.note_last_word(&asked.unwrap_or_default(), &reply);
        }
        self.ask_next(input.origin, &mut reply);
        if let Some(rest) = rest {
            self.go_on(rest, input, cancel, &mut reply);
        } else if let Some(deed) = deed {
            self.carry_on(*deed, input, cancel, &mut reply);
        }
        reply
    }

    /// «Отмена» после слов кода: снята сама просьба, а не последняя правка в чужом окне.
    pub(super) fn called_off(&mut self, input: TurnInput<'_>) -> Option<TurnReply> {
        if !Self::is_owner(input.origin) || !is_refusal(input.text) {
            return None;
        }
        match self.last_word()?.off {
            CallOff::Request => {
                self.amend.word = None;
                Some(self.plain_reply(input, NOT_DOING))
            }
            CallOff::Question => Some(self.left_to_the_brain(input)),
            CallOff::Deed => None,
        }
    }

    /// Ход-ответ на вопрос: «да» исполняет ровно спрошенное действие, «нет» отменяет.
    fn answer(&mut self, asked: Asked, input: TurnInput<'_>, cancel: &CancelToken) -> TurnReply {
        self.sync_apps();
        self.early.discard();
        let turn = self.ids.turn();
        let m = Marker::new(turn, self.exec.clock().now(), self.cfg.marks);
        let mut events = vec![TurnEvent::Started {
            turn,
            chars: input.text.chars().count(),
        }];
        m.mark(self.exec.clock().now(), Stage::Heard, &mut events);
        let mut run = Chain::default();
        let Asked {
            mut req,
            until,
            front,
            shot,
            fill,
            ..
        } = asked;
        req.turn = turn;
        // О чужом спрашивать не стали бы: о шаге просил сам хозяин, а где судья промолчал, просит этим
        // «да». Его просьбу сейчас заменило «да», и сверить шаг с ней ещё раз уже нельзя.
        if let Origin::Model { foreign_seen } = &mut req.origin {
            *foreign_seen = false;
        }
        self.he_answered(&req.kind, is_yes(input.text));
        if !is_yes(input.text) {
            run.say(NOT_DOING);
        } else if self.now() >= until {
            run.say(QUESTION_STALE);
        } else if aims_at_front(&req.kind) && self.front_window() != front {
            run.say("Окно впереди сменилось, поэтому не делаю.");
        } else {
            if let Some(site) = fill {
                self.exec.let_fill(site);
            }
            let fingerprint = req.kind.fingerprint();
            let now = self.now();
            // Согласие разовое: записали, проверили защитой и тут же израсходовали.
            let granted = self
                .policy
                .grant(fingerprint.clone(), input.origin, now, CONSENT_TTL)
                .is_ok();
            let decision = self.decide(&req);
            self.policy.take(&fingerprint, now);
            events.push(TurnEvent::Policy {
                action: req.id,
                decision: decision.clone(),
            });
            if granted && decision == PolicyDecision::Allow {
                if let Some(shot) = shot {
                    self.exec.bring_shot(*shot);
                }
                let outcome = self.exec.execute_agreed(&req, cancel);
                let detail = self.exec.take_detail();
                run.say(&reply::spoken(
                    &outcome,
                    &req.kind,
                    self.parser.catalog(),
                    detail.as_ref(),
                ));
                if let Some(page) = detail.and_then(crate::reply_world::foreign) {
                    run.page = Some(page);
                }
                events.push(TurnEvent::Outcome {
                    action: req.id,
                    outcome,
                });
            } else {
                run.say(reply::DENIED);
            }
        }
        m.mark(self.exec.clock().now(), Stage::Finished, &mut events);
        events.push(TurnEvent::Finished { turn });
        TurnReply {
            text: run.text,
            events,
            tail: None,
            needs_brain: false,
            pending_consent: None,
            page: run.page,
        }
    }

    /// Спрошенное сделано: дальше то, что хозяин просил после него. Каждое следующее дело решает
    /// та же защита, и согласия на него в сказанном «да» нет.
    fn go_on(
        &mut self,
        Rest { whole, text }: Rest,
        input: TurnInput<'_>,
        cancel: &CancelToken,
        reply: &mut TurnReply,
    ) {
        if !reply.went_well() || cancel.is_cancelled() {
            return;
        }
        let origin = input.origin;
        let more = self.handle(
            TurnInput {
                text: &text,
                origin,
            },
            cancel,
        );
        if let Some(rest) = self.asked.as_mut().and_then(|a| a.rest.as_mut()) {
            rest.whole.clone_from(&whole);
        }
        self.resumed = Some(whole);
        if !more.text.is_empty() {
            reply.text.push(' ');
            reply.text.push_str(&more.text);
        }
        reply.events.extend(more.events);
        reply.tail = if more.needs_brain {
            Some(text)
        } else {
            more.tail
        };
        reply.pending_consent = more.pending_consent;
        reply.page = more.page.or_else(|| reply.page.take());
    }

    /// Программа, найденная по строке мозга, становится обычным вопросом: «да» хозяина поставит
    /// или удалит ровно её. Вопрос о ней последний, поэтому прежний снимается.
    pub(super) fn take_offer(&mut self, origin: alfred_domain::Origin) {
        let mut found = self.exec.take_offer().into_iter();
        let Some((pack, at)) = found.next() else {
            return;
        };
        self.asked = None;
        self.packs = found.map(|(pack, _)| pack).collect();
        if !Self::is_owner(origin) {
            return;
        }
        let wait = match pack {
            Offered::Files(_) => NAMES_TTL,
            Offered::Package(_) => CONSENT_TTL,
        };
        let until = self.base.checked_add(at + wait);
        self.asked = Some(Asked {
            req: ActionRequest {
                id: self.ids.action(),
                turn: self.ids.turn(),
                kind: offered(pack),
                origin,
            },
            until: until.unwrap_or(self.base),
            front: None,
            rest: None,
            deed: None,
            shot: None,
            fill: None,
        });
    }

    /// Хозяин ответил о программе: спросить о следующей из найденных тем же планом.
    fn ask_next(&mut self, origin: alfred_domain::Origin, reply: &mut TurnReply) {
        let Some(pack) = self.packs.pop_front() else {
            return;
        };
        let req = ActionRequest {
            id: self.ids.action(),
            turn: self.ids.turn(),
            kind: offered(pack),
            origin,
        };
        reply.text.push(' ');
        reply.text.push_str(&self.question(&req.kind));
        self.remember_question(req.clone());
        reply.pending_consent = Some(req);
    }

    /// Окно закрыто, а программа осталась у часов: закрыть ли её совсем. Просьба и так исполнена,
    /// «да» только продолжает её.
    pub(super) fn ask_to_end(&mut self, origin: Origin, reply: &mut TurnReply) {
        let Some(app) = reply.left_running().filter(|_| Self::is_owner(origin)) else {
            return;
        };
        let kind = ActionKind::CloseApp { app: app.clone() };
        reply.text.push_str(" Закрыть совсем?");
        let req = ActionRequest {
            id: self.ids.action(),
            turn: self.ids.turn(),
            kind,
            origin,
        };
        self.remember_question(req);
    }

    /// Можно ли исполнить отложенную просьбу без хозяина (см. [`Parser::may_run_alone`]).
    ///
    /// [`Parser::may_run_alone`]: alfred_intent::Parser::may_run_alone
    pub fn may_run_alone(&mut self, deed: &str) -> bool {
        self.sync_apps();
        self.parser.may_run_alone(deed)
    }

    /// Снять вопрос без исполнения: хозяин сказал другое мимо движка.
    pub fn drop_consent(&mut self) {
        drop(self.exec.take_offer());
        self.packs.clear();
        self.asked = None;
        self.code = None;
    }

    /// `said` прозвучит ещё раз. Был это вопрос, и времени на ответ снова столько же. `false`:
    /// вопрос уже просрочен, и «да» на него ничего не сделает.
    pub fn repeat_question(&mut self, said: &str) -> bool {
        let now = self.now();
        let Some(asked) = self.asked.as_mut().filter(|_| said.contains("«да»")) else {
            return true;
        };
        let waits = asked.until >= now;
        if waits {
            asked.until = now.checked_add(CONSENT_TTL).unwrap_or(now);
        }
        waits
    }

    /// Запомнить вопрос о действии до следующей фразы.
    pub(crate) fn remember_question(&mut self, req: ActionRequest) {
        // «Да» отвечает на последний вопрос: найденная раньше программа его не ждёт.
        drop(self.exec.take_offer());
        let front = if aims_at_front(&req.kind) {
            self.front_window()
        } else {
            None
        };
        let now = self.now();
        let until = now.checked_add(CONSENT_TTL).unwrap_or(now);
        let shot = matches!(req.kind, ActionKind::Mouse { .. })
            .then(|| self.exec.keep_shot())
            .flatten();
        let fill = self.mine_site(&req.kind);
        self.asked = Some(Asked {
            req,
            until,
            front,
            rest: None,
            deed: None,
            shot: shot.map(Box::new),
            fill,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{is_consent_answer, is_yes};

    #[test]
    fn refusal_is_wide_and_consent_is_narrow() {
        for t in ["Да.", "да, конечно", "Да, точно, Альфред"] {
            assert!(is_yes(t), "{t}");
        }
        for t in [
            "да?",
            "давай",
            "да, давай",
            "да, можно",
            "да нет",
            "да, но потом",
            "конечно",
        ] {
            assert!(!is_yes(t), "{t}");
        }
        for t in ["Нет, не надо.", "не стоит, спасибо", "я передумал", "отбой"]
        {
            assert!(is_consent_answer(t) && !is_yes(t), "{t}");
        }
        for t in ["да", "Альфред, да.", "Да, Алфред"] {
            assert!(is_yes(t), "{t}");
        }
        assert!(!is_yes("Альфред, да?") && !is_yes("Альфред"));
        for t in ["нет, закрой хром", "не", "спасибо", "", "ну да, наверное"]
        {
            assert!(!is_consent_answer(t), "{t}");
        }
    }
}
