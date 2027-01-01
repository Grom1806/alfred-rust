//! Строки, которыми Альфред говорит материи, что показывать: по одному JSON на строку ввода.
//!
//! ```text
//! {"state":"do","what":"table","names":["Excel"]}
//! {"state":"say","text":"Готово, три файла перенесены"}
//! {"state":"say","text":"Рисую озеро","busy":true}
//! {"state":"listen","talk":true}
//! {"level":0.4}
//! ```
//!
//! `think` сам по себе ничего не собирает: прежняя картина ещё немного стоит, а у края экрана бегут
//! четыре маленькие точки. `now` у `rest`: хозяин просит убрать всё сейчас же, и рассматривать
//! стоящее уже незачем.
//!
//! ```text
//! {"state":"rest","now":true}
//! ```
//!
//! `sign`: картина стоит и остаётся, а под ней, на месте субтитров, маленький знак из точек:
//! `listen` волна по громкости голоса, `think` пока думает, `off` знака нет. Любая `state` убирает
//! его тоже.
//!
//! ```text
//! {"sign":"listen"}
//! ```
//!
//! `busy`: Альфред говорит и ещё работает руками, поэтому лист не должен ловить нажатия: они
//! нужны программе под ним.
//!
//! `talk`: хозяин хочет просто поговорить. Напротив него сидит собеседник: слушает, думает и
//! отвечает сам, пока Альфред не скажет `rest` или не возьмётся за дело. Фигуру выбирает материя.
//!
//! `show`: Альфред объясняет и показывает. Фразы и строки картины, которую придумал мозг, идут одна
//! за другой; что значат строки, см. [`crate::script`].
//!
//! ```text
//! {"state":"say","text":"Вода испаряется с моря.","show":true,"seconds":2.1}
//! {"draw":"use sea"}
//! {"draw":"waves steam 7DB8D9 0 40 0 60"}
//! {"state":"say","text":"Наверху она остывает.","show":true}
//! {"draw":"use cloud 0 200 0 110"}
//! {"draw":"end"}
//! ```
//!
//! Строка относится к фразе, которая звучит. Новая фраза значит, что прежняя прозвучала. Без звука
//! фразы можно прислать и сразу все, строками `{"draw":"say …"}`: тогда время им назначает показ.
//!
//! `names` и `big` у дела: настоящие имена и главное число. Дело видно сценой в углу экрана, см.
//! [`super::deed`]. Итог называет его ещё раз, уже так, как узнали руки, и сцена доигрывает, а
//! короткий ответ идёт под ней субтитрами. Итог без `what` значит, что кончена вся работа: он виден
//! галочкой, если на экране не стоит сцена, которая чем кончилось уже показала.
//!
//! ```text
//! {"state":"do","what":"move","names":["отчёт","Документы"]}
//! {"state":"done","what":"move","names":["отчёт.docx","Документы"]}
//! {"state":"say","text":"Перенёс отчёт в Документы."}
//! {"state":"done"}
//! ```
//!
//! `window` у дела: окно, которое руки сейчас повезут, где оно стоит и где встанет, в точках всех
//! экранов. Сцены в углу у такого дела нет: точки обнимают само окно и едут вместе с ним, см.
//! [`super::carry`]. Само окно материя не трогает, она только смотрит, где оно. Руки ждут её слова,
//! и на каждую такую строку она отвечает ровно одной с тем же номером: `held`, точки обняли окно,
//! везите; `free`, точек у него не будет, везите сразу. `free` приходит и на просьбу, которую
//! сменила другая. Слова и дела вслед за окном его не отменяют.
//!
//! ```text
//! {"state":"do","what":"screen","window":{"id":66308,"from":[100,80,1300,900],"to":[2660,80,3860,900]}}
//! {"held":66308}
//! {"free":66308}
//! ```
//!
//! `open`, `warn` и `red`: полный доступ. Точка у лица, пока он включён; строка перед тем, чего не
//! вернуть; окно, в котором хозяин его включает. Всему этому лицо отвечает строками вывода, см.
//! [`super::alarm`]. Пустые слова с тем же номером убирают строку или окно раньше срока.
//!
//! ```text
//! {"open":true}
//! {"warn":{"id":7,"text":"Отправлю Ивану в Telegram","ms":3000}}     {"id":7,"said":"shown"}
//! {"red":{"id":8,"title":"…","text":"…","yes":"…","no":"…"}}         {"id":8,"said":"yes"}
//! ```
//!
//! `icon` у дела с программой: где лежит её значок, ярлык, программа или имя в списке программ
//! Windows. Картинку достаёт сама материя, см. [`super::icons`]; этот адрес не виден ни на экране,
//! ни в журнале. Не нашлась она или опоздала, сцена идёт без значка.
//!
//! ```text
//! {"state":"do","what":"app","names":["Блокнот"],"icon":"C:\\Windows\\notepad.exe"}
//! ```
//!
//! Очереди нет: новая просьба стирает прежнюю, только внутри показа всё идёт по порядку. Непонятная
//! строка пропускается, ввод на ней не кончается. Текст хозяина отсюда никуда не пишется.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::Deserialize;

