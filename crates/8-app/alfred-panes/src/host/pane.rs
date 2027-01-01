//! Одно окно: его лист, рука над ним и то, когда ему нужен следующий кадр.

use super::flying::{Flying, Sky, Source};
use crate::badge::badge;
use crate::body::{Body, Manner};
use crate::flight::Step;
use crate::frame::{self, Asked, Edges, HEAD, Head, SIGN};
use crate::kit::{Hands, Ink, Rect, Scene, Ui};
use crate::sys::{self, Event, Gpu, Result, Scribe, Shape, Sheet, Turn, Window};

/// Столько секунд после движения руки окно рисуется вдвое чаще.
const LIVELY: f64 = 0.4;

/// Открытое окно.
pub(super) struct Pane {
    pub(super) window: Window,
    pub(super) hands: Hands,
    sheet: Sheet,
    scene: Scene,
    /// Когда нужен кадр; `None`: окно стоит.
    due: Option<f64>,
    /// Экран уже сказал, что готов взять кадр.
    ready: bool,
    /// Когда рука трогала окно в последний раз.
    touched: f64,
    /// Сколько раз в секунду обновляется экран.
    beats: f32,
    manner: Manner,
    /// Когда проверить, видно ли окно.
    check: f64,
    /// Окна не видно, или впереди игра: рисовать реже.
    slow: Slow,
    shown: bool,
    /// Появиться сразу, без полёта.
    plain: bool,
    /// Точки собирают окно, а само оно ещё скрыто.
    flying: Option<Flying>,
    /// Цвет черты вокруг окна.
    edge: Option<Ink>,
}

/// Почему окно рисуется реже обычного.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slow {
    No,
    /// Впереди игра или фильм во весь экран.
    Game,
    /// Окна никто не видит.
    Away,
}

impl Pane {
    pub(super) fn new(
        gpu: &Gpu,
        title: &str,
        manner: Manner,
        place: Option<[i32; 4]>,
        turn: fn(),
    ) -> Result<Self> {
        let window = Window::new(title, &manner, place, turn)?;
        let sheet = Sheet::new(gpu, window.handle(), window.size(), window.scale())?;
        Ok(Self {
            beats: window.beats(),
            window,
            hands: Hands::default(),
            sheet,
            scene: Scene::default(),
            due: Some(0.0),
            ready: true,
            touched: 0.0,
            manner,
            check: 0.0,
            slow: Slow::No,
            shown: false,
            plain: false,
            flying: None,
            edge: None,
        })
    }

    /// Содержимое сменилось и просит другого размера: тихое окно растёт из своего угла, обычное
    /// остаётся на месте. Развёрнутое на весь экран не трогаем: таким его сделал хозяин.
    pub(super) fn refit(&mut self, manner: Manner) {
        if self.window.is_low() {
            // Свёрнутому окну размер не сменить: он подождёт, пока окно поднимут.
            return;
        }
        let was = Manner {
            size: self.manner.size,
            ..manner
        };
        if manner.quiet && manner != self.manner {
            self.window.set_quiet_size(manner.size);
        } else if manner != was && !self.window.is_wide() {
            self.window.fit(manner.size);
        }
        self.manner = manner;
    }

    /// Знак окна на панели задач, в красках этого окна.
    pub(super) fn sign(&self, page: &dyn Body, scribe: &mut Scribe) {
        let (mut scene, mut hands) = (Scene::default(), Hands::default());
        let paint = page.paint();
        let mut ui = Ui::new(&mut scene, &mut hands, &paint, scribe);
        page.sign(&mut ui, [0.0; 2]);
        self.window
            .badge(|side| badge(side, &scene.dots, paint.paper));
    }

    /// То же окно на заново открытой видеокарте. Прежний лист уходит первым: двух листов у одного
    /// окна Windows не допускает.
    pub(super) fn renew(self, gpu: &Gpu) -> Result<Self> {
        let Self {
            window,
            hands,
            sheet,
            scene,
            touched,
            beats,
            manner,
            shown,
            ..
        } = self;
        drop(sheet);
        let sheet = Sheet::new(gpu, window.handle(), window.size(), window.scale())?;
        Ok(Self {
            window,
            hands,
            sheet,
            scene,
            due: Some(0.0),
            ready: true,
            touched,
            beats,
            manner,
            check: 0.0,
            slow: Slow::No,
            shown,
            // Полёт оборвался вместе с видеокартой: второй раз начинать его не стоит.
            plain: true,
            flying: None,
            edge: None,
        })
    }

    /// Нужен новый кадр.
    pub(super) fn stale(&mut self) {
        self.due = Some(0.0);
    }

