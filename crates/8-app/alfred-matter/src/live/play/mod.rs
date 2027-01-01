//! Проигрыватель показа: речь ведёт, а картина и лист растут вслед за ней.
//!
//! Летит всегда что-то одно. Следующую перемену подмастерье считает, пока летит прежняя, а
//! начинается она, только когда прежняя села: иначе точки в полёте прыгали бы. Мелкие шаги, такие
//! как подпись или поворот, ждут, пока сядет часть, к которой они относятся.
//!
//! Ни окна, ни видеокарты здесь нет: всё, для чего нужны шрифт и экран, просят у [`Desk`].

mod change;
#[cfg(test)]
mod tests;
mod view;

use std::collections::VecDeque;
use std::sync::Arc;

use super::cast::BRISK;
use super::hall::Hall;
use super::notes::{Look, Notes, Piece, pieces, seconds_of};
use crate::cloud::{self, Dot, Mask, ROUND, wave};
use crate::form::{BIG, Form};
use crate::scene::{Figure, Page};
use crate::script::{Script, Step};
use crate::shape::Relief;
use crate::sketch::{FACING, Picture, Things};
use crate::stage::{Pouring, Ready, Stage};

/// Что Альфред присылает во время показа.
#[derive(Clone, Debug, PartialEq)]
pub enum Cue {
    /// Зазвучала следующая фраза.
    Phrase {
        /// Её слова.
        text: Box<str>,
        /// Сколько секунд она будет звучать, если это известно.
        seconds: Option<f32>,
    },
    /// Строка показа к этой фразе.
    Line(Box<str>),
    /// Картинка, которую строки дальше поставят словом `icon`.
    Hang(Arc<Relief>),
    /// Начинается сцена дела: непоказанное от прежней уже неправда.
    Anew,
    /// Больше строк не будет.
    End,
}

impl Cue {
    /// Слова ли это Альфреда. Пустая фраза ими не бывает: она только кончает начатое.
    pub fn is_said(&self) -> bool {
        matches!(self, Self::Phrase { text, .. } if !text.is_empty())
    }
}

/// Написанный лист: размер и места букв. Сами буквы остаются у того, кто его написал.
#[derive(Clone, Debug)]
pub struct Paper {
    /// Размер в единицах Windows.
    pub size: [f32; 2],
    /// Где на нём буквы.
    pub mask: Arc<Mask>,
}

impl Paper {
    /// Точки этого листа: сколько их нужно, скажут при сборке.
    pub fn dots(&self) -> impl FnOnce(usize) -> Vec<Dot> + Send + use<> {
        let (size, mask) = (self.size, Arc::clone(&self.mask));
        move |count| cloud::page(count, size, ROUND, &mask)
    }
}

/// Рабочий стол показа: сцена, шрифт и подмастерье.
pub trait Desk {
    /// Отчего на нём может не выйти.
    type Error;
    /// Сцена.
    fn stage(&mut self) -> &mut Stage;
    /// Часы показа в секундах.
    fn now(&self) -> f64;
    /// Размер надписи вместе с полями.
    fn note(&mut self, text: &str, look: Look) -> Result<[f32; 2], Self::Error>;
    /// Написать лист не больше `most`. Если строкам тесно, старые уходят.
    fn page(&mut self, page: &Page, most: [f32; 2]) -> Result<Paper, Self::Error>;
    /// Крупная надпись не больше `most`.
    fn big(&mut self, text: &str, most: [f32; 2]) -> Result<Arc<Mask>, Self::Error>;
    /// Свободен ли подмастерье.
    fn is_free(&self) -> bool;
    /// Заказать ему перетекание. Готовое он отдаёт в [`Play::made`].
    fn pour(&mut self, pour: Pouring);
    /// Начать готовое.
    fn begin(&mut self, ready: Ready);
}

/// Заказанная перемена и что случится, когда она начнётся.
enum Doing {
    /// Приходят части с этими номерами; остальные шаги ждут, пока они сядут.
    Growth { come: Vec<usize>, then: Vec<Step> },
    /// Пишется лист.
    Sheet,
    /// Картина проясняется или редеет: шаг между точками меняется во столько раз.
    Clear(f32),
    /// Рисовать пока нечего, виден только голос.
    Wave,
}

