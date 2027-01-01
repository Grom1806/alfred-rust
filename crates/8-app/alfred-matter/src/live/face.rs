//! Лицо: принимает просьбы Альфреда и сразу показывает последнюю из них.
//!
//! Новая просьба прерывает прежнюю посреди полёта, точки поворачивают с того места, где были.
//! Мышь проходит сквозь фигуры: под ними может работать сам Альфред. Нажать можно только на лист.

mod alarm;
mod hug;
mod pace;
mod place;
mod show;

use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::Reply;
use super::alarm::Said;
use super::carry::{Grasp, Promise};
use super::cast::{BRISK, LEAVES, PROMPT, Role, SITS_DOWN, role, stays, swell};
use super::line::{Inbox, Wish};
use super::play::Paper as Written;
use crate::cloud::{self, Dot, Halt, Mask, sculpt, wave};
use crate::form::{Form, waiting};
use crate::layer::{Layer, Setup, ShowError};
use crate::report::Report;
use crate::scene::{Figure, Library, Page, Tone};
use crate::stage::{Pouring, Ready, Stage};
use crate::sys::{Bell, Event, Letters, Screen, cursor, events, see_real_dots};
use crate::worker::{Made, Order};
use alarm::Alarms;
use place::place_for;
use show::Show;

/// Как показывать.
#[derive(Debug)]
pub struct LiveOptions {
    /// Готовые фигуры.
    pub figures: Library,
    /// Сколько точек.
    pub dots: usize,
    /// На каком экране; 0 главный. Не сказано: там, где сейчас работают.
    pub screen: Option<usize>,
    /// Обычное непрозрачное окно такого размера вместо слоя: для проб.
    pub window: Option<[u32; 2]>,
    /// Складывать кадры картинками в эту папку: для проб без экрана.
    pub shots: Option<PathBuf>,
}

/// Показывать, пока `input` не закроют. В `tell` идут ответы на красные строки и окна и слово рукам,
/// которые собрались везти окно.
///
/// Сбой видеокарты переживается один раз: всё открывается заново на той же просьбе. Если она
/// откажет снова раньше, чем через [`STEADY`], ошибка возвращается.
pub fn live(
    options: &LiveOptions,
    input: impl Read + Send + 'static,
    tell: &dyn Fn(Reply),
) -> Result<Report, ShowError> {
    /// Столько без сбоев: прошлый уже не считается.
    const STEADY: Duration = Duration::from_mins(10);
    /// Драйверу после сброса нужно прийти в себя.
    const PAUSE: Duration = Duration::from_secs(1);

    see_real_dots();
    let bell = Bell::new()?;
    let ring = bell.clone();
    let inbox = Inbox::listen(input, move || ring.ring());
    let mut wanted = Wish::Rest;
    let mut broke: Option<Instant> = None;
    loop {
        let ended = match Face::open(options, (&inbox, tell), &bell, wanted.clone()) {
            Ok(mut face) => match face.run() {
                Ok(()) => Ok(face.layer.finish()),
                Err(why) => {
                    face.hide_alarms();
                    face.let_go();
                    wanted = face.wanted;
                    Err(why)
                }
            },
            Err(why) => Err(why),
        };
        // Точек больше нет, и окна едут без них.
        inbox.refuse(true, tell);
        let Err(why) = ended else {
            return ended;
        };
        let again = matches!(why, ShowError::System(_))
            && broke.is_none_or(|broke| broke.elapsed() > STEADY);
        if !again {
            return Err(why);
        }
        eprintln!("Материя: {why}; открываю видеокарту заново");
        broke = Some(Instant::now());
        std::thread::sleep(PAUSE);
    }
}

/// Чем занят подмастерье.
enum Job {
    Nothing,
    /// Лепит точки для этой просьбы.
    Making(Wish, Option<Paper>),
    /// Рассчитывает перетекание к ней.
    Pouring(Wish, Option<Paper>),
    /// Рассчитывает перемену в показе с этим номером.
    Playing(u32),
    /// Делает уже ненужное.
    Useless,
}

/// Написанный лист: картинка букв и где они стоят.
struct Paper {
    letters: Letters,
    mask: Arc<Mask>,
}

impl Paper {
    fn dots(&self) -> impl FnOnce(usize) -> Vec<Dot> + Send + use<> {
        let (size, mask) = (self.letters.size(), Arc::clone(&self.mask));
        let (tone, dots) = (self.letters.tone, Written { size, mask }.dots());
        move |count| cloud::painted(dots(count), tone)
    }
}

