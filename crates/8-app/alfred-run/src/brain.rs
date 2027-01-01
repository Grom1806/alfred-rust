//! Мозг цикла: любой провайдер через `alfred_brains` (маршрутизатор), стрим и спекуляция.

use std::time::{Duration, Instant};

use alfred_brains::{Brain as Model, BrainRequest, ModelError, ScreenText};
use alfred_claude::{BrainEvent, TurnStats};
use alfred_domain::{Origin, PAGE_MARK, SITE_MARK};
use alfred_turn::{CancelToken, TurnConfig};

use crate::chunks::RouterChunks;
use crate::prompt::PromptSource;
use crate::spec::{Decision, Speculator, drain};

/// Столько поднятый мозг ждёт следующей просьбы.
const IDLE: Duration = Duration::from_mins(15);

/// Мозг и автомат спекуляции; принадлежат циклу.
pub struct Brain {
    pub(crate) model: Box<dyn Model>,
    source: Watched,
    pub(crate) spec: Speculator,
    /// Когда хозяин попросил и сколько кругов с тех пор было.
    asked: Instant,
    rounds: u8,
    /// Когда его звали последний раз; `None`: процесс отпущен или ещё не поднимался.
    called: Option<Instant>,
}

/// Источник запросов, который замечает, что мозгу показали страницу: её текст или имена из браузера.
struct Watched {
    inner: Box<dyn PromptSource>,
    page: bool,
    /// К словам хозяина хоть раз добавили что-то о нём из памяти.
    owner: bool,
    /// Ответ из интернета, который хозяин услышал, а мозг не читал.
    heard: Option<String>,
}

impl PromptSource for Watched {
    fn request(&mut self, text: &str) -> BrainRequest {
        let req = self.inner.request(text);
        self.owner |= !text.is_empty() && req.user != text;
        req
    }

    fn set_screen(&mut self, screen: Option<ScreenText>) {
        self.page |= (screen.as_ref())
            .is_some_and(|s| [SITE_MARK, PAGE_MARK].iter().any(|m| s.full.contains(m)));
        let heard = self.heard.as_deref().unwrap_or_default();
        self.inner.set_screen(screen.map(|mut s| {
            s.full.insert_str(0, heard);
            s
        }));
    }

    fn note(&mut self, phrase: &str, plan: Option<&alfred_turn::PlanReply>) {
        self.inner.note(phrase, plan);
    }

    fn done_without(&mut self, phrase: &str, events: &[alfred_domain::TurnEvent]) {
        self.inner.done_without(phrase, events);
    }

    fn talked(&mut self) {
        (self.page, self.heard) = (false, None);
        self.inner.talked();
    }

    fn take_notice(&mut self) -> Option<&'static str> {
        self.inner.take_notice()
    }

    fn forget_talk(&mut self) {
        (self.page, self.heard) = (false, None);
        self.inner.forget_talk();
    }
}

/// Откуда взять контекст экрана, когда запрос действительно уходит мозгу. Вызывается только
/// тогда, когда запрос собирается; спекуляция, которая переиспользована, его не требует.
pub type ScreenSource<'a> = &'a mut dyn FnMut() -> Option<ScreenText>;

/// Итог отправки финальной фразы.
pub enum Prepared {
    /// Совпала спекуляция: её накопленные события.
    Reused(Vec<BrainEvent>),
    /// Фраза отправлена заново.
    Sent,
}

impl Brain {
    /// Мозг над провайдером (обычно `BrainRouter`); спекуляция по настройкам хода.
    #[must_use]
    pub fn new(model: Box<dyn Model>, source: Box<dyn PromptSource>, cfg: &TurnConfig) -> Self {
        Self {
            model,
            source: Watched {
                inner: source,
                page: false,
                owner: false,
                heard: None,
            },
            spec: Speculator::new(cfg),
            asked: Instant::now(),
            rounds: 0,
            called: None,
        }
    }