/// Идущий показ.
pub struct Play {
    hall: Hall,
    /// Собеседник, рядом с которым растёт картина.
    host: Option<Arc<Figure>>,
    script: Script,
    steps: VecDeque<Step>,
    /// Фразы, которых ещё не видно, см. [`Self::speaks_at`].
    told: VecDeque<(Box<str>, Option<f32>)>,
    end: End,
    picture: Picture,
    /// Части прежней картины, которые ещё стоят, и с какой секунды они лишние.
    leaving: Vec<usize>,
    wiped: f64,
    yaw: f32,
    lit: Option<Vec<usize>>,
    /// Шаг между точками в единицах картины.
    step: f32,
    big: Option<Headline>,
    page: Page,
    /// Лист, который стоит или уже собирается, и стоит ли он сбоку от картины.
    sheet: Option<Paper>,
    aside: bool,
    doing: Option<Doing>,
    ready: Option<Ready>,
    /// Когда сядет или уже сел последний прилёт.
    landing: f64,
    /// Когда собралось последнее, на что смотрят, и когда кончится последнее начатое движение.
    whole: f64,
    still: f64,
    later: VecDeque<(f64, Step)>,
    pace: Pace,
    notes: Notes,
    phrase: usize,
    /// Когда кончится звучащая фраза.
    quiet: f64,
    /// С какой секунды идёт показ.
    began: Option<f64>,
    shown: Shown,
    /// Точек новой картине не хватало, и прежние уже поделились.
    thinned: bool,
    /// Сцена дела уже заняла всё своё место.
    fills: bool,
}

/// Крупная надпись над картиной.
struct Headline {
    text: Box<str>,
    high: f32,
}

/// Дописан ли показ.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Open,
    Whole,
    /// Дописан, и готовая картина уже прояснена.
    Clear,
}

/// Что этот показ уже поставил на экран.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    Nothing,
    Voice,
    Own,
}

/// Спешит ли сцена дела.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pace {
    Calm,
    /// Следующее дело уже ждёт.
    Brisk,
}

impl Pace {
    /// Столько собранная сцена стоит, прежде чем итог уберёт из неё вещь: быстрое дело иначе сменяло
    /// бы картинку через треть секунды. Когда ждут, показать, чем дело кончилось, всё равно надо.
    fn stands(self) -> f64 {
        match self {
            Self::Calm => 1.0,
            Self::Brisk => 0.3,
        }
    }

    /// Столько вещь едет на новое место.
    fn rides(self) -> f32 {
        match self {
            Self::Calm => 1.0,
            Self::Brisk => 0.6,
        }
    }
}

/// Столько Альфред молчит между фразами, когда ведёт показ сам.
const BREATH: f64 = 0.18;
/// Столько ненужная картина ждёт следующую, чтобы уйти вместе с её приходом.
const LINGERS: f64 = 0.6;
/// Если за столько рисовать всё ещё нечего, показывается голос.
const SPEAKS_ONLY: f64 = 1.2;
/// Столько субтитры стоят после конца фразы.
const READ_UP: f64 = 1.2;
/// Дольше этого движения сцены не досматривают: кисть, например, рисует пятнадцать секунд.
const WATCHED: f64 = 3.0;
/// Столько строк помнит лист. Больше на экран не помещается, и верхние уже ушли за край.
const REMEMBERS: usize = 60;

impl Play {
    /// Новый показ на месте `hall`. `host`: собеседник, если картина это его мысль. `salt` меняет
    /// цвета: повторённый показ приходит в других.
    pub fn new(hall: Hall, host: Option<Arc<Figure>>, salt: &str) -> Self {
        Self {
            hall,
            host,
            script: Script::new(salt),
            steps: VecDeque::new(),
            told: VecDeque::new(),
            end: End::Open,
            picture: Picture::default(),
            leaving: Vec::new(),
            wiped: 0.0,
            yaw: FACING[0],
            lit: None,
            step: 0.0,
            big: None,
            page: Page::default(),
            sheet: None,
            aside: false,
            doing: None,
            ready: None,
            landing: f64::NEG_INFINITY,
            whole: f64::NEG_INFINITY,
            still: f64::NEG_INFINITY,
            later: VecDeque::new(),
            pace: Pace::Calm,
            notes: Notes::default(),
            phrase: 0,
            quiet: f64::NEG_INFINITY,
            began: None,
            shown: Shown::Nothing,
            thinned: false,
            fills: false,
        }
    }