/// Слепленная фигура: точки, рост и ширина в её единицах.
type Sculpted = (&'static str, Vec<Dot>, [f32; 2]);

struct Face<'a> {
    options: &'a LiveOptions,
    inbox: &'a Inbox,
    tell: &'a dyn Fn(Reply),
    /// Чего хочет Альфред и с какой секунды.
    wanted: Wish,
    since: f64,
    /// Что стоит или собирается на экране, когда соберётся и когда уйдёт само.
    shown: Wish,
    landed: f64,
    leaves: f64,
    /// Хозяин убрал это сам: на повтор той же просьбы оно не возвращается.
    dismissed: Option<Wish>,
    /// Стоящее уже не рассматривают: его просили убрать.
    hurries: bool,
    job: Job,
    /// Буквы листа, который сейчас на экране: по ним видно, что текст только дописан.
    written: Option<Arc<Mask>>,
    /// Недавние фигуры, последняя первой: лепить их снова незачем.
    recent: Vec<Sculpted>,
    show: Show,
    /// Окно, которое держат точки, и экран, на который его везут: слой пока накрывает всю дорогу.
    hug: Option<Grasp>,
    lands: Option<Screen>,
    /// Руки ждут у окна слова точек.
    promise: Option<Promise<'a>>,
    alarms: Alarms,
    layer: Layer,
}

/// Сколько фигур помнить: каждая занимает около двух мегабайт.
const REMEMBERED: usize = 6;

impl<'a> Face<'a> {
    fn open(
        options: &'a LiveOptions,
        (inbox, tell): (&'a Inbox, &'a dyn Fn(Reply)),
        bell: &Bell,
        wanted: Wish,
    ) -> Result<Self, ShowError> {
        let setup = Setup {
            dots: options.dots,
            clear: options.window.is_none(),
            shots: options.shots.clone(),
        };
        let mut layer = Layer::open(place_for(options)?, setup, bell)?;
        layer.figures_take_presses = false;
        Ok(Self {
            options,
            inbox,
            tell,
            wanted,
            since: f64::NEG_INFINITY,
            shown: Wish::Rest,
            landed: f64::NEG_INFINITY,
            leaves: f64::INFINITY,
            dismissed: None,
            hurries: false,
            job: Job::Nothing,
            written: None,
            recent: Vec::new(),
            show: Show::default(),
            hug: None,
            lands: None,
            promise: None,
            alarms: Alarms::default(),
            layer,
        })
    }

    fn run(&mut self) -> Result<(), ShowError> {
        while self.turn()? {}
        Ok(())
    }

    /// Один оборот: события, просьбы, готовые заказы и кадр или сон. `false`: пора закрываться.
    fn turn(&mut self) -> Result<bool, ShowError> {
        for event in events() {
            match event {
                Event::Close => return Ok(false),
                // Слой на два экрана Windows сама относит то к одному, то к другому.
                Event::Changed if self.lands.is_some() => {}
                Event::Changed => self.settle_in()?,
                Event::Dismiss if self.alarms.asks() => self.shut(Said::No),
                Event::Dismiss => self.dismiss(),
                Event::Point(at) => self.layer.stage.point(self.layer.screen.inside(at)),
                Event::Press { at, real } => {
                    let key = self.layer.press(self.layer.screen.inside(at));
                    let is_red = self.press_red(key, real);
                    // Вопрос от случайного нажатия не пропадает, прочитанное уходит.
                    if !is_red && matches!(self.shown, Wish::Say(_)) {
                        self.dismiss();
                    }
                }
                Event::Release { at, real } => self.release_red(at, real),
            }
        }
        self.heed()?;
        self.inbox.refuse(self.alarms.asks(), self.tell);
        // Точки уже собрались к окну: за следующее берутся, когда они тронутся. А красное окно ждёт
        // ответа хозяина, и слова самого Альфреда его не закрывают.
        if !self.is_reaching()
            && !self.alarms.asks()
            && let Some(wish) = self.inbox.take()
        {
            self.ask(wish);
        }
        self.hurries |= self.inbox.takes_haste();
        if self.inbox.is_closed() && self.wanted != Wish::Rest {
            self.want(Wish::Rest);
        }
        // Лист принимает нажатия, только пока Альфред говорит и руки его свободны. Начал дело:
        // место под листом нужно ему самому, и ждать, пока лист уйдёт, нельзя.
        let speaks = matches!(self.wanted, Wish::Say(_) | Wish::Ask(_));
        let takes = self.alarms.asks() || speaks && !self.inbox.is_busy();
        self.layer.let_through(!takes);
        while let Some(made) = self.layer.worker.made()? {
            self.take(made);
        }
        self.guard_red();
        self.leave_in_time();
        self.drop_useless();
        self.perform()?;
        self.start()?;
        if self.inbox.is_closed() && self.layer.stage.is_empty() && matches!(self.job, Job::Nothing)
        {
            return Ok(false);
        }

        let was_hushed = self.layer.is_hushed();
        // Один раз хозяин мог и сам выйти из игры на секунду.
        if !self.layer.be_polite(3) {
            return Err(ShowError::TakenForGame);
        }
        if self.layer.is_hushed() && !was_hushed {
            // После игры прежнее уже неправда: соберётся то, чего Альфред хочет тогда.
            self.begin_anew(self.layer.screen)?;
        }
        if self.layer.is_hushed() {
            self.hide_alarms();
        }
        self.keep_word();
        let moves = self.show.moves() || self.signs() || self.is_alarmed();
        let captions = moves && !self.layer.is_hushed();
        if self.layer.needs_frame() || captions {
            let (dt, real) = self.layer.await_frame()?;
            if let Some(at) = cursor() {
                self.layer.stage.point(self.layer.screen.inside(at));
            }
            let loud = swell(self.inbox.level(), self.layer.now);
            self.layer.stage.talk(self.wanted.turn());
            self.layer.stage.hear(loud, dt);
            self.keep_hold(dt);
            self.layer.stage.advance(dt);
            self.caption(dt)?;
            self.layer.draw(real)?;
            self.answer_shown();
        } else {
            self.sleep();
        }
        Ok(true)
    }

