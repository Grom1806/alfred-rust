//! Показ: играет сцену по шагам на настоящем экране Windows.
//!
//! Кадры идут, только пока что-то движется. Стоит чистое окно или на экране пусто: поток спит до
//! нажатия, звонка подмастерья или конца шага, а прозрачное окно и его память отпущены.

use std::path::PathBuf;

use crate::cloud::{self, Dot, Halt, ROUND, rope, sculpt, wave};
use crate::flow::Manner;
use crate::form::{Form, Rect, waiting};
use crate::layer::{Layer, Setup, ShowError};
use crate::mood::Turn;
use crate::report::Report;
use crate::scene::Step;
use crate::stage::Stage;
use crate::sys::{Bell, Event, Guest, Letters, events, screens, see_real_dots};
use crate::worker::{Gathering, Made, Order};

/// Что и как показать.
#[derive(Debug)]
pub struct Options {
    /// Шаги сцены.
    pub steps: Vec<Step>,
    /// Сколько точек.
    pub dots: usize,
    /// На каком экране; 0 главный. Не сказано: на втором, главный нужен хозяину.
    pub screen: Option<usize>,
    /// Обычное непрозрачное окно такого размера вместо слоя поверх экрана: для проб.
    pub window: Option<[u32; 2]>,
    /// Складывать кадры картинками в эту папку: для проб без экрана.
    pub shots: Option<PathBuf>,
}

/// Сыграть сцену от начала до конца.
pub fn play(options: Options) -> Result<Report, ShowError> {
    let mut show = Show::new(options)?;
    while show.turn()? {}
    Ok(show.finish())
}

/// Что собирается на смену нынешнему.
enum Next {
    /// Ещё не заказано.
    Nothing,
    /// Лепится.
    Making(Cue),
    /// Точки готовы и ждут конца нынешнего шага.
    Ready(Cue, Vec<Dot>, Form),
    /// Рассчитывается перетекание.
    Pouring(Cue),
    /// Шагов больше нет.
    End,
}

/// Как войти в следующий шаг и сколько в нём быть.
struct Cue {
    seconds: f32,
    manner: Manner,
    letters: Option<Letters>,
    carry: Option<[f32; 2]>,
}

/// Перенос окна.
struct Journey {
    from: Option<[f32; 2]>,
    to: [f32; 2],
    since: f64,
}

struct Show {
    steps: std::vec::IntoIter<Step>,
    next: Next,
    /// Когда кончается нынешний шаг, по часам показа.
    until: f64,
    journey: Option<Journey>,
    guest: Option<Guest>,
    layer: Layer,
}

impl Show {
    fn new(options: Options) -> Result<Self, ShowError> {
        see_real_dots();
        let all = screens();
        let mut screen = *match options.screen {
            Some(number) => all.get(number).ok_or(ShowError::NoScreen(number))?,
            None => all.get(1).ok_or(ShowError::OnlyMain)?,
        };
        if let Some(size) = options.window {
            screen.size = size;
        }
        let setup = Setup {
            dots: options.dots,
            clear: options.window.is_none(),
            shots: options.shots,
        };
        // Последним шагом материя всегда уходит с экрана сама.
        let mut steps = options.steps;
        steps.push(Step::Rest { seconds: 0.0 });
        let mut show = Self {
            steps: steps.into_iter(),
            next: Next::Nothing,
            until: 0.0,
            journey: None,
            guest: None,
            layer: Layer::open(screen, setup, &Bell::new()?)?,
        };
        show.gather()?;
        Ok(show)
    }