    /// Альфред прислал следующее.
    pub fn hear(&mut self, cue: Cue, things: &mut Things) {
        match cue {
            Cue::Phrase { text, seconds } => {
                // Новая фраза значит, что начатое к прежней дописано.
                self.steps.extend(self.script.end(things));
                if !text.is_empty() {
                    if !self.hall.is_aside() {
                        self.told.clear();
                    }
                    self.told.push_back((text, seconds));
                }
            }
            Cue::Line(line) => self.steps.extend(self.script.line(&line, things)),
            Cue::Hang(relief) => things.hang(relief),
            Cue::Anew => {
                self.script.end(things);
                self.steps.clear();
                self.later.clear();
                self.end = End::Open;
                self.fills = false;
                self.pace = Pace::Calm;
            }
            Cue::End => {
                self.steps.extend(self.script.end(things));
                self.end = End::Whole;
            }
        }
        if self.end == End::Clear {
            self.end = End::Whole;
        }
    }

    /// Подмастерье рассчитал заказанное.
    pub fn made(&mut self, ready: Ready) {
        self.ready = Some(ready);
    }

    /// Альфред закончил раньше: нового не начинать, готовое пусть стоит.
    pub fn cut(&mut self) {
        self.steps.clear();
        self.told.clear();
        self.end = End::Whole;
    }

    /// Следующая сцена уже ждёт: с итогом этой не тянуть.
    pub fn hurry(&mut self) {
        self.pace = Pace::Brisk;
    }

    /// Когда собралось или соберётся последнее, что пришло.
    pub fn whole(&self) -> f64 {
        self.whole
    }

    /// Когда кончится или уже кончилось последнее начатое движение.
    pub fn still(&self) -> f64 {
        self.still
    }

    /// Есть ли у него ещё начатая или обещанная работа.
    pub fn is_working(&self) -> bool {
        !self.steps.is_empty() || !self.later.is_empty() || self.doing.is_some()
    }

    /// Всё ли показано и сказано.
    pub fn is_over(&self, now: f64) -> bool {
        let done = self.steps.is_empty() && self.later.is_empty() && self.doing.is_none();
        let done = done && self.told.is_empty();
        self.end == End::Clear && done && now > self.quiet.max(self.landing)
    }

    /// Через сколько секунд ему снова нужен ход, если кадров за это время не будет.
    pub fn waits(&self, now: f64) -> f64 {
        let told = (!self.told.is_empty()).then_some(self.speaks_at().max(now));
        let later = self.later.front().map(|(at, _)| *at);
        let says = matches!(self.steps.front(), Some(Step::Say(_)));
        let says = says.then_some(self.landing.max(self.quiet + BREATH));
        let wiped = (!self.leaving.is_empty()).then_some(self.wiped + LINGERS);
        let voice = self.began.filter(|_| self.shown == Shown::Nothing);
        let voice = voice.map(|began| began + SPEAKS_ONLY);
        let clears = self.end == End::Whole && self.steps.is_empty();
        let clears = clears.then_some(self.landing);
        let hushes = (now < self.quiet + READ_UP).then_some(self.quiet + READ_UP);
        let turns = Some(self.turns_at()).filter(|at| *at > now);
        let all = [told, later, says, wiped, voice, clears, hushes, turns];
        let next = all.into_iter().flatten().fold(f64::INFINITY, f64::min);
        (next - now).max(0.0)
    }