    /// Экран готов взять кадр.
    pub(super) fn ready(&mut self) {
        match &mut self.flying {
            Some(flying) => flying.ready(),
            None => self.ready = true,
        }
    }

    /// Разобрать событие. Ответ: чего хозяин хочет от самого окна.
    pub(super) fn event(&mut self, event: &Event, now: f64) -> Option<Asked> {
        self.stale();
        match event {
            Event::Point(at) => self.hands.point(*at),
            Event::Press(how) => self.hands.press_as(*how),
            Event::Release => self.hands.release(),
            Event::Roll(steps) => self.hands.roll(*steps),
            Event::Key(key) => self.hands.key(*key),
            Event::Write(letter) => self.hands.write(*letter),
            Event::Listen(on) => self.hands.listen(*on),
            Event::Widen => return Some(Asked::Wide),
            Event::Close => return Some(Asked::Close),
            Event::Resized => {
                self.beats = self.window.beats();
                self.check = 0.0;
                // Размер сменился прямо под рукой: кадр нужен сейчас, а не по очереди.
                self.ready = true;
                return None;
            }
            Event::Stale | Event::Dropped(_) => return None,
        }
        self.touched = now;
        None
    }

    /// Пора ли рисовать. Свёрнутому окну не пора никогда.
    pub(super) fn wants(&self, now: f64) -> bool {
        self.due.is_some_and(|due| due <= now) && !self.window.is_low()
    }

    /// Можно ли рисовать прямо сейчас.
    pub(super) fn may(&mut self) -> bool {
        if let Some(flying) = &mut self.flying {
            return flying.may();
        }
        self.ready = self.ready || self.sheet.is_turn();
        self.ready
    }

    pub(super) fn turn(&self) -> Option<Turn> {
        match &self.flying {
            Some(flying) => flying.turn(),
            None => self.sheet.turn(),
        }
    }

    /// Когда рисовать, даже если экран молчит.
    pub(super) fn latest(&self, now: f64) -> Option<f64> {
        self.flying.as_ref().map(|flying| flying.latest(now))
    }

    /// Когда проснуться ради этого окна.
    pub(super) fn wakes(&self) -> Option<f64> {
        self.due.filter(|_| !self.window.is_low())
    }

    /// Нарисовать кадр и показать его.
    pub(super) fn paint(
        &mut self,
        gpu: &Gpu,
        scribe: &mut Scribe,
        page: &mut dyn Body,
        sky: &Sky,
        now: f64,
    ) -> Result<Option<Asked>> {
        if self.flying.is_some() {
            return self.fly(gpu, scribe, now).map(|()| None);
        }
        self.sheet
            .resize(gpu, self.window.size(), self.window.scale())?;
        let (asked, edges, next) = self.describe(scribe, page, now);
        if let Some(text) = self.hands.take_copied()
            && let Err(why) = sys::write_clip(&self.window, &text, self.manner.private)
        {
            eprintln!("Окна: скопировать не вышло: {why}");
        }
        let edge = page.paint().line;
        if self.edge.replace(edge) != Some(edge) {
            self.window.border(edge);
        }
        self.window.shape(Shape {
            title: HEAD,
            buttons: edges.buttons,
            wide: edges.wide,
            least: self.manner.least,
            quiet: self.manner.quiet,
        });
        sys::cursor(self.hands.cursor());
        self.sheet.paint(gpu, scribe, &self.scene)?;
        self.look_around(now);
        let lively = now - self.touched < LIVELY || self.hands.is_holding();
        let rate = match self.slow {
            _ if lively => 120.0,
            Slow::No => 60.0,
            Slow::Game => 12.0,
            Slow::Away => 1.0,
        };
        let wait = (self.beats / rate).round().clamp(1.0, 4.0);
        // Показанный кадр уже не прочитать, поэтому точки получают его раньше.
        if !self.shown && !std::mem::replace(&mut self.plain, true) {
            self.flying = sky.arrive(gpu, &self.source(page));
        }
        let seen = self.sheet.show(wait as u32)?;
        self.ready = false;
        if self.flying.is_some() {
            self.due = Some(0.0);
            return Ok(asked);
        }
        self.appear();
        // Экран сам держит темп до четырёх тактов на кадр; реже этого считаем по часам.
        let gap = if seen { 1.0 / rate } else { 0.5 };
        let own = f64::from(gap) - 0.25 / f64::from(self.beats);
        let by_clock = !seen || self.sheet.turn().is_none() || self.beats / rate > 4.5;
        self.due = next.map(|secs| now + if by_clock { secs.max(own) } else { secs });
        Ok(asked)
    }