    /// Один оборот: события, готовые заказы, смена шага и кадр или сон. `false`: показ окончен.
    fn turn(&mut self) -> Result<bool, ShowError> {
        for event in events() {
            match event {
                Event::Close | Event::Dismiss | Event::Changed => return Ok(false),
                Event::Point(at) => self.layer.stage.point(self.layer.screen.inside(at)),
                Event::Release { .. } => {}
                Event::Press { at, .. } => {
                    let at = self.layer.screen.inside(at);
                    if self.layer.press(at).is_some() {
                        // Кнопка нажата: шаг окончен, лист уходит сам.
                        self.until = self.layer.now + 0.15;
                    }
                }
            }
        }
        while let Some(made) = self.layer.worker.made()? {
            self.take(made)?;
        }
        if self.layer.now >= self.until {
            match std::mem::replace(&mut self.next, Next::Nothing) {
                Next::Ready(cue, dots, form) => {
                    let task = self.layer.stage.plan(dots, form, cue.manner);
                    let pour = Box::new(|_: &Halt| Some(task.run()));
                    self.layer.worker.ask(Order::Pour(pour));
                    self.until = f64::INFINITY;
                    self.next = Next::Pouring(cue);
                }
                Next::End if self.layer.stage.is_empty() => return Ok(false),
                other => self.next = other,
            }
        }
        if !self.layer.be_polite(1) {
            return Ok(false);
        }
        if self.layer.needs_frame() {
            let (dt, real) = self.layer.await_frame()?;
            let heard = self.voice();
            self.layer.stage.talk(self.turn_in_talk());
            self.layer.stage.hear(heard, dt);
            self.carry(dt);
            self.layer.stage.advance(dt);
            self.layer.draw(real)?;
        } else {
            self.rest();
        }
        Ok(true)
    }

    /// Заказать точки следующего шага заранее: к его началу они уже готовы.
    fn gather(&mut self) -> Result<(), ShowError> {
        let Some(step) = self.steps.next() else {
            self.next = Next::End;
            return Ok(());
        };
        let total = self.layer.dots();
        let [wide, high] = self.layer.screen.units();
        let mut cue = Cue {
            seconds: 0.0,
            manner: Manner::default(),
            letters: None,
            carry: None,
        };
        let gather: Gathering = match step {
            Step::Listen { seconds } => {
                cue.seconds = seconds;
                let size = [(wide * 0.92).min(700.0), (high * 0.19).clamp(96.0, 150.0)];
                let room = Rect {
                    x: (wide - size[0]) / 2.0,
                    y: high - size[1] - 78.0,
                    w: size[0],
                    h: size[1],
                };
                Box::new(move |_| Some((wave(total), Form::Wave { room })))
            }
            Step::Figure {
                figure,
                seconds,
                at,
                tall,
            } => {
                cue.seconds = seconds;
                let foot = [at[0] * wide, at[1] * high];
                let tall = tall * high;
                Box::new(move |halt| {
                    let made = sculpt(&figure, total, cloud::enough(tall, total), 11, halt)?;
                    let grow = tall / made.size[0].max(1.0);
                    Some((made.dots, Form::figure(figure, made.size, foot, grow)))
                })
            }
            Step::Page { page, seconds } => {
                cue.seconds = seconds;
                let (letters, mask) = self.layer.write(&page, 380.0_f32.min(wide - 40.0))?;
                let (size, round) = (letters.size(), ROUND);
                let window = self.page_place(size);
                cue.letters = Some(letters);
                Box::new(move |_| {
                    let dots = cloud::page(total, size, round, &mask);
                    Some((dots, Form::Page { window }))
                })
            }
            Step::Carry { to } => {
                cue.manner = Manner::HUG;
                // Шаг кончится сам, когда окно встанет на место.
                cue.seconds = f32::INFINITY;
                cue.carry = Some([to[0] * wide, to[1] * high]);
                let window = self.guest_place()?;
                Box::new(move |_| Some((rope(total, window), Form::Rope { window, grip: 0.35 })))
            }
            Step::Rest { seconds } => {
                cue.seconds = seconds;
                let away = Stage::away([wide, high]);
                Box::new(move |_| Some((waiting(total), away)))
            }
        };
        self.next = Next::Making(cue);
        self.layer.worker.ask(Order::Gather(gather));
        Ok(())
    }

    /// Место листа: чуть выше середины и точно по точкам экрана, иначе буквы станут мыльными.
    fn page_place(&self, [w, h]: [f32; 2]) -> Rect {
        let [wide, high] = self.layer.screen.units();
        let whole = |v: f32| (v * self.layer.screen.scale).round() / self.layer.screen.scale;
        Rect {
            x: whole((wide - w) / 2.0),
            y: whole(((high - h) * 0.42).max(16.0)),
            w,
            h,
        }
    }

    /// Окно для пробы переноса появляется, только когда до него дошла очередь.
    fn guest_place(&mut self) -> Result<Rect, ShowError> {
        let [wide, high] = self.layer.screen.units();
        let place = Rect {
            x: wide * 0.12,
            y: high * 0.30,
            w: (wide * 0.30).min(560.0),
            h: (high * 0.38).min(380.0),
        };
        if self.guest.is_none() {
            self.guest = Some(Guest::open(&self.layer.screen, place)?);
        }
        let real = self
            .guest
            .as_ref()
            .and_then(|g| g.place(&self.layer.screen));
        Ok(real.unwrap_or(place))
    }