    /// Поднять мозг до первой фразы: процесс запускается, пока хозяин ещё молчит.
    pub fn warm(&mut self) {
        let system = self.source.request("").system;
        self.model.warm(&system);
    }

    /// Хозяин обращается к Альфреду: отпущенный мозг поднимается, пока он договаривает.
    pub(crate) fn wake(&mut self, now: Instant) {
        if self.called.replace(now).is_none() {
            self.warm();
        }
    }

    /// Мозг давно не звали: отпустить процесс, он держит сотни мегабайт. Недавний разговор мозг
    /// помнит и без него.
    pub(crate) fn rest(&mut self, now: Instant) {
        let idle = |at: Instant| now.saturating_duration_since(at) > IDLE;
        if self.called.take_if(|at| idle(*at)).is_some() {
            // Забытая догадка ждала бы конца ответа от закрытого процесса.
            self.drop_speculation();
            self.model.rest();
        }
    }

    /// Имя провайдера, который ведёт ход (для строки «мозг: …»).
    #[must_use]
    pub fn model_name(&self) -> Box<str> {
        self.model.info().name
    }

    /// Финальная фраза: взять заранее начатую спекуляцию или отправить текст заново.
    pub fn prepare(&mut self, text: &str) -> Result<Prepared, ModelError> {
        self.prepare_with(text, &mut || None)
    }

    /// То же, что [`Brain::prepare`], но со свежим контекстом экрана: `screen` вызывается только
    /// если фраза уходит мозгу заново. Совпавшая спекуляция уже несёт экран, снятый вместе с ней,
    /// и таблицу номеров не перезаписывает.
    pub fn prepare_with(
        &mut self,
        text: &str,
        screen: ScreenSource<'_>,
    ) -> Result<Prepared, ModelError> {
        (self.asked, self.rounds) = (Instant::now(), 0);
        // Начало этой же фразы мозг уже слышал: он продолжает с ней тот же разговор.
        let same_deed = self.spec.grew_into(text);
        match self.spec.on_final(text, &mut *self.model) {
            Decision::Reuse(buf) => Ok(Prepared::Reused(buf)),
            Decision::Fresh => {
                self.source.set_screen(screen());
                let mut req = self.source.request(text);
                req.same_deed = same_deed;
                self.model.start(&req)?;
                Ok(Prepared::Sent)
            }
        }
    }

    /// Следующий круг того же дела: та же фраза, но свежий экран с итогами шагов. `false` — мозг
    /// не принял запрос.
    pub fn next_round(&mut self, text: &str, screen: alfred_turn::ScreenBuilt) -> bool {
        self.source.heard = None;
        self.source.set_screen(Some(crate::screen_text(screen)));
        let mut req = self.source.request(text);
        req.same_deed = true;
        self.model.start(&req).is_ok()
    }

    /// Устойчивая частичная фраза: спекуляция мозга. `true`, если она начата.
    pub fn on_stable_partial(&mut self, text: &str, origin: Origin) -> Result<bool, ModelError> {
        self.on_stable_partial_with(text, origin, &mut || None)
    }

    /// То же, что [`Brain::on_stable_partial`], но запрос спекуляции несёт свежий экран.
    pub fn on_stable_partial_with(
        &mut self,
        text: &str,
        origin: Origin,
        screen: ScreenSource<'_>,
    ) -> Result<bool, ModelError> {
        self.spec
            .on_stable_partial(text, origin, &mut *self.model, &mut self.source, screen)
    }

    /// Видел ли мозг страницу с прошлого такого вопроса, хотя бы в брошенной догадке.
    pub(crate) const fn read_page(&mut self) -> bool {
        std::mem::replace(&mut self.source.page, false)
    }

    /// Знает ли он что-то о хозяине из памяти: такой рассказ на диск не идёт.
    pub(crate) const fn knows_owner(&self) -> bool {
        self.source.owner
    }

    /// Фраза выросла: догадка по её началу больше не нужна (см. `Speculator::outgrown`).
    pub fn outgrown(&mut self, text: &str) {
        self.spec.outgrown(text, &mut *self.model);
    }