    /// Сделать всё, чему пришло время.
    pub fn turn<D: Desk>(&mut self, desk: &mut D) -> Result<(), D::Error> {
        let now = desk.now();
        self.began.get_or_insert(now);
        self.fills |= self.hall.is_aside() && self.is_whole();
        if self.step <= 0.0 {
            // На всю картину хватит точек, пока шаг между ними такой.
            const FILLS: f32 = 0.66 * 170_000.0 / 0.60;
            // Сцена дела приходит почти целиком и сразу, беречь точки впрок ей незачем.
            let fills = FILLS * if self.hall.is_aside() { 0.6 } else { 1.0 };
            self.step = (fills / desk.stage().dots().len().max(1) as f32).sqrt();
        }
        if now >= self.speaks_at()
            && let Some((text, seconds)) = self.told.pop_front()
        {
            self.say(&text, seconds, desk)?;
        }
        // Свои перемены идут одна за другой. А чужой полёт досматривать незачем: точки свернут из него
        // в картину с полдороги.
        let flies = self.shown != Shown::Nothing && desk.stage().is_pouring();
        if !flies && let Some(ready) = self.ready.take() {
            let come = match &self.doing {
                Some(Doing::Growth { come, .. }) => come.clone(),
                _ => Vec::new(),
            };
            self.begin(ready, desk);
            self.whole = self.landing;
            self.moves_on(&come, desk);
        }
        while let Some((_, step)) = self.later.pop_front_if(|(at, _)| *at <= now) {
            self.touch(step, desk)?;
        }
        while self.doing.is_none() && desk.is_free() {
            if !self.read(desk)? {
                self.tidy(desk);
                break;
            }
        }
        if now > self.quiet + READ_UP {
            self.notes.hush();
        }
        Ok(())
    }

    /// Взяться за следующий шаг. `false`: пока не за что.
    fn read<D: Desk>(&mut self, desk: &mut D) -> Result<bool, D::Error> {
        let now = desk.now();
        let Some(step) = self.steps.pop_front() else {
            return Ok(false);
        };
        match step {
            Step::Say(text) => {
                let busy = !self.later.is_empty() || now < self.landing;
                if busy || now < self.quiet + BREATH {
                    self.steps.push_front(Step::Say(text));
                    return Ok(false);
                }
                self.say(&text, None, desk)?;
            }
            Step::Picture => self.wipe(now),
            Step::Part(_) | Step::Drop(_) | Step::Big(_) => {
                self.steps.push_front(step);
                if now < self.turns_at() {
                    return Ok(false);
                }
                self.grow(desk)?;
            }
            Step::Page { title, rows } => {
                self.page = Page {
                    title: title.into(),
                    rows,
                    ..Page::default()
                };
                self.lay(desk)?;
            }
            Step::Add(rows) => {
                self.page.rows.extend(rows);
                let extra = self.page.rows.len().saturating_sub(REMEMBERS);
                self.page.rows.drain(..extra);
                self.lay(desk)?;
            }
            small => self.later.push_back((self.landing, small)),
        }
        Ok(true)
    }

    /// С какой секунды видно следующую фразу. Фраза рассказа приходит, когда уже зазвучала. А слова о
    /// деле приходят быстрее, чем их произносят, и каждая ждёт, пока дозвучит прежняя: иначе голос
    /// говорил бы первую, а на экране стояла бы последняя.
    fn speaks_at(&self) -> f64 {
        if self.hall.is_aside() {
            self.quiet
        } else {
            f64::NEG_INFINITY
        }
    }

    /// С какой секунды можно начать следующую перемену. Рассказ ведёт речь, и он не ждёт никогда.
    fn turns_at(&self) -> f64 {
        let is_near = |step: &&Step| !matches!(step, Step::Say(_) | Step::Picture);
        let takes = |step: &Step| matches!(step, Step::Drop(part) if self.picture.stands(*part));
        if self.hall.is_aside() && self.steps.iter().take_while(is_near).any(takes) {
            self.whole + self.pace.stands()
        } else {
            f64::NEG_INFINITY
        }
    }

    /// Показано ли всё, что в картину прислали.
    fn is_whole(&self) -> bool {
        self.end != End::Open && self.steps.is_empty()
    }