    fn take(&mut self, made: Made) -> Result<(), ShowError> {
        match (made, std::mem::replace(&mut self.next, Next::Nothing)) {
            (Made::Gathered(dots, form), Next::Making(cue)) => {
                self.next = Next::Ready(cue, dots, form);
            }
            (Made::Poured(ready), Next::Pouring(cue)) => {
                self.layer.begin(*ready, cue.letters);
                let whole = self.layer.now + f64::from(cue.manner.whole());
                self.until = whole + f64::from(cue.seconds);
                self.journey = cue.carry.map(|to| Journey {
                    from: None,
                    to,
                    since: whole,
                });
                self.gather()?;
            }
            (_, next) => self.next = next,
        }
        Ok(())
    }

    /// Спать до конца шага; ждать подмастерья можно сколько угодно, он позвонит.
    fn rest(&mut self) {
        let limit = match self.next {
            Next::Making(_) | Next::Pouring(_) => f64::INFINITY,
            _ => self.until - self.layer.now,
        };
        let idle = matches!(self.next, Next::Ready(..) | Next::End);
        self.layer.sleep(limit, idle);
    }

    /// Собеседник в пробе всё время слушает: видно, как он кивает и записывает.
    fn turn_in_talk(&self) -> Turn {
        match self.layer.stage.form() {
            Form::Figure { figure, .. } if figure.words.is_some() => Turn::Listen,
            _ => Turn::Nobody,
        }
    }

    /// Голос для волны и для собеседника. Настоящий приходит в [`crate::live`]; здесь похожий на
    /// речь рисунок громкости, чтобы проба никого не записывала.
    fn voice(&self) -> f32 {
        let waves = matches!(self.layer.stage.form(), Form::Wave { .. });
        if !waves && self.turn_in_talk() == Turn::Nobody {
            return 0.0;
        }
        let t = self.layer.now as f32;
        let phrase = (t * 0.9).sin().max(0.0).sqrt();
        let syllable = 0.55 + 0.45 * (t * 21.0 + 2.0 * (t * 3.1).sin()).sin();
        (phrase * syllable * (0.7 + 0.3 * (t * 7.3).sin())).clamp(0.0, 1.0)
    }

    /// Перенести настоящее окно: материя берётся крепче, ведёт его и отпускает. Окно двигает сама
    /// Windows, а точки встают туда, где оно оказалось на самом деле.
    fn carry(&mut self, dt: f32) {
        const TAKE: f32 = 0.45;
        const LEAD: f32 = 1.25;
        const LEAVE: f32 = 0.35;
        let (Some(guest), Form::Rope { .. }) = (&self.guest, self.layer.stage.form()) else {
            return;
        };
        let Some(place) = guest.place(&self.layer.screen) else {
            // Окно закрыли посреди переноса: держать больше нечего.
            self.until = self.layer.now;
            return;
        };
        let Some(journey) = &mut self.journey else {
            self.layer.stage.follow(place, 0.3, dt);
            return;
        };
        let t = (self.layer.now - journey.since) as f32;
        let ease = |x: f32| {
            let x = x.clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        let grip = if t < TAKE + LEAD {
            0.35 + 0.65 * ease(t / TAKE)
        } else {
            1.0 - 0.7 * ease((t - TAKE - LEAD) / LEAVE)
        };
        if t > TAKE {
            let from = *journey.from.get_or_insert([place.x, place.y]);
            let part = ease(ease((t - TAKE) / LEAD));
            let lift = (part * std::f32::consts::PI).sin() * 70.0;
            let to = journey.to;
            let at = [
                from[0] + (to[0] - from[0]) * part,
                from[1] + (to[1] - from[1]) * part - lift,
            ];
            guest.carry(&self.layer.screen, at);
        }
        if t > TAKE + LEAD + LEAVE {
            self.journey = None;
            self.until = self.layer.now;
            let below = [place.x + place.w / 2.0, place.y + place.h];
            self.layer.stage.splash(below, 300.0, 240.0);
        }
        self.layer.stage.follow(place, grip, dt);
    }

    fn finish(self) -> Report {
        self.layer.finish()
    }
}
