//! Что лицо показывает сейчас: события хода и голоса превращаются в одно состояние.
//! Чистая логика: ни процесса, ни часов, время приходит снаружи.

use std::time::{Duration, Instant};

use self::scene::{MUSES, SCENE, Scene};
pub(super) use self::scene::{PER_CHAR, reading};
use self::words::Words;
use super::hidden::{Hidden, Sight, Thing};
use super::talk::Talk;
use super::{ActionId, Cue, Deed, Looks, Part};

/// Сколько ждать слов после клавиши вызова и сколько самой долгой фразы.
const CALLED: Duration = Duration::from_secs(8);
const LONG_PHRASE: Duration = Duration::from_mins(1);
/// Фраза кончилась, а текста нет: шум.
const NO_WORDS: Duration = Duration::from_secs(4);
/// Ход, о конце которого никто не сказал.
const CODE_TURN: Duration = Duration::from_secs(5);
const LONG_TURN: Duration = Duration::from_mins(5);
/// Между шагами одного хода состояние не мигает.
const STEP: Duration = Duration::from_millis(300);
/// Сколько видно «вышло» или «не вышло».
const RESULT: Duration = Duration::from_millis(3200);
/// Сколько виден вопрос, на который хозяин ещё не ответил.
const QUESTION: Duration = Duration::from_secs(30);
/// Собеседник договорил и слушает дальше: лист со словами он подержит сам. Прощание ему держать
/// уже некогда, оно висит дольше.
const NOD: Duration = Duration::from_millis(700);
const PARTING: Duration = Duration::from_millis(1300);
/// Сколько он ждёт слов прощания, если беседа кончилась раньше них.
const FAREWELL: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Rest,
    Listen,
    Think,
    Do,
    Say,
    Ask,
    Done,
    Fail,
}

/// Состояние лица.
#[derive(Debug)]
pub(super) struct Stage {
    shown: Shown,
    /// Когда показанное пора сменить само.
    until: Option<Instant>,
    /// Идёт ход: между делами он «думает».
    turn: bool,
    /// Дела, которые начаты и не кончены.
    running: Vec<ActionId>,
    /// Последнее начатое, его сцена на экране, и чем оно кончилось.
    deed: Option<(ActionId, Deed)>,
    over: Option<bool>,
    /// Строки о делах, которые ещё не отданы: начало и итог видны оба, как бы быстро ни шли.
    deeds: Vec<String>,
    /// Руки попросили проводить окно, и вот есть ли среди этих строк просьба о нём.
    carries: Option<bool>,
    /// Последнее отданное состояние.
    last: Option<String>,
    result: Option<bool>,
    words: Words,
    /// Сказанное было вопросом хозяину.
    asked: bool,
    talk: Talk,
    /// Дела показываются без значков программ.
    is_bare: bool,
    /// Чего хозяин просил не показывать и что он видел последним.
    hidden: Hidden,
    sight: Sight,
    /// Сцена дела, которая стоит над словами о нём.
    scene: Option<Scene>,
}

impl Stage {
    pub(super) fn new(hidden: Hidden) -> Self {
        Self {
            shown: Shown::Rest,
            until: None,
            turn: false,
            running: Vec::new(),
            deed: None,
            over: None,
            deeds: Vec::new(),
            carries: None,
            last: None,
            result: None,
            words: Words::default(),
            asked: false,
            talk: Talk::Off,
            is_bare: false,
            hidden,
            sight: Sight::default(),
            scene: None,
        }
    }

    /// Когда разбудить, если ничего не произойдёт.
    pub(super) const fn until(&self) -> Option<Instant> {
        self.until
    }

    /// Видна ли волна голоса.
    pub(super) fn has_wave(&self) -> bool {
        matches!(self.shown, Shown::Listen | Shown::Say | Shown::Ask) && self.is_seen()
    }

    /// Слушает ли он хозяина: тогда волну качает микрофон.
    pub(super) fn is_listening(&self) -> bool {
        self.shown == Shown::Listen
    }