    /// Запомнить, когда остановятся эти части.
    fn moves_on<D: Desk>(&mut self, parts: &[usize], desk: &mut D) {
        let (now, age) = (desk.now(), desk.stage().age());
        let last = |part: &usize| self.picture.get(*part)?.part.keys.last();
        let last = parts.iter().filter_map(last).map(|key| key.t - age);
        let ends = now + f64::from(last.fold(f32::NEG_INFINITY, f32::max));
        let watched = self.landing.max(now) + WATCHED;
        self.still = self.still.max(ends.min(watched));
    }

    /// Делать нечего: убрать лишнее, прояснить готовое.
    fn tidy<D: Desk>(&mut self, desk: &mut D) {
        let now = desk.now();
        let quiet = self.later.is_empty() && now >= self.landing;
        if !self.leaving.is_empty() && now >= self.wiped + LINGERS {
            let gone = std::mem::take(&mut self.leaving);
            self.order(Vec::new(), gone, None, Vec::new(), desk);
        } else if self.end == End::Whole && self.steps.is_empty() && quiet {
            self.end = End::Clear;
            self.clear(desk);
        } else if self.shown == Shown::Nothing {
            let late = self.began.is_some_and(|began| now >= began + SPEAKS_ONLY);
            if late && self.steps.iter().all(|step| matches!(step, Step::Say(_))) {
                self.shown = Shown::Voice;
                let (total, room) = (desk.stage().dots().len(), self.hall.voice());
                let task = desk.stage().plan(wave(total), Form::Wave { room }, BRISK);
                desk.pour(Box::new(move |_| Some(task.run())));
                self.doing = Some(Doing::Wave);
            }
        }
    }

    /// Прежняя картина больше не нужна.
    fn wipe(&mut self, now: f64) {
        if !self.picture.is_empty() {
            let first = self.first();
            let stood = (0..self.picture.len()).filter(|part| self.picture.stands(*part));
            self.leaving.extend(stood.map(|part| first + part));
            self.picture = Picture::default();
            self.wiped = now;
        }
        if self.big.take().is_some() {
            self.leaving.push(BIG.into());
            self.wiped = now;
        }
        self.later.clear();
        self.notes.forget(|_| true);
        self.lit = None;
        self.yaw = FACING[0];
    }

    /// Мелкий шаг.
    fn touch<D: Desk>(&mut self, step: Step, desk: &mut D) -> Result<(), D::Error> {
        let age = desk.stage().age();
        match step {
            Step::Label { part, text, spot } => {
                if let Some(on) = self.hold(part, spot) {
                    let size = desk.note(&text, Look::of(spot))?;
                    self.notes.label(part, (&text, size), spot, on, self.phrase);
                }
            }
            Step::Go { part, way } => {
                self.picture.go(part, way, age, self.pace.rides());
                self.moves_on(&[part], desk);
                self.redraw(desk);
            }
            Step::Open { part, open } => {
                self.picture.open(part, open, age, self.pace.rides());
                let parts: Vec<usize> = self.picture.family(part).collect();
                self.moves_on(&parts, desk);
                self.redraw(desk);
            }
            Step::Light(part) => {
                let part = part.filter(|part| self.picture.stands(*part));
                self.lit = part.map(|part| self.picture.carried(part));
                self.light(desk);
            }
            // Картину поворачивают к зрителю нужным боком, а не вместе с ним.
            Step::Turn(degrees) => self.yaw = -degrees,
            _ => {}
        }
        self.aim(desk);
        Ok(())
    }

    fn say<D: Desk>(
        &mut self,
        text: &str,
        seconds: Option<f32>,
        desk: &mut D,
    ) -> Result<(), D::Error> {
        let text = &text.replace("**", "");
        let sized = pieces(text, self.hall.line());
        let sized = sized.into_iter().map(|(from, text)| {
            let size = desk.note(&text, Look::Speech)?;
            Ok(Piece { from, text, size })
        });
        let sized = sized.collect::<Result<Vec<Piece>, D::Error>>()?;
        let seconds = seconds.unwrap_or_else(|| seconds_of(text));
        let now = desk.now();
        self.phrase += 1;
        self.notes.next_phrase(self.phrase);
        self.notes.say(sized, seconds, now);
        self.quiet = now + f64::from(seconds);
        Ok(())
    }
}