    /// Что раздать точкам: последний нарисованный кадр и краски страницы.
    fn source(&self, page: &dyn Body) -> Source<'_> {
        Source {
            window: &self.window,
            sheet: &self.sheet,
            look: page.paint(),
            quiet: self.manner.quiet,
            private: self.manner.private,
        }
    }

    /// Первый кадр уже отдан: окно можно показать.
    fn appear(&mut self) {
        if !std::mem::replace(&mut self.shown, true) {
            self.window.show();
            self.window.lift();
        }
    }

    /// Точки ещё собирают окно.
    pub(super) fn is_flying(&self) -> bool {
        self.flying.is_some()
    }

    /// Показать сразу. Точки собирают окно на том месте и того размера, какие были, а его уже просят
    /// подвинуть.
    pub(super) fn land(&mut self) {
        self.plain = true;
        // Слой с точками уходит последним: до этого он закрывает место, где появляется окно.
        let flying = self.flying.take();
        self.appear();
        if flying.is_some() {
            self.window.snap(false);
            self.ready = true;
        }
        self.stale();
    }

    /// Кадр полёта. Лист сомкнулся, или полёт не вышел: окно появляется.
    fn fly(&mut self, gpu: &Gpu, scribe: &mut Scribe, now: f64) -> Result<()> {
        let Some(flying) = &mut self.flying else {
            return Ok(());
        };
        let step = flying.paint(gpu, now);
        if step != Step::Air && !self.shown {
            self.appear();
            if let Some(flying) = &self.flying {
                flying.raise();
            }
            // Кадр скрытого окна Windows могла и выбросить: пока слой закрывает место, отдаём его
            // ещё раз.
            self.sheet.paint(gpu, scribe, &self.scene)?;
            self.sheet.show(1)?;
        }
        if step == Step::Over {
            self.flying = None;
            self.window.snap(false);
        }
        Ok(())
    }

    /// Окно закрыли. Если его видно, точки разбирают последний кадр и улетают.
    pub(super) fn leave(
        mut self,
        gpu: &Gpu,
        scribe: &mut Scribe,
        page: &dyn Body,
        sky: &mut Sky,
        now: f64,
    ) {
        let flying = if let Some(mut flying) = self.flying.take() {
            flying.turn_back(now);
            Some(flying)
        } else if self.shown && !self.window.is_away() {
            // Показанный кадр Windows уже забрала: рисуем его ещё раз.
            let drawn = self.sheet.paint(gpu, scribe, &self.scene).ok();
            drawn.and_then(|()| sky.depart(gpu, &self.source(page)))
        } else {
            None
        };
        if let Some(flying) = flying {
            sky.see_off(self.shown.then_some(self), flying);
        }
    }

    /// Описать кадр: строка с названием и страница под ней.
    fn describe(
        &mut self,
        scribe: &mut Scribe,
        page: &mut dyn Body,
        now: f64,
    ) -> (Option<Asked>, Edges, Option<f64>) {
        let scale = self.window.scale();
        let [wide, high] = self.window.size().map(|side| side as f32 / scale);
        let paint = page.paint();
        self.hands.room = [wide, high];
        self.hands.begin(now);
        if self.hands.wants_clip()
            && let Some(text) = sys::read_clip(&self.window)
        {
            self.hands.paste(&text);
        }
        let mut ui = Ui::new(&mut self.scene, &mut self.hands, &paint, scribe);
        let head = Head {
            name: page.name(),
            look: page.look().is_some(),
            quiet: self.manner.quiet,
        };
        let (edges, asked) = frame::frame(&mut ui, wide, head);
        ui.page_first();
        page.sign(&mut ui, SIGN);
        page.draw(&mut ui, Rect::new(0.0, HEAD, wide, high - HEAD));
        (asked, edges, self.hands.end())
    }

    /// Раз в пару секунд посмотреть, видно ли окно и не идёт ли игра.
    fn look_around(&mut self, now: f64) {
        const EVERY: f64 = 2.0;
        if now < self.check {
            return;
        }
        self.check = now + EVERY;
        self.hands.calm = crate::sys::is_calm();
        self.slow = if self.window.is_away() {
            Slow::Away
        } else if sys::is_full_in_front() {
            Slow::Game
        } else {
            Slow::No
        };
    }

    /// Прочитать последний кадр: размер и точки экрана, синий первым. Показанный кадр Windows уже
    /// забрала, поэтому он рисуется ещё раз.
    pub(super) fn read(&mut self, gpu: &Gpu, scribe: &mut Scribe) -> Result<([u32; 2], Vec<u8>)> {
        self.sheet.paint(gpu, scribe, &self.scene)?;
        self.sheet.read(gpu)
    }
}