    /// Что из этого стоит показать знаком поверх чужой картины.
    pub(super) fn over(&self) -> Option<&'static str> {
        match self.shown {
            Shown::Listen if !self.hidden.hides(Part::Wave) => Some("listen"),
            Shown::Think if !self.hidden.hides(Part::Sign) => Some("think"),
            _ => None,
        }
    }

    /// Заметить, что стояло на экране до этого мига; `is_drawn`: это картина рассказа.
    pub(super) fn look(&mut self, is_drawn: bool, now: Instant) {
        let part = if is_drawn {
            Part::Pictures
        } else {
            match self.shown {
                _ if !self.is_seen() => return self.sight.sees(None, now),
                Shown::Listen | Shown::Think | Shown::Say if self.sits() => Part::Talker,
                Shown::Think => Part::Sign,
                Shown::Say | Shown::Ask => Part::Words,
                Shown::Done | Shown::Fail => Part::Marks,
                Shown::Rest | Shown::Listen | Shown::Do => Part::All,
            }
        };
        let scene = self.scene.filter(|_| !is_drawn).map(Scene::thing);
        let part = (part != Part::All).then_some(Thing::Part(part));
        self.sight.sees(scene.or(part), now);
    }

    /// Когда на экране в последний раз была фигура.
    pub(super) fn figure(&self) -> Option<Instant> {
        self.sight.figure()
    }

    pub(super) fn cue(&mut self, cue: &Cue, now: Instant) {
        match cue {
            Cue::Called => self.listen(now + CALLED),
            Cue::Heard => self.listen(now + LONG_PHRASE),
            Cue::Hushed => {
                if self.shown == Shown::Listen {
                    self.until = Some(now + NO_WORDS);
                }
            }
            Cue::Busy { .. } | Cue::Telling => {
                self.turn = true;
                // Сцену прошлого дела сначала досматривают.
                let stays = matches!(self.shown, Shown::Say | Shown::Ask | Shown::Do);
                if self.running.is_empty() && !stays && !self.muses() {
                    let code = matches!(cue, Cue::Busy { long: false });
                    let limit = if code { CODE_TURN } else { LONG_TURN };
                    // Услышанное сразу ушло мозгу: это слова собеседнику, а не ответ на вопрос.
                    if self.talk == Talk::Leaving || !code && self.shown == Shown::Listen {
                        self.talk = self.talk.idle();
                    }
                    self.show(Shown::Think, Some(now + limit));
                }
            }
            Cue::Talk(on) => self.converse(*on, now),
            Cue::Do(id, deed) => {
                self.talk = self.talk.yields(Talk::Works);
                self.words.pass();
                self.running.push(*id);
                let mut deed = deed.clone();
                if self.is_bare {
                    deed.bare();
                }
                self.deed = Some((*id, deed));
                self.over = None;
                if self.shown == Shown::Say {
                    // Он ещё говорит: слова остаются, а сцена встаёт над ними.
                    self.tell();
                } else {
                    self.act(now);
                }
            }
            Cue::Carries(id, window) => {
                self.carries = Some(false);
                if let Some((last, deed)) = &mut self.deed
                    && last == id
                    && self.running.contains(id)
                {
                    deed.rides(Some(*window));
                    self.carries = Some(self.tell());
                    self.scene = self.scene.map(Scene::rides);
                }
            }
            Cue::Result { id, ok, deed } => self.done(*id, *ok, deed.as_ref(), now),
            Cue::TurnDone => {
                self.turn = false;
                if matches!(self.shown, Shown::Think | Shown::Do) && self.running.is_empty() {
                    self.until = Some(now + STEP);
                }
            }
            Cue::SayStart => {
                // Вопрос могли объявить раньше его слов.
                self.asked &= self.words.is_empty();
                self.words.clear();
                if self.talk == Talk::Leaving && self.shown == Shown::Listen {
                    self.until = Some(now + NO_WORDS);
                }
            }
            Cue::Say(chunk) => self.say(chunk, now),
            Cue::NewLine => self.words.break_line(),
            Cue::Ask => {
                if self.shown == Shown::Say {
                    self.shown = Shown::Ask;
                    self.talk = self.talk.yields(Talk::Asks);
                    self.words.rest_for(QUESTION);
                    self.until = self.until.map(|u| u.max(now + QUESTION));
                }
                self.asked = true;
            }
            Cue::Cut | Cue::Stopped => {
                self.turn = false;
                self.running.clear();
                self.result = None;
                if self.talk == Talk::Leaving {
                    self.idle();
                } else {
                    self.hush(now);
                }
            }
            Cue::Hush => self.hush(now),
            Cue::Rest => {
                self.result = None;
                // «Молчу» он ещё скажет, сидя за столом.
                if self.talk != Talk::Leaving {
                    self.talk = Talk::Off;
                    self.idle();
                }
            }
            Cue::Mute(is_mute) => {
                self.words.mute(*is_mute);
                if *is_mute && self.shown == Shown::Say {
                    // Голос пропал посреди ответа: остальное хозяин дочитает.
                    let reads = now + self.words.stand(Scene::after_speech(self.scene));
                    self.until = self.until.map(|until| until.max(reads));
                }
            }
            Cue::Looks(looks) => self.dress(*looks, now),
        }
    }

    /// Хозяин сказал, что ему показывать. Убранное исчезает сразу, а не когда его рассмотрят.
    fn dress(&mut self, looks: Looks, now: Instant) {
        match looks {
            Looks::Hide(part) => {
                let thing = part.map_or_else(|| self.sight.this(now), Thing::Part);
                self.hidden.hide(thing);
            }
            Looks::Back(part) => return self.hidden.bring_back(part),
            Looks::Away => {}
        }
        self.deeds.clear();
        self.carries = self.carries.map(|_| false);
        self.deeds.push(r#"{"state":"rest","now":true}"#.to_owned());
        self.scene = None;
        self.last = None;
    }

    /// Не подошёл ли срок показанного; `sounding`: звучит ли голос Альфреда, если это известно.
    pub(super) fn tick(&mut self, now: Instant, sounding: Option<bool>) {
        if matches!(self.shown, Shown::Say | Shown::Ask)
            && let Some(more) = self.words.hear(sounding)
        {
            self.until = Some(now + more);
        }
        if self.until.is_none_or(|u| now < u) {
            return;
        }
        match self.shown {
            // Ход, о конце которого не сказали, дальше не ждём. А если досмотрели только сцену, он
            // думает и без неё.
            Shown::Think if self.turn => {
                self.turn = self.scene.take().is_some();
                self.settle(now);
            }
            Shown::Do if !self.running.is_empty() => {
                self.running.clear();
                self.settle(now);
            }
            Shown::Done | Shown::Fail => self.idle(),
            _ => self.settle(now),
        }
    }

    /// Дело кончилось.
    fn done(&mut self, id: ActionId, ok: Option<bool>, deed: Option<&Deed>, now: Instant) {
        let Some(at) = self.running.iter().position(|own| *own == id) else {
            // Начало этого дела не показывали, или его уже остановили.
            return;
        };
        self.running.swap_remove(at);
        let own = self.deed.as_ref().filter(|(last, _)| *last == id);
        let is_hidden = own.is_some_and(|(_, own)| !self.has_scene(own));
        // О деле, которое видно само или которого он видеть не хочет, говорит только неудача.
        self.result = ok.filter(|ok| !(*ok && is_hidden)).or(self.result);
        if let (Some((last, own)), Some(ok)) = (&mut self.deed, ok)
            && *last == id
        {
            if let Some(deed) = deed {
                own.clone_from(deed);
            }
            self.over = Some(ok);
            // Под словами о деле его сцена стоит и доигрывает.
            if matches!(self.shown, Shown::Do | Shown::Say | Shown::Ask) {
                self.tell();
            }
        }
        if self.running.is_empty() && self.shown == Shown::Do {
            self.until = Some(now + if self.turn { SCENE } else { STEP });
        }
    }

    /// Показать последнее дело.
    fn act(&mut self, now: Instant) {
        self.show(Shown::Do, Some(now + LONG_TURN));
        self.tell();
    }

    /// Показывать ли дело сценой.
    fn has_scene(&self, deed: &Deed) -> bool {
        !deed.shows_itself() && !self.hidden.hides_deed(deed.what())
    }

    /// Сказать о последнем деле всё, что известно. `false`: сцены у него не будет.
    fn tell(&mut self) -> bool {
        let deed = self.deed.as_ref().map(|(_, deed)| deed);
        let deed = deed.filter(|deed| self.has_scene(deed));
        if let Some(deed) = deed {
            if self.over.is_none() {
                let speaks = self.shown == Shown::Say;
                let chars = if speaks { self.words.chars() } else { 0 };
                self.scene = Some(Scene::new(deed.what()).hears(chars));
            }
            self.deeds.push(deed.line(match self.over {
                None => "do",
                Some(true) => "done",
                Some(false) => "fail",
            }));
        }
        deed.is_some()
    }

    /// Просили ли с прошлого раза проводить окно. `Some(true)`: об этом скажут строки, которые
    /// отдаёт [`Self::take`]; `Some(false)`: точки о нём не узнают, и руки ждут их зря.
    pub(super) const fn carries(&mut self) -> Option<bool> {
        self.carries.take()
    }

    /// Всё новое для «Материи».
    pub(super) fn take(&mut self) -> Vec<String> {
        let mut lines = std::mem::take(&mut self.deeds);
        let line = self.line();
        if !self.muses() && !matches!(self.shown, Shown::Do | Shown::Say) {
            self.scene = None;
        }
        if line != self.last || !lines.is_empty() {
            lines.extend(line.clone());
            self.last = line;
        }
        lines
    }

    /// «Материя» упала, и её подняли. Значки Windows рисует чужим кодом: если упала она со значком,
    /// до конца работы обойдёмся без них, иначе то же дело уронит её снова.
    pub(super) fn fell(&mut self) {
        if let Some((_, deed)) = &mut self.deed {
            self.is_bare |= deed.bare();
        }
    }

    /// На экране уже не то, что было сказано: сказать заново.
    pub(super) fn repeat(&mut self) {
        self.last = None;
        self.scene.take_if(|_| self.shown != Shown::Do);
        if let Some((_, deed)) = &mut self.deed {
            // Где было окно, когда его повезли, уже неправда.
            deed.rides(None);
        }
        if self.shown == Shown::Do && self.deeds.is_empty() {
            self.tell();
        }
    }

    /// Думает ли он дальше, пока сцена конченного дела ещё стоит.
    fn muses(&self) -> bool {
        self.shown == Shown::Think && !self.sits() && Scene::is_under(self.scene)
    }

    /// Сидит ли на экране собеседник.
    fn sits(&self) -> bool {
        self.talk.sits() && !self.hidden.hides(Part::Talker)
    }

    /// Видно ли то, что показывают: остального хозяин видеть не хочет.
    fn is_seen(&self) -> bool {
        let part = match self.shown {
            Shown::Rest => return false,
            // Вопрос ждёт его «да»: не увидев его, он не узнал бы, чего от него ждут.
            Shown::Ask => return true,
            Shown::Listen | Shown::Think if self.sits() => return true,
            // Беседа без собеседника: пока оба молчат, показывать нечего.
            Shown::Listen if self.until.is_none() => return false,
            Shown::Listen => Part::Wave,
            Shown::Think => Part::Sign,
            Shown::Do => return self.scene.is_some(),
            // Голоса нет, и без слов он остался бы без ответа.
            Shown::Say if self.words.is_mute() => return true,
            Shown::Say => Part::Words,
            Shown::Done | Shown::Fail => Part::Marks,
        };
        !self.hidden.hides(part)
    }

    /// Состояние для «Материи»; у дела свои строки.
    fn line(&self) -> Option<String> {
        let talk = if self.sits() { r#","talk":true"# } else { "" };
        let worded = |state: &str, talk: &str| {
            let text = serde_json::Value::from(self.words.as_str());
            // Руки ещё работают: лист не должен ловить нажатия, они нужны программе под ним.
            let busy = if self.running.is_empty() {
                ""
            } else {
                r#","busy":true"#
            };
            format!(r#"{{"state":"{state}","text":{text}{busy}{talk}}}"#)
        };
        Some(match self.shown {
            // Любое состояние убрало бы сцену, и ответ пришёл бы на её место листом.
            Shown::Think if self.muses() => {
                return self.over().map(|sign| format!(r#"{{"sign":"{sign}"}}"#));
            }
            _ if !self.is_seen() => match self.shown {
                // Дело идёт, а сцены у него нет: о нём говорит только знак у края.
                Shown::Do if !self.hidden.hides(Part::Sign) => r#"{"state":"think"}"#.to_owned(),
                Shown::Say if self.sits() => format!(r#"{{"state":"listen"{talk}}}"#),
                _ => r#"{"state":"rest"}"#.to_owned(),
            },
            Shown::Rest => r#"{"state":"rest"}"#.to_owned(),
            Shown::Listen => format!(r#"{{"state":"listen"{talk}}}"#),
            Shown::Think => format!(r#"{{"state":"think"{talk}}}"#),
            Shown::Do => return None,
            Shown::Say => worded("say", talk),
            // За столом вопрос, который ждёт «да», приняли бы за слова собеседника.
            Shown::Ask => worded("ask", ""),
            Shown::Done => r#"{"state":"done"}"#.to_owned(),
            Shown::Fail => r#"{"state":"fail"}"#.to_owned(),
        })
    }

    const fn show(&mut self, shown: Shown, until: Option<Instant>) {
        self.shown = shown;
        self.until = until;
    }

    fn listen(&mut self, until: Instant) {
        self.talk = self.talk.heard(!self.running.is_empty());
        self.result = None;
        self.asked = false;
        self.words.clear();
        self.show(Shown::Listen, Some(until));
    }

    fn say(&mut self, chunk: &str, now: Instant) {
        let chunk = chunk.trim();
        if chunk.is_empty() {
            return;
        }
        self.words.push(chunk, Scene::is_under(self.scene));
        let chars = self.words.chars();
        self.scene = self.scene.map(|scene| scene.hears(chars));
        let (shown, hold) = if self.asked {
            self.talk = self.talk.yields(Talk::Asks);
            (Shown::Ask, QUESTION)
        } else {
            let hold = match self.talk {
                Talk::Asks | Talk::Here => {
                    self.talk = Talk::Here;
                    NOD
                }
                Talk::Leaving => NOD + PARTING,
                Talk::Works | Talk::Off => Scene::after_speech(self.scene),
            };
            if self.running.is_empty() {
                // Итог сказан словами: показывать его ещё и галочкой значит мелькать лишний раз.
                self.result = None;
            }
            (Shown::Say, hold)
        };
        let stands = self.words.stand(hold);
        self.show(shown, Some(now + stands));
    }

    fn hush(&mut self, now: Instant) {
        self.words.clear();
        self.asked = false;
        if self.talk == Talk::Asks && self.shown == Shown::Ask {
            // Перебили вопрос, скорее всего ответом на него.
            self.show(Shown::Listen, Some(now + NO_WORDS));
        } else if self.shown != Shown::Listen {
            self.settle(now);
        }
    }

    /// Беседа началась или кончилась.
    fn converse(&mut self, on: bool, now: Instant) {
        match (on, self.talk) {
            (true, Talk::Off | Talk::Leaving) => {
                self.talk = match self.shown {
                    Shown::Ask => Talk::Asks,
                    Shown::Do | Shown::Done | Shown::Fail => Talk::Works,
                    _ if !self.running.is_empty() => Talk::Works,
                    _ => Talk::Here,
                };
                if self.shown == Shown::Rest {
                    self.idle();
                }
            }
            (false, Talk::Here) => {
                self.talk = Talk::Leaving;
                self.turn = false;
                if self.shown == Shown::Say {
                    self.words.rest_for(NOD + PARTING);
                    self.until = self.until.map(|u| u + PARTING);
                } else {
                    self.show(Shown::Listen, Some(now + FAREWELL));
                }
            }
            (false, Talk::Asks | Talk::Works) => self.talk = Talk::Off,
            _ => {}
        }
    }

    /// Показывать больше нечего: покой, а посреди беседы он сидит и слушает.
    const fn idle(&mut self) {
        self.talk = self.talk.idle();
        let sits = self.talk.sits();
        self.show(if sits { Shown::Listen } else { Shown::Rest }, None);
    }

    /// Показанное кончилось: дело, ход, итог или ничего.
    fn settle(&mut self, now: Instant) {
        if !self.running.is_empty() && self.over.is_none() {
            self.act(now);
        } else if self.turn {
            self.show(Shown::Think, None);
            self.until = Some(now + if self.muses() { MUSES } else { LONG_TURN });
        } else {
            match self.result.take() {
                Some(true) => self.show(Shown::Done, Some(now + RESULT)),
                Some(false) => self.show(Shown::Fail, Some(now + RESULT)),
                None => self.idle(),
            }
        }
    }
}

mod scene;
#[cfg(test)]
mod tests;
mod words;
