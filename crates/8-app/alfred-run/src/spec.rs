//! Спекуляция над любым мозгом: отправить устойчивый частичный текст, пока хозяин договаривает.
//!
//! Та же логика, что у `alfred_turn::Speculator`, но не привязана к `CliSession`: работает
//! через типаж мозга, то есть и через маршрутизатор. Ответ только копится в буфере; совпала
//! финальная фраза - буфер уходит в `RouterChunks`, не совпала - ход прерывается.

use std::time::{Duration, Instant};

use alfred_brains::{Brain as Model, ModelError, add_spent};
use alfred_claude::{BrainEvent, TurnStats};
use alfred_domain::{Origin, SITE_MARK};
use alfred_intent::Parser;
use alfred_turn::{HALF_DONE, TurnConfig};

use crate::hearing::first_heard;
use crate::prompt::PromptSource;

/// Наименьшее число слов в частичной фразе для спекуляции.
const MIN_WORDS: usize = 2;
/// По стольким фразам с догадками судят, есть ли от них польза.
const JUDGED_PHRASES: u32 = 10;
/// Сколько фраз не гадать, если больше половины догадок не пригодились: потом счёт идёт заново.
const REST_PHRASES: u32 = 20;
/// Предел ожидания конца прерванного хода.
const INTERRUPT_WAIT: Duration = Duration::from_secs(2);
/// Шаг ожидания события при дочитывании.
const DRAIN_STEP: Duration = Duration::from_millis(50);

/// Что делать с финальной фразой.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Decision {
    /// Фраза совпала: отдать эти события и дальше читать живые.
    Reuse(Vec<BrainEvent>),
    /// Спекуляция не подошла (или её не было): отправить финальный текст как обычно.
    Fresh,
}

enum State {
    Idle,
    Running {
        prefix: Box<str>,
        /// С догадкой мозг увидел страницу сайта или снимок окна.
        foreign: bool,
        buf: Vec<BrainEvent>,
        /// Ход уже закончен (`Done` или закрытие): прерывать нечего.
        ended: bool,
        /// Фраза пошла дальше: ход прерван, ответ не нужен, осталось дочитать его конец.
        dropped: bool,
    },
}

/// Автомат спекулятивного хода.
pub(crate) struct Speculator {
    parser: Parser,
    state: State,
    /// Фраз с догадкой и скольким из них она не пригодилась.
    total: u32,
    missed: u32,
    /// Спекуляция выключена настройкой.
    disabled: bool,
    /// Сколько фраз ещё отдыхать.
    rest: u32,
    /// Токены выброшенных спекуляций с прошлого хода: потрачены зря.
    wasted: Option<TurnStats>,
    /// Начало идущей фразы мозг уже сделал: её конец продолжает тот же разговор.
    pub(crate) goes_on: bool,
}

use alfred_fuzzy::tidy as normalize;

/// Просьба и приписка о том, что её начало уже сделал код (`TurnReply::half_done`).
fn parts(said: &str) -> (&str, Option<&str>) {
    said.split_once(HALF_DONE)
        .map_or((said, None), |(words, note)| (words, Some(note)))
}

/// Слова хозяина в том, что отдано мозгу.
fn heard(said: &str) -> &str {
    first_heard(parts(said).0)
}

/// То же ли самое отдано мозгу: и слова, и то, что из них уже сделано.
fn same(a: &str, b: &str) -> bool {
    let ((a, a_note), (b, b_note)) = (parts(a), parts(b));
    normalize(a) == normalize(b) && a_note.map(normalize) == b_note.map(normalize)
}

impl Speculator {
    pub(crate) fn new(cfg: &TurnConfig) -> Self {
        Self {
            parser: Parser::default(),
            state: State::Idle,
            total: 0,
            missed: 0,
            disabled: !cfg.speculate,
            rest: 0,
            wasted: None,
            goes_on: false,
        }
    }

    /// Забрать итог выброшенной спекуляции (один раз): нужен учёту токенов.
    pub(crate) fn take_wasted(&mut self) -> Option<TurnStats> {
        self.wasted.take()
    }

    fn is_running(&self) -> bool {
        matches!(self.state, State::Running { .. })
    }