pub use self::alarm::Alarm;
use self::alarm::Alarms;
use self::scene::Scene;
use super::Reply;
use super::alarm::{Red, Warning};
use super::carry::{Carried, Promise};
use super::icons::Icons;
use super::play::Cue;
use super::sign::Sign;
use crate::mood::Turn;
use crate::script::cut;

/// Длиннее строка не бывает: лист в тысячу знаков вместе с кавычками сюда входит.
const LONGEST: usize = 16 * 1024;
/// Громкость, о которой столько молчат, уже неправда.
const STALE: Duration = Duration::from_millis(400);
/// Тише этого не голос, а шум.
const AUDIBLE: f32 = 0.05;
/// Строк показа ждёт не больше: столько не рисуют и за час.
const MOST_CUES: usize = 2000;
/// Длиннее фраза показа не бывает: столько говорят больше минуты.
const PHRASE: usize = 1000;
/// Длиннее ответ о деле под его сценой не читается: ему нужен лист.
const BRIEF: usize = 170;

/// Готовая фигура для дела, у которого нет своей сцены.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    /// Ищет.
    Find,
    /// Раскладывает файлы.
    Files,
    /// Пишет текст.
    Text,
    /// Ходит по сайтам.
    Web,
    /// Открывает программу.
    App,
    /// Рисует.
    Draw,
    /// Считает.
    Count,
    /// Ждёт.
    Wait,
    /// Любая другая работа.
    Other,
}

impl Deed {
    /// Незнакомое слово значит просто работу.
    fn named(what: &str) -> Self {
        match what {
            "find" => Self::Find,
            "files" => Self::Files,
            "text" => Self::Text,
            "web" => Self::Web,
            "app" => Self::App,
            "draw" => Self::Draw,
            "count" => Self::Count,
            "wait" => Self::Wait,
            _ => Self::Other,
        }
    }
}

/// Что Альфред просит показать.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Wish {
    /// Ничего.
    #[default]
    Rest,
    /// Он слушает.
    Listen,
    /// Думает.
    Think,
    /// Говорит; текст может быть пустым, тогда видно только голос.
    Say(Box<str>),
    /// Делает.
    Do(Deed),
    /// Ждёт ответа хозяина.
    Ask(Box<str>),
    /// Вышло.
    Done,
    /// Не вышло.
    Fail,
    /// Беседует: чей ход и что он говорит; пусто, пока он слушает и думает.
    Talk(Turn, Box<str>),
    /// Объясняет и показывает; у каждого показа свой номер.
    Show(u32),
    /// Показывает в углу, что делает. Номера у сцен и показов общие.
    Work(u32),
    /// Везёт окно.
    Carry(Carried),
    /// Спрашивает красным окном. Ни словам, ни делам оно не уступает, пока не получит ответ.
    Red(Arc<Red>),
}