    /// Прерванную догадку мозг ещё не отпустил (см. `Speculator::letting_go`).
    pub(crate) fn letting_go(&mut self) -> bool {
        self.spec.letting_go(&mut *self.model)
    }

    /// Отвечает другой мозг: догадка по этой фразе не нужна (см. `Speculator::dismiss`).
    pub(crate) fn dismiss(&mut self) {
        self.spec.dismiss(&mut *self.model);
    }

    /// Дело кончено: отдать фразу хозяина памяти (см. [`PromptSource::note`]), а мозгу велеть забыть
    /// увиденное чужое. Недочитанный ход сначала прерывают ([`Brain::abort_turn`]).
    pub fn note(&mut self, phrase: &str, plan: Option<&alfred_turn::PlanReply>) {
        // Во втором круге мозг прочитал бы ответ сам.
        let unread = plan.filter(|_| self.rounds < 2);
        self.source.heard = unread.and_then(alfred_turn::heard_from_web);
        self.source.note(phrase, plan);
        self.spec.goes_on = false;
        self.model.deed_over();
    }

    /// Начало фразы сделано, а её конец продолжит тот же разговор. Память узнает о ней потом, о всей
    /// ([`Self::note`]).
    pub(crate) fn head_over(&mut self, plan: &alfred_turn::PlanReply) {
        self.spec.goes_on = true;
        self.source.heard = (self.rounds < 2)
            .then(|| alfred_turn::heard_from_web(plan))
            .flatten();
    }

    /// Фраза была не делом, а началом беседы: увиденное мозг забывает, как после дела, а память хозяина
    /// о ней не узнаёт.
    pub(crate) fn leave_deed(&mut self) {
        self.source.talked();
        self.model.deed_over();
    }

    /// Помнит ли его процесс прежние реплики (см. [`Model::recalls`]).
    pub(crate) fn recalls(&self) -> bool {
        self.model.recalls()
    }

    /// Просьбу исполнил код или навык, мозг её не слышал.
    pub fn done_without(&mut self, phrase: &str, events: &[alfred_domain::TurnEvent]) {
        self.source.done_without(phrase, events);
    }