    /// Альфред просит.
    fn ask(&mut self, wish: Wish) {
        if let Wish::Carry(window) = wish {
            // Прежнее окно, о котором руки ещё ждут, поедет без точек: они нужны этому.
            self.promise = Some(Promise::new(window, self.tell));
        }
        match (&self.dismissed, &wish) {
            (Some(was), now) if was == now => return,
            // Он договаривает то, что хозяин уже убрал: продолжение тоже не нужно.
            (Some(Wish::Say(was)), Wish::Say(now)) if now.starts_with(&**was) => {
                self.dismissed = Some(wish);
                return;
            }
            _ => self.dismissed = None,
        }
        if self.is_shown() && self.shown.looks_like(&wish) {
            // То же дело ещё идёт, сказанное оказалось вопросом или ход в беседе перешёл дальше: не
            // собирать заново, а подержать.
            self.leaves = self.layer.now + stays(&wish);
            self.shown = wish.clone();
            self.wanted = wish;
        } else {
            self.want(wish);
        }
    }

    fn want(&mut self, wish: Wish) {
        // Ожидание не начинается заново, пока новой картинки не попросили.
        if !self.wanted.looks_like(&wish) {
            self.since = self.layer.now;
        }
        self.wanted = wish;
    }

    /// На экране то, чего Альфред и хочет.
    fn is_shown(&self) -> bool {
        self.shown.looks_like(&self.wanted)
    }

    /// Продолжает ли он тот же разговор: его прежние слова ещё на экране.
    fn goes_on(&self) -> bool {
        matches!(
            (&self.shown, &self.wanted),
            (Wish::Say(_) | Wish::Ask(_), Wish::Say(_) | Wish::Ask(_))
                | (Wish::Talk(..), Wish::Talk(..))
        )
    }

    /// Хозяин убрал лист сам.
    fn dismiss(&mut self) {
        if self.is_shown() {
            self.dismissed = Some(std::mem::take(&mut self.wanted));
            self.since = f64::NEG_INFINITY;
        }
    }

    /// Бросить лепку того, что уже не нужно: новая просьба её не ждёт.
    fn drop_useless(&self) {
        let is_needed = match &self.job {
            Job::Nothing => return,
            Job::Making(wish, _) | Job::Pouring(wish, _) => wish.looks_like(&self.wanted),
            // Пока стоящую картину рассматривают, она доигрывает и без просьбы.
            Job::Playing(number) => {
                let waits = self.waits().is_some_and(|wait| wait > 0.0);
                self.show.is_on(*number) && (waits || self.wanted.number() == Some(*number))
            }
            Job::Useless => false,
        };
        if !is_needed {
            self.layer.worker.stop();
        }
    }