    /// Устойчивая частичная фраза. `true`, если мозгу отправлена спекуляция.
    ///
    /// Условия: голос хозяина, код фразу не разбирает, не меньше двух слов, другой спекуляции нет.
    pub(crate) fn on_stable_partial(
        &mut self,
        text: &str,
        origin: Origin,
        model: &mut dyn Model,
        source: &mut dyn PromptSource,
        screen: &mut dyn FnMut() -> Option<alfred_brains::ScreenText>,
    ) -> Result<bool, ModelError> {
        // Прежняя догадка уже дочитана, а пауза принесла другой текст: заменить можно без
        // ожидания. Идущий ход не прерываем — перезапуск дороже.
        self.poll(model);
        let stale = matches!(
            &self.state,
            State::Running { prefix, ended: true, dropped, .. }
                if *dropped || !same(prefix, text)
        );
        // Начатую фразу разбор понял до середины: мозгу идёт только остаток.
        let begun = parts(text).1.is_some();
        if self.disabled
            || self.rest > 0
            || (self.is_running() && !stale)
            || !matches!(origin, Origin::Owner { .. })
            || heard(text).split_whitespace().count() < MIN_WORDS
            || (!begun && self.parser.parse(heard(text)).is_some())
        {
            return Ok(false);
        }
        if let State::Running { buf, .. } = std::mem::replace(&mut self.state, State::Idle) {
            self.waste(&buf);
        }
        let seen = screen();
        // Окно, открытое началом фразы, ещё пустое: просьба подождёт её конца.
        if begun && seen.is_none() {
            return Ok(false);
        }
        source.set_screen(seen);
        let mut req = source.request(text);
        req.same_deed = self.goes_on;
        model.start(&req)?;
        self.state = State::Running {
            prefix: text.into(),
            foreign: (req.screen.as_ref())
                .is_some_and(|s| s.image.is_some() || s.full.contains(SITE_MARK)),
            buf: Vec::new(),
            ended: false,
            dropped: false,
        };
        Ok(true)
    }

    /// Хозяин говорит дальше: догадка на полуслове уже не совпадёт с фразой. Прервать её сразу,
    /// а не после фразы: тогда к следующей паузе мозг свободен и может начать с верного текста,
    /// а конец прежнего хода не ждут на глазах у хозяина. Возвращается сразу.
    pub(crate) fn outgrown(&mut self, text: &str, model: &mut dyn Model) {
        let count = |t: &str| t.split_whitespace().count();
        let grown = matches!(
            &self.state,
            State::Running { prefix, dropped: false, .. }
                if count(text) > count(heard(prefix))
                    && normalize(heard(prefix)) != normalize(text)
        );
        if !grown {
            return;
        }
        self.poll(model);
        if let State::Running {
            ended: false,
            dropped,
            ..
        } = &mut self.state
        {
            *dropped = true;
            model.interrupt();
        }
    }

    /// Прерванный ход ещё не дочитан: новую догадку мозг возьмёт, как только его отпустит.
    pub(crate) fn letting_go(&mut self, model: &mut dyn Model) -> bool {
        self.poll(model);
        matches!(
            self.state,
            State::Running {
                dropped: true,
                ended: false,
                ..
            }
        )
    }

    /// Отвечает другой мозг: догадка не нужна, даже готовая. Возвращается сразу, конец ответа
    /// дочитает следующая фраза.
    pub(crate) fn dismiss(&mut self, model: &mut dyn Model) {
        self.poll(model);
        if let State::Running { ended, dropped, .. } = &mut self.state
            && !std::mem::replace(dropped, true)
            && !*ended
        {
            model.interrupt();
        }
    }

    /// За одну фразу догадок может пропасть несколько: токены складываются.
    fn spent(&mut self, s: &TurnStats) {
        add_spent(self.wasted.get_or_insert_default(), s);
    }

    /// Догадка пропала: учесть её токены.
    fn waste(&mut self, buf: &[BrainEvent]) {
        if let Some(BrainEvent::Done(s)) =
            (buf.iter().rev()).find(|e| matches!(e, BrainEvent::Done(_)))
        {
            self.spent(s);
        }
    }

    /// Фраза с догадкой кончилась: пригодилась ли последняя. Прежние, оборванные посреди фразы, не
    /// промах: хозяин сделал паузу и договорил.
    fn judge(&mut self, fits: bool) {
        self.total += 1;
        self.missed += u32::from(!fits);
        if self.total >= JUDGED_PHRASES {
            if self.missed * 2 > self.total {
                self.rest = REST_PHRASES;
            }
            (self.total, self.missed) = (0, 0);
        }
    }

    /// Забрать пришедшие события спекулятивного хода, не ожидая.
    fn poll(&mut self, model: &mut dyn Model) {
        let State::Running { buf, ended, .. } = &mut self.state else {
            return;
        };
        while !*ended {
            let Some(ev) = model.next_event(Duration::ZERO) else {
                break;
            };
            *ended = matches!(ev, BrainEvent::Done(_) | BrainEvent::Closed);
            buf.push(ev);
        }
    }