    /// Что сказать хозяину после хода, один раз.
    pub fn take_notice(&mut self) -> Option<&'static str> {
        self.source.take_notice()
    }

    /// «Забудь»: сказанное не должно остаться и в живом разговоре мозга.
    pub fn forget_talk(&mut self) {
        self.drop_speculation();
        self.source.forget_talk();
        self.model.forget_talk();
    }

    /// Бросить спекуляцию («стоп»): пустая фраза не совпадёт, ход будет прерван.
    pub fn drop_speculation(&mut self) {
        let _ = self.spec.on_final("", &mut *self.model);
    }

    /// Куски ответа для `run_plan`; `buffered` - события спекуляции.
    pub fn chunks<'a>(
        &'a mut self,
        cancel: &'a CancelToken,
        buffered: Vec<BrainEvent>,
    ) -> RouterChunks<'a> {
        self.rounds = self.rounds.saturating_add(1);
        let mut chunks = RouterChunks::new(&mut *self.model, cancel, buffered);
        (chunks.nth, chunks.at) = (self.rounds, self.asked.elapsed());
        chunks
    }

    /// Итог выброшенной спекуляции: токены потрачены зря.
    pub fn take_wasted(&mut self) -> Option<TurnStats> {
        self.spec.take_wasted()
    }

    /// Прервать текущий ход и дочитать его хвост, чтобы он не достался следующему.
    pub fn abort_turn(&mut self) {
        self.model.interrupt();
        let _ = drain(&mut *self.model);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use alfred_brains::{BrainRequest, ModelInfo, Trust};
    use alfred_domain::{ActionKind, Target, TurnEvent};
    use alfred_turn::PlanReply;

    use super::*;
    use crate::StaticPrompt;

    /// Мозг, который запоминает запросы и молчит; конец дела виден среди них строкой [`OVER`].
    struct Spy {
        seen: Arc<Mutex<Vec<BrainRequest>>>,
        /// Итог прерванного хода.
        tail: Option<BrainEvent>,
    }
    const OVER: &str = "дело кончено";

    impl Model for Spy {
        fn start(&mut self, req: &BrainRequest) -> Result<(), ModelError> {
            self.seen.lock().unwrap().push(req.clone());
            Ok(())
        }
        fn next_event(&mut self, _: Duration) -> Option<BrainEvent> {
            self.tail.take()
        }
        fn interrupt(&mut self) {
            self.tail = Some(BrainEvent::Done(TurnStats::default()));
        }
        fn deed_over(&mut self) {
            self.seen.lock().unwrap().push(BrainRequest::new("", OVER));
        }
        fn info(&self) -> alfred_brains::ModelInfo {
            ModelInfo {
                name: "spy".into(),
                trust: Trust::Local,
                ctx_tokens: 1,
            }
        }
    }

    fn brain() -> (Brain, Arc<Mutex<Vec<BrainRequest>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let b = Brain::new(
            Box::new(Spy {
                seen: Arc::clone(&seen),
                tail: None,
            }),
            Box::new(StaticPrompt::new("sys")),
            &TurnConfig::default(),
        );
        (b, seen)
    }

    fn screen(tag: &str) -> ScreenText {
        ScreenText {
            full: format!("#1 {tag}"),
            redacted: "кнопок 1".into(),
            image: None,
        }
    }

    #[test]
    fn a_page_is_noticed_once() {
        let (mut b, _) = brain();
        for (seen, page) in [(SITE_MARK, true), (PAGE_MARK, true), ("кнопка", false)] {
            b.prepare_with("сделай как удобнее", &mut || {
                Some(screen(seen))
            })
            .unwrap();
            assert_eq!(b.read_page(), page, "{seen}");
            assert!(!b.read_page());
        }
    }

    #[test]
    fn fresh_phrase_carries_the_screen_and_the_next_one_does_not_inherit_it() {
        let (mut b, seen) = brain();
        let mut calls = 0;
        b.prepare_with("открой что-то", &mut || {
            calls += 1;
            Some(screen("первый"))
        })
        .unwrap();
        assert_eq!(calls, 1);
        b.prepare("вторая фраза").unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(
            seen[0].screen.as_ref().map(|s| s.full.as_str()),
            Some("#1 первый")
        );
        assert!(
            seen[1].screen.is_none(),
            "старый экран не должен переходить в новый ход"
        );
    }

    #[test]
    fn reused_speculation_does_not_ask_for_a_new_screen() {
        let (mut b, seen) = brain();
        let owner = Origin::OWNER_VOICE;
        let mut asked = 0;
        assert!(
            b.on_stable_partial_with(
                "поставь мне что нибудь красивое",
                owner,
                &mut || {
                    asked += 1;
                    Some(screen("спекуляция"))
                }
            )
            .unwrap()
        );
        assert_eq!(asked, 1);
        // Финальная фраза совпала: мозг уже работает, экран не пересобирается.
        let mut again = 0;
        let r = b
            .prepare_with(
                "поставь мне что нибудь красивое",
                &mut || {
                    again += 1;
                    None
                },
            )
            .unwrap();
        assert!(matches!(r, Prepared::Reused(_)));
        assert_eq!(again, 0);
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    /// Погода прозвучала, а мозг её не читал: следующую просьбу он видит вместе с этим ответом, и в
    /// догадке, и в самой фразе. Во втором круге и после «забудь» его уже нет.
    #[test]
    fn an_answer_the_brain_did_not_read_comes_with_the_next_phrase() {
        let (mut b, seen) = brain();
        let looked = |b: &mut Brain| {
            let op = alfred_domain::WebAppOp::Lookup(Target::new("weather Казань tomorrow"));
            let kind = ActionKind::WebApp { op: Box::new(op) };
            let action = alfred_domain::ActionId::new(1);
            let plan = PlanReply {
                text: "Казань: снег.".into(),
                events: vec![TurnEvent::Intent {
                    action,
                    kind,
                    has_tail: false,
                }],
                pending_consent: None,
                ignored: 0,
                page: None,
                lines: Vec::new(),
                partly: Vec::new(),
                more: false,
                foreign: false,
                refused: false,
            };
            b.note("какая завтра погода", Some(&plan));
        };
        looked(&mut b);
        let (guess, whole) = ("а зонт мне завтра брать", "а зонт мне завтра брать с собой");
        let mut now = || Some(screen("окно"));
        assert!(
            b.on_stable_partial_with(guess, Origin::OWNER_VOICE, &mut now)
                .unwrap()
        );
        b.prepare_with(whole, &mut now).unwrap();
        let round = alfred_turn::ScreenBuilt {
            full: "#1 окно".into(),
            redacted: String::new(),
            app: None,
            elements: 1,
            took: Duration::ZERO,
            image: None,
        };
        assert!(b.next_round(whole, round));
        looked(&mut b);
        b.forget_talk();
        b.prepare_with(whole, &mut now).unwrap();
        let seen = seen.lock().unwrap();
        let told = seen.iter().filter_map(|r| r.screen.as_ref());
        let told: Vec<bool> = told
            .map(|s| s.full.starts_with("до этого") && s.full.contains("«Казань: снег.»\n#1 окно"))
            .collect();
        assert_eq!(told, [true, true, false, false]);
    }

    /// Разговор мозга продолжают только круг дела и фраза, начало которой уже ушло ему догадкой.
    /// Любая другая просьба начинает новое дело, а о конце прежнего мозг узнаёт сразу.
    #[test]
    fn only_a_round_and_a_grown_phrase_continue_the_deed() {
        let (mut b, seen) = brain();
        let guess = "поставь мне что нибудь";
        let whole = "Поставь мне что нибудь красивое.";
        let another = "напиши письмо Ивану";
        assert!(b.on_stable_partial(guess, Origin::OWNER_VOICE).unwrap());
        b.prepare(whole).unwrap();
        let round = alfred_turn::ScreenBuilt {
            full: "#1 второй экран".into(),
            redacted: String::new(),
            app: None,
            elements: 1,
            took: Duration::ZERO,
            image: None,
        };
        assert!(b.next_round(whole, round));
        b.note(whole, None);
        assert!(b.on_stable_partial(guess, Origin::OWNER_VOICE).unwrap());
        b.prepare(another).unwrap();
        let seen: Vec<_> = (seen.lock().unwrap().iter())
            .map(|r| (r.user.clone(), r.same_deed))
            .collect();
        let want = [
            (guess, false),
            (whole, true),
            (whole, true),
            (OVER, false),
            (guess, false),
            (another, false),
        ];
        assert_eq!(seen, want.map(|(text, same)| (text.to_owned(), same)));
    }

    /// Прочитанную страницу и снимок движок помнит чужими только для ответа самой догадки, а в
    /// выросшей фразе действия снова разрешены: разговор, где мозг их видел, она не продолжает.
    #[test]
    fn a_grown_phrase_leaves_the_page_and_the_picture_of_the_guess() {
        let page = ScreenText {
            full: format!("{}\nтекст страницы", alfred_domain::SITE_MARK),
            ..screen("")
        };
        let shot = ScreenText {
            image: Some([1_u8].into()),
            ..screen("окно")
        };
        for foreign in [page, shot] {
            let (mut b, seen) = brain();
            let sent = b.on_stable_partial_with(
                "расскажи о чём эта",
                Origin::OWNER_VOICE,
                &mut || Some(foreign.clone()),
            );
            assert!(sent.unwrap());
            b.prepare("расскажи о чём эта статья и сохрани её").unwrap();
            assert!(!seen.lock().unwrap()[1].same_deed);
        }
    }
}