impl Wish {
    /// Одна ли это картинка. В вопросе и в ответе лист тот же, а собеседник, который задумался,
    /// никуда не уходит.
    pub fn looks_like(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Say(was) | Self::Ask(was), Self::Say(now) | Self::Ask(now))
            | (Self::Talk(_, was), Self::Talk(_, now)) => was == now,
            (was, now) => was == now,
        }
    }

    /// Номер показа или сцены, если это они.
    pub fn number(&self) -> Option<u32> {
        match self {
            Self::Show(number) | Self::Work(number) => Some(*number),
            _ => None,
        }
    }

    /// Чей ход, если это беседа.
    pub fn turn(&self) -> Turn {
        match self {
            Self::Talk(turn, _) => *turn,
            _ => Turn::Nobody,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Listen,
    Think,
    Say,
    Do,
    Ask,
    Done,
    Fail,
    Rest,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    state: Option<State>,
    what: Option<Box<str>>,
    /// Настоящие имена и главное число дела.
    #[serde(default)]
    names: Vec<Box<str>>,
    big: Option<Box<str>>,
    /// Окно, если дело в том, чтобы его перевезти.
    window: Option<Carried>,
    /// Где лежит значок программы, о которой речь.
    icon: Option<Box<str>>,
    text: Option<Box<str>>,
    level: Option<f32>,
    #[serde(default)]
    busy: bool,
    #[serde(default)]
    talk: bool,
    /// Убрать стоящее сейчас же.
    now: Option<bool>,
    /// Фраза показа и сколько секунд она будет звучать.
    #[serde(default)]
    show: bool,
    seconds: Option<f32>,
    /// Строка показа.
    draw: Option<Box<str>>,
    open: Option<bool>,
    warn: Option<Warning>,
    red: Option<Red>,
    sign: Option<Sign>,
}

impl Line {
    /// Что нового в показе, если строка о нём.
    fn cue(&mut self) -> Option<Cue> {
        if let Some(line) = self.draw.take() {
            return Some(if &*line == "end" {
                Cue::End
            } else {
                Cue::Line(line)
            });
        }
        let speaks = matches!(self.state, Some(State::Say | State::Ask));
        (self.show && speaks).then(|| Cue::Phrase {
            text: cut(&self.text.take().unwrap_or_default(), PHRASE),
            seconds: self.seconds.map(|seconds| seconds.clamp(0.2, 60.0)),
        })
    }

    fn wish(&mut self) -> Option<Wish> {
        let mut text = || self.text.take().unwrap_or_default();
        Some(match self.state.as_ref()? {
            State::Listen if self.talk => Wish::Talk(Turn::Listen, Box::default()),
            State::Think if self.talk => Wish::Talk(Turn::Think, Box::default()),
            State::Say | State::Ask if self.talk => Wish::Talk(Turn::Say, text()),
            State::Listen => Wish::Listen,
            State::Think => Wish::Think,
            State::Say => Wish::Say(text()),
            State::Do => match self.window {
                Some(window) => Wish::Carry(window),
                None => Wish::Do(Deed::named(self.what.as_deref().unwrap_or_default())),
            },
            State::Ask => Wish::Ask(text()),
            State::Done => Wish::Done,
            State::Fail => Wish::Fail,
            State::Rest => Wish::Rest,
        })
    }
}

/// Последнее, что сказал Альфред. Читает ввод отдельный поток, а показ заглядывает сюда сам.
#[derive(Default)]
pub struct Inbox {
    seen: Mutex<Seen>,
    icons: Icons,
}

/// Как скоро сменить то, что стоит.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Haste {
    /// Когда это рассмотрят.
    #[default]
    Calm,
    /// Сейчас же: так попросил хозяин.
    Now,
}