    /// Заказать то, чего хочет Альфред, если это ещё не показано.
    fn start(&mut self) -> Result<(), ShowError> {
        if !matches!(self.job, Job::Nothing) || self.waits().is_none_or(|wait| wait > 0.0) {
            return Ok(());
        }
        self.forget_bare()?;
        self.show.close();
        let role = role(&self.wanted);
        if role == Role::Away && self.layer.stage.is_empty() {
            // Собирать и уводить нечего: знак раздумья рисуется и без точек.
            self.written = None;
            self.stand();
            return Ok(());
        }
        // Собеседник посреди беседы на другой экран не прыгает, а обхват сам накроет дорогу окна.
        if self.company().is_none() && !matches!(role, Role::Hug(_)) {
            self.settle_in()?;
        }
        let (total, room) = (self.layer.dots(), self.room());
        match role {
            Role::Away => {
                let away = Stage::away(self.layer.screen.units());
                self.pour(waiting(total), away, None);
            }
            Role::Wave => {
                let room = room.wave();
                self.pour(wave(total), Form::Wave { room }, None);
            }
            Role::Page { page, wide } => self.write(&page, wide)?,
            // За показ берётся `perform`.
            Role::Show => {}
            Role::Hug(window) => self.embrace(window)?,
            Role::Figure { name, tall, aside } => {
                self.gather(name, tall, None, move |figure, dots, size| {
                    room.stand(figure, dots, size, tall, aside)
                });
            }
            Role::Company { says, .. } if self.company().is_some() => {
                if let Some((page, wide)) = says {
                    self.write(&page, wide)?;
                } else {
                    // Договорил: слова уходят обратно в блокнот.
                    let stood = self.layer.stage.stood();
                    self.flow(None, move || stood.folded(BRISK));
                }
            }
            Role::Company { name, tall, says } => {
                let paper = says.map(|(page, wide)| self.paper(&page, wide));
                self.gather(name, tall, paper.transpose()?, move |figure, dots, size| {
                    room.seat(figure, dots, size, tall)
                });
            }
        }
        Ok(())
    }

    /// Слепить готовую фигуру `name` или вспомнить её; `place` ставит её на экран.
    fn gather(
        &mut self,
        name: &str,
        tall: f32,
        paper: Option<Paper>,
        place: impl FnOnce(Arc<Figure>, &[Dot], [f32; 2]) -> Form + Send + 'static,
    ) {
        // Есть ли фигура для каждого дела, сверяет тест.
        let Some(figure) = self.options.figures.get(name) else {
            self.shown = self.wanted.clone();
            return;
        };
        // Дело идёт, пока Альфред не скажет «вышло»: играть его один раз мало.
        let figure = match self.wanted {
            Wish::Do(_) => Arc::new(figure.unfinished()),
            _ => Arc::clone(figure),
        };
        let known = self.recent.iter().find(|(known, ..)| *known == name);
        let known = known.map(|(_, dots, size)| (dots.clone(), *size));
        let total = self.layer.dots();
        let enough = cloud::enough(tall * self.layer.screen.units()[1], total);
        let gather = move |halt: &Halt| {
            let (dots, size) = if let Some(known) = known {
                known
            } else {
                let made = sculpt(&figure, total, enough, 11, halt)?;
                (made.dots, made.size)
            };
            let form = place(figure, &dots, size);
            Some((dots, form))
        };
        self.layer.worker.ask(Order::Gather(Box::new(gather)));
        self.job = Job::Making(self.wanted.clone(), paper);
    }

    /// Собеседник, если беседа уже идёт.
    fn company(&self) -> Option<&Form> {
        let talks = matches!(self.wanted, Wish::Talk(..)) && self.goes_on();
        talks.then(|| self.layer.stage.form())
    }

    /// Буквы листа и сам лист; `wide`: его ширина для букв обычной величины.
    fn paper(&self, page: &Page, wide: f32) -> Result<Paper, ShowError> {
        self.paper_of(page, wide * self.room().letters(page.tone))
    }

    /// То же, когда ширина `wide` уже дана в единицах экрана.
    fn paper_of(&self, page: &Page, wide: f32) -> Result<Paper, ShowError> {
        let room = self.room();
        let most = [wide.min(room.free.w - 40.0), f32::INFINITY];
        let zoom = room.letters(page.tone);
        let (letters, mask) = self.layer.write_within(page, most, zoom)?;
        let mask = Arc::new(mask);
        Ok(Paper { letters, mask })
    }