    /// Начало этой фразы мозг уже слышал, и разговор с ней можно продолжить: он его сделал, или по
    /// нему ушла последняя догадка. После догадки со страницей или снимком нельзя: чужими движок
    /// помнит их только для её ответа. Спрашивают до [`Self::on_final`].
    pub(crate) fn grew_into(&self, text: &str) -> bool {
        match &self.state {
            State::Idle => self.goes_on,
            State::Running { foreign: true, .. } => false,
            State::Running { prefix, .. } => {
                self.goes_on || normalize(heard(text)).starts_with(&normalize(heard(prefix)))
            }
        }
    }

    /// Финальная фраза: переиспользовать спекуляцию или прервать её.
    pub(crate) fn on_final(&mut self, final_text: &str, model: &mut dyn Model) -> Decision {
        self.poll(model);
        self.goes_on = false;
        self.rest = self.rest.saturating_sub(1);
        let State::Running {
            prefix,
            buf,
            ended,
            dropped,
            ..
        } = std::mem::replace(&mut self.state, State::Idle)
        else {
            return Decision::Fresh;
        };
        let failed = buf
            .iter()
            .any(|e| matches!(e, BrainEvent::Done(s) if s.is_error));
        // Взятый ответ начат по экрану догадки: прочитанное на паузе остаётся для него чужим, это
        // помнит движок (`Smart::request_begins`). Любой другой ответ получает новый экран.
        let fits = !failed && !dropped && same(&prefix, final_text);
        self.judge(fits);
        if fits {
            return Decision::Reuse(buf);
        }
        self.waste(&buf);
        if !ended {
            if !dropped {
                model.interrupt();
            }
            if let Some(s) = drain(model) {
                self.spent(&s);
            }
        }
        Decision::Fresh
    }
}