#[derive(Default)]
struct Seen {
    wish: Option<Wish>,
    /// Окна, которые руки собрались везти: слова, пришедшие вслед за ними, их не отменяют. Нужно
    /// только последнее, но слова ждут о каждом.
    carry: VecDeque<Carried>,
    /// Номер показа, идёт ли он и что в нём ещё не показано.
    show: u32,
    shows: bool,
    cues: VecDeque<Cue>,
    /// Знак под картиной.
    sign: Option<Sign>,
    /// Дело, чья сцена сейчас и есть показ.
    scene: Option<Scene>,
    /// Последняя просьба была о нём, и другой с тех пор не приходило.
    carried: Option<Carried>,
    alarms: Alarms,
    /// Руки Альфреда ещё заняты.
    busy: bool,
    haste: Haste,
    level: f32,
    /// Когда назвали громкость и когда она в последний раз была голосом.
    told: Option<Instant>,
    sounded: Option<Instant>,
    closed: bool,
}

impl Inbox {
    /// Слушать `input`, пока его не закроют. `ring` зовётся на новую просьбу и на конец ввода;
    /// громкость никого не будит: волна и так рисуется кадр за кадром.
    pub fn listen(
        input: impl Read + Send + 'static,
        ring: impl Fn() + Send + 'static,
    ) -> Arc<Self> {
        let inbox = Arc::new(Self::default());
        let into = Arc::clone(&inbox);
        std::thread::spawn(move || {
            let mut input = BufReader::new(input);
            while let Some(line) = next_line(&mut input) {
                if into.hear(&line) {
                    ring();
                }
            }
            into.seen().closed = true;
            ring();
        });
        inbox
    }

    fn seen(&self) -> MutexGuard<'_, Seen> {
        // Под замком только присваивания; прерванное посередине ничего не портит.
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Разобрать строку. `true`: в ней новая просьба.
    fn hear(&self, line: &[u8]) -> bool {
        let Ok(mut line) = serde_json::from_slice::<Line>(line) else {
            return false;
        };
        let cue = line.cue();
        // Ждать здесь можно: рисует другой поток, а замок ещё свободен.
        let icon = line.icon.take().and_then(|from| self.icons.get(&from));
        let mut seen = self.seen();
        if let Some(rings) = seen.alarm(&mut line) {
            return rings;
        }
        if let Some(sign) = line.sign {
            seen.sign = (sign != Sign::Off).then_some(sign);
            return true;
        }
        if line.state.is_some() {
            seen.sign = None;
        }
        if let Some(cue) = cue {
            return seen.show(cue, line.busy);
        }
        if let Some(rings) = seen.work(&mut line, icon) {
            return rings;
        }
        let wish = line.wish();
        if let Some(level) = line.level {
            let now = Instant::now();
            seen.level = level.clamp(0.0, 1.0);
            seen.told = Some(now);
            if seen.level > AUDIBLE {
                seen.sounded = Some(now);
            }
        }
        let new = wish.is_some();
        if new {
            let carried = match &wish {
                Some(Wish::Carry(window)) => Some(*window),
                _ => None,
            };
            seen.carried = carried;
            seen.carry.extend(carried);
            seen.wish = wish.filter(|wish| !matches!(wish, Wish::Carry(_)));
            seen.busy = line.busy;
            if line.now == Some(true) {
                seen.haste = Haste::Now;
            }
            // Любая другая просьба кончает показ, и недосказанное в нём уже ни к чему.
            seen.shows = false;
            seen.scene = None;
            seen.cues.clear();
        }
        new
    }

    /// Следующее в показе с этим номером. Недочитанное от прежних показов пропадает.
    ///
    /// `is_seen`: стоящую сцену дела уже рассмотрели. Пока нет, следующая ждёт за своим
    /// [`Cue::Anew`]; слова Альфреда проходят вперёд, их уже слышно.
    pub fn cue(&self, show: u32, is_seen: bool) -> Option<Cue> {
        let mut seen = self.seen();
        if !seen.shows || seen.show != show {
            return None;
        }
        if is_seen || seen.cues.front() != Some(&Cue::Anew) {
            return seen.cues.pop_front();
        }
        let words = seen.cues.iter().position(Cue::is_said)?;
        seen.cues.remove(words)
    }

    /// Ждёт ли в показе с этим номером следующая сцена, пока рассмотрят стоящую.
    pub fn has_next(&self, show: u32) -> bool {
        let seen = self.seen();
        seen.shows && seen.show == show && seen.cues.front() == Some(&Cue::Anew)
    }