    /// Написать лист. Если на экране стоит его начало, дописать к нему, а не собирать заново.
    fn write(&mut self, page: &Page, wide: f32) -> Result<(), ShowError> {
        let room = self.room();
        let stands = self.layer.stage.form().sheet().filter(|_| self.goes_on());
        if let (Some(was), Some(window)) = (self.written.clone(), stands) {
            let paper = self.paper_of(page, window.w)?;
            let size = paper.letters.size();
            if paper.mask.continues(&was) && size[1] < room.free.h - 60.0 {
                let window = room.sheet(self.company(), size);
                let (stood, dots) = (self.layer.stage.stood(), paper.dots());
                self.flow(Some(paper), move || {
                    stood.written(window, dots, |x, y| !was.inked(x, y))
                });
                return Ok(());
            }
        }
        let paper = self.paper(page, wide)?;
        let window = match page.tone {
            Tone::Red => room.centre(paper.letters.size()),
            Tone::Paper | Tone::Spoken => room.sheet(self.company(), paper.letters.size()),
        };
        let (total, dots) = (self.layer.dots(), paper.dots());
        if self.company().is_some() {
            let stood = self.layer.stage.stood();
            self.flow(Some(paper), move || stood.handed(window, BRISK, dots));
        } else {
            let gather = move |_: &Halt| Some((dots(total), Form::Page { window }));
            self.layer.worker.ask(Order::Gather(Box::new(gather)));
            self.job = Job::Making(self.wanted.clone(), Some(paper));
        }
        Ok(())
    }

    /// Точки готовы: рассчитать перетекание к ним из того, что на экране сейчас. Собеседник садится
    /// сразу со своими словами, если они у него уже есть.
    fn pour(&mut self, dots: Vec<Dot>, form: Form, paper: Option<Paper>) {
        let talks = matches!(self.wanted, Wish::Talk(..));
        let words = paper.as_ref().filter(|_| talks).map(|paper| {
            let window = self.room().sheet(Some(&form), paper.letters.size());
            (window, paper.dots())
        });
        let is_wave = matches!(self.layer.stage.form(), Form::Wave { .. });
        let manner = match &form {
            _ if talks => SITS_DOWN,
            Form::Wave { .. } => PROMPT,
            // Просили убрать сейчас же. А волна уходит так же быстро, как встала: её места ждёт
            // сцена дела.
            Form::Away { .. } if self.hurries || is_wave => PROMPT,
            Form::Away { .. } => LEAVES,
            _ => BRISK,
        };
        let task = self.layer.stage.plan(dots, form, manner);
        self.flow(paper, move || match words {
            Some((window, page)) => task.with_sheet(window, page).run(),
            None => task.run(),
        });
    }

    /// Рассчитать перетекание `pour` в стороне от кадров; `paper`: новый лист, если он в нём есть.
    fn flow(&mut self, paper: Option<Paper>, pour: impl FnOnce() -> Ready + Send + 'static) {
        let pour: Pouring = Box::new(move |_| Some(pour()));
        self.layer.worker.ask(Order::Pour(pour));
        self.job = Job::Pouring(self.wanted.clone(), paper);
    }

    fn take(&mut self, made: Made) {
        let job = std::mem::replace(&mut self.job, Job::Nothing);
        match (made, job) {
            (Made::Gathered(dots, form), Job::Making(wish, paper)) => {
                if let Form::Figure { size, .. } = &form
                    && let Role::Figure { name, .. } | Role::Company { name, .. } = role(&wish)
                {
                    self.recent.retain(|(known, ..)| *known != name);
                    self.recent.insert(0, (name, dots.clone(), *size));
                    self.recent.truncate(REMEMBERED);
                }
                if wish.looks_like(&self.wanted) {
                    self.pour(dots, form, paper);
                }
            }
            (Made::Poured(ready), Job::Pouring(wish, paper)) if wish.looks_like(&self.wanted) => {
                let (letters, mask) = paper.map(|paper| (paper.letters, paper.mask)).unzip();
                self.landed = self.layer.now + f64::from(ready.lands_in());
                self.layer.begin(*ready, letters);
                self.written = mask;
                self.stand();
                self.grasp();
            }
            (Made::Poured(ready), Job::Playing(number)) => self.show.made(number, *ready),
            // Пока лепили или рассчитывали, просьба сменилась: за новую берётся следующий `start`.
            (Made::Gathered(..) | Made::Poured(_) | Made::Dropped, _) => {}
        }
    }
}