/// Дочитать прерванный ход до `Done`/закрытия или предела ожидания; вернуть итог, если он пришёл.
pub(crate) fn drain(model: &mut dyn Model) -> Option<TurnStats> {
    let started = Instant::now();
    while started.elapsed() < INTERRUPT_WAIT {
        match model.next_event(DRAIN_STEP) {
            Some(BrainEvent::Done(s)) => return Some(s),
            Some(BrainEvent::Closed) => return None,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use alfred_brains::ScreenText;
    use alfred_turn::TurnReply;

    use super::*;
    use crate::chunks::fake::Scripted;
    use crate::prompt::StaticPrompt;

    fn owner() -> Origin {
        Origin::OWNER_VOICE
    }

    #[test]
    fn matching_final_reuses_buffer_and_other_final_drops_it() {
        let cfg = TurnConfig::default();
        let mut src = StaticPrompt::new("sys");
        let mut m = Scripted::new(
            "a",
            vec![
                BrainEvent::TextDelta("say привет\n".into()),
                BrainEvent::Done(TurnStats::default()),
            ],
        );
        let mut s = Speculator::new(&cfg);
        let text = "расскажи мне анекдот";
        assert!(
            s.on_stable_partial(text, owner(), &mut m, &mut src, &mut || None)
                .unwrap()
        );
        // Вторая спекуляция при идущей не запускается.
        assert!(
            !s.on_stable_partial(text, owner(), &mut m, &mut src, &mut || None)
                .unwrap()
        );
        match s.on_final("Расскажи мне анекдот.", &mut m) {
            Decision::Reuse(buf) => assert_eq!(buf.len(), 2),
            Decision::Fresh => panic!("ожидалось переиспользование"),
        }

        let mut m = Scripted::new("a", vec![BrainEvent::Done(TurnStats::default())]);
        assert!(
            s.on_stable_partial(text, owner(), &mut m, &mut src, &mut || None)
                .unwrap()
        );
        assert_eq!(s.on_final("совсем другое", &mut m), Decision::Fresh);
        assert!(s.take_wasted().is_none() || s.take_wasted().is_none());
    }

    #[test]
    fn a_guess_outgrown_by_the_phrase_is_stopped_at_once_and_the_next_pause_guesses_anew() {
        let mut src = StaticPrompt::new("sys");
        // Мозг думает: событий нет, пока ход не прервут.
        let mut m = Scripted::new("a", Vec::new());
        let mut s = Speculator::new(&TurnConfig::default());
        let start = |s: &mut Speculator, m: &mut Scripted, src: &mut StaticPrompt, text: &str| {
            s.on_stable_partial(text, owner(), m, src, &mut || None)
                .unwrap()
        };
        assert!(start(&mut s, &mut m, &mut src, "напиши письмо Ивану"));
        s.outgrown("Напиши письмо Ивану.", &mut m);
        assert!(m.events.is_empty(), "та же фраза: ход идёт");
        let whole = "напиши письмо Ивану про встречу завтра";
        s.outgrown(whole, &mut m);
        // Пауза в конце: мозг свободен и получает всю фразу до её конца.
        assert!(start(&mut s, &mut m, &mut src, whole));
        assert_eq!(m.requests.len(), 2);
        assert!(matches!(s.on_final(whole, &mut m), Decision::Reuse(_)));

        // Прерванный ответ не берётся, даже если слух вернулся к прежним словам.
        assert!(start(&mut s, &mut m, &mut src, "напиши письмо Ивану"));
        s.outgrown(whole, &mut m);
        m.events = [BrainEvent::Done(TurnStats {
            output_tokens: 7,
            ..TurnStats::default()
        })]
        .into();
        assert_eq!(s.on_final("напиши письмо Ивану", &mut m), Decision::Fresh);
        // Токены двух пропавших догадок складываются.
        let done = |output_tokens| TurnStats {
            output_tokens,
            ..TurnStats::default()
        };
        s.waste(&[BrainEvent::Done(done(5))]);
        assert_eq!(s.take_wasted().map(|w| w.output_tokens), Some(12));
    }

    /// Оборванная посреди фразы догадка не промах, если по целой фразе мозг начал и пригодился.
    /// А когда не пригодилась ни разу, гадать перестаём на время.
    #[test]
    fn guessing_rests_only_when_most_phrases_did_not_use_it() {
        let mut src = StaticPrompt::new("sys");
        let mut m = Scripted::new("a", Vec::new());
        let mut s = Speculator::new(&TurnConfig::default());
        let mut start = |s: &mut Speculator, m: &mut Scripted, text: &str| {
            s.on_stable_partial(text, owner(), m, &mut src, &mut || None)
                .unwrap()
        };
        let whole = "напиши письмо Ивану про встречу завтра";
        for _ in 0..JUDGED_PHRASES * 2 {
            assert!(start(&mut s, &mut m, "напиши письмо Ивану"));
            s.outgrown(whole, &mut m);
            assert!(start(&mut s, &mut m, whole));
            assert!(matches!(s.on_final(whole, &mut m), Decision::Reuse(_)));
        }
        for _ in 0..JUDGED_PHRASES {
            assert!(start(&mut s, &mut m, whole));
            assert_eq!(s.on_final("совсем другая просьба", &mut m), Decision::Fresh);
        }
        for _ in 0..REST_PHRASES {
            assert!(!start(&mut s, &mut m, whole));
            assert_eq!(s.on_final(whole, &mut m), Decision::Fresh);
        }
        assert!(start(&mut s, &mut m, whole), "отдохнули");
    }

    /// Приписка о сделанном и варианты слуха это не слова хозяина: фраза растёт и мимо них.
    #[test]
    fn notes_for_the_brain_do_not_hide_that_the_phrase_has_grown() {
        let begun = TurnReply::half_done("открой почту и напиши письмо", "напиши письмо");
        for (guess, longer) in [
            (
                "услышано: напиши письмо маше / напиши письма маше",
                "напиши письма маше про встречу",
            ),
            (&*begun, "открой почту и напиши письмо маше"),
        ] {
            let mut src = StaticPrompt::new("sys");
            let mut m = Scripted::new("a", Vec::new());
            let mut s = Speculator::new(&TurnConfig::default());
            // Окно, которое открыло начало фразы, ещё пустое: догадки нет.
            let sent = s.on_stable_partial(guess, owner(), &mut m, &mut src, &mut || None);
            assert_eq!(sent.unwrap(), guess != begun, "{guess}");
            let mut screen = || {
                Some(ScreenText {
                    full: String::new(),
                    redacted: String::new(),
                    image: None,
                })
            };
            let _ = s.on_stable_partial(guess, owner(), &mut m, &mut src, &mut screen);
            s.outgrown(longer, &mut m);
            assert!(!m.events.is_empty(), "ход прерван: {guess}");
        }
    }

    #[test]
    fn short_or_known_phrases_are_not_speculated() {
        let cfg = TurnConfig::default();
        let mut src = StaticPrompt::new("sys");
        let mut m = Scripted::new("a", Vec::new());
        let mut s = Speculator::new(&cfg);
        assert!(
            !s.on_stable_partial("привет", owner(), &mut m, &mut src, &mut || None)
                .unwrap()
        );
        assert_eq!(m.requests.len(), 0);
    }
}