    /// Забрать новую просьбу, если она есть. Окно, которое везут, идёт вперёд всего остального.
    pub fn take(&self) -> Option<Wish> {
        let mut seen = self.seen();
        let carry = seen.carry.pop_front().map(Wish::Carry);
        carry.or_else(|| seen.wish.take())
    }

    /// Сказать рукам об окнах, к которым точки уже не придут: вместо них просят другое, а если точки
    /// заняты (`all`), то и о последнем.
    pub fn refuse(&self, all: bool, tell: &dyn Fn(Reply)) {
        let next = || {
            let mut seen = self.seen();
            let is_old = all || seen.carry.len() > 1;
            is_old.then(|| seen.carry.pop_front())?
        };
        while let Some(window) = next() {
            drop(Promise::new(window, tell));
        }
    }

    /// Какой знак просят показать под картиной.
    pub fn sign(&self) -> Option<Sign> {
        self.seen().sign
    }

    /// Работает ли Альфред руками, пока говорит.
    pub fn is_busy(&self) -> bool {
        self.seen().busy
    }

    /// Просили ли убрать всё сейчас же, не дожидаясь, пока это рассмотрят. Помнится и тогда, когда
    /// следом уже пришла другая просьба; забирается один раз.
    pub fn takes_haste(&self) -> bool {
        std::mem::take(&mut self.seen().haste) == Haste::Now
    }

    /// Громкость голоса сейчас, от 0 до 1.
    pub fn level(&self) -> f32 {
        let seen = self.seen();
        let fresh = seen.told.is_some_and(|told| told.elapsed() < STALE);
        if fresh { seen.level } else { 0.0 }
    }

    /// Сколько секунд не слышно голоса; бесконечность, если его ещё не было.
    pub fn quiet(&self) -> f64 {
        let sounded = self.seen().sounded;
        sounded.map_or(f64::INFINITY, |at| at.elapsed().as_secs_f64())
    }

    /// Альфред закрыл ввод: пора уходить.
    pub fn is_closed(&self) -> bool {
        self.seen().closed
    }
}

impl Seen {
    /// Продолжить показ, а с первой фразы начать новый. `false`: такой строке не к чему относиться.
    fn show(&mut self, cue: Cue, busy: bool) -> bool {
        let speaks = matches!(cue, Cue::Phrase { .. });
        if speaks {
            self.busy = busy;
        }
        if speaks && (!self.shows || self.scene.is_some()) {
            self.scene = None;
            self.open(Wish::Show);
        }
        // Конец нужен всегда: без него показ не узнает, что больше ничего не придёт.
        let fits = self.cues.len() < MOST_CUES || cue == Cue::End;
        let takes = self.shows && fits;
        if takes {
            self.cues.push_back(cue);
        }
        takes
    }

    /// Начать новый показ.
    fn open(&mut self, wish: impl FnOnce(u32) -> Wish) {
        self.show = self.show.wrapping_add(1);
        self.shows = true;
        self.carried = None;
        self.wish = Some(wish(self.show));
        self.cues.clear();
    }
}

/// Следующая строка без перевода. Слишком длинная приходит пустой: держать её в памяти незачем.
/// `None`: ввод кончился или сломался.
fn next_line(input: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    let mut long = false;
    loop {
        let piece = match input.fill_buf() {
            Ok(piece) => piece,
            Err(why) if why.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        if piece.is_empty() {
            // Строка без перевода в самом конце тоже строка.
            return (!line.is_empty()).then_some(line);
        }
        let end = piece.iter().position(|byte| *byte == b'\n');
        let taken = &piece[..end.unwrap_or(piece.len())];
        long |= line.len() + taken.len() > LONGEST;
        if long {
            line.clear();
        } else {
            line.extend_from_slice(taken);
        }
        let read = end.map_or(piece.len(), |end| end + 1);
        input.consume(read);
        if end.is_some() {
            return Some(line);
        }
    }
}

mod alarm;
mod scene;
#[cfg(test)]
mod tests;
