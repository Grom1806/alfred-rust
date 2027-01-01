//! Сцена: что собрано сейчас, что перетекает и нужен ли следующий кадр.
//!
//! Здесь нет ни окна, ни видеокарты: сцена получает время, а отдаёт числа одного кадра. Главное её
//! обещание в [`Stage::alive`]: если ничего не движется, кадров не просит вовсе.

mod frame;
mod growth;
mod plan;
mod rebase;
mod sheet;
#[cfg(test)]
mod tests;
mod trail;

use std::sync::Arc;

pub use frame::Frame;
use frame::STILL;
pub use growth::Growth;
use plan::Change;
pub use plan::{Pouring, Ready, Stood, Task};
pub use rebase::Shift;
pub use sheet::Sheet;
use trail::Trail;

use crate::cloud::{Dot, PAPER};
use crate::flow::{Manner, Order};
use crate::form::{Form, Rect, Setting, View, waiting};
use crate::math::{Place, lerp};
use crate::mood::{Mind, Turn};
use crate::rig::{Age, Senses};
use crate::scene::{Figure, MAX_PARTS};
use crate::sound::{Loudness, STEPS};

struct Standing {
    form: Form,
    /// Когда полетели первые точки и когда сядут последние.
    since: f32,
    whole: f32,
}

impl Standing {
    fn age(&self, time: f32) -> Age {
        Age {
            seen: time - self.since,
            whole: time - self.whole,
        }
    }
}

#[derive(Default)]
struct Hand {
    at: Option<[f32; 2]>,
    speed: f32,
    gaze: [f32; 2],
}

/// Сцена.
pub struct Stage {
    screen: [f32; 2],
    scale: f32,
    time: f32,
    dots: Arc<Vec<Dot>>,
    now: Standing,
    before: Option<Standing>,
    /// Прежнее это та же картина, только до перемены: она двигается вместе с новой.
    same: bool,
    pour: Option<(f32, Manner)>,
    sheets: [Option<Sheet>; 2],
    orders: [Option<Order>; 2],
    hand: Hand,
    loud: Loudness,
    mind: Mind,
    /// До этого времени кадры нужны, даже если сцена уже стоит: пружины точек ещё успокаиваются.
    calm_at: f32,
    /// До этого времени движение быстрое: точки садятся или брызгают.
    quick_until: f32,
    trail: Trail,
    fresh: Fresh,
    splash: [f32; 4],
    /// Сцена перешла на другой экран, а видеокарта об этом ещё не знает.
    shift: Shift,
    frame: Frame,
    settings: Box<[Setting; 2]>,
    /// Как должна быть видна картина показа и где крупная надпись над ней: место их меняется плавно.
    view: Option<View>,
    big: [f32; 2],
    /// Насколько приглушены части прежней и новой фигуры и насколько должны быть у новой.
    dims: Box<[[f32; MAX_PARTS]; 2]>,
    dims_to: Box<[f32; MAX_PARTS]>,
}

/// Новые ли у точек цели в этом кадре.
#[derive(Clone, Copy)]
enum Fresh {
    /// Прежние.
    No = 0,
    /// Новые, а точки там, где их застали.
    Caught = 1,
    /// Точек на экране ещё не было.
    Clean = 2,
}

/// Дольше этого шаг не бывает: после паузы точки продолжают с места, а не прыгают.
const LONGEST_STEP: f32 = 0.034;
/// Столько после последнего движения точки ещё догоняют свои места.
const CALM: f32 = 0.25;

impl Stage {
    /// Пустая сцена на экране `screen` (в единицах Windows) с масштабом `scale`.
    pub fn new(total: usize, screen: [f32; 2], scale: f32) -> Self {
        let mut stage = Self {
            screen,
            scale,
            time: 0.0,
            dots: Arc::new(waiting(total)),
            now: Standing {
                form: Self::away(screen),
                since: 0.0,
                whole: 0.0,
            },
            before: None,
            same: false,
            pour: None,
            sheets: [None, None],
            orders: [None, None],
            hand: Hand::default(),
            loud: Loudness::default(),
            mind: Mind::default(),
            calm_at: 0.0,
            quick_until: 0.0,
            trail: Trail::default(),
            fresh: Fresh::Clean,
            splash: [0.0; 4],
            shift: Shift::NONE,
            frame: Frame::empty(),
            settings: Box::new([Setting::default(); 2]),
            view: None,
            big: [0.0; 2],
            dims: Box::new([[0.0; MAX_PARTS]; 2]),
            dims_to: Box::new([0.0; MAX_PARTS]),
        };
        stage.settle();
        stage
    }

    /// Место за нижним краем экрана: оттуда материя приходит и туда уходит.
    pub fn away(screen: [f32; 2]) -> Form {
        Form::Away {
            at: [screen[0] / 2.0, screen[1] + 70.0],
        }
    }

    /// Пока на экране пусто, ждать за краем в `at`: оттуда точки и придут.
    #[cfg(windows)]
    pub(crate) fn wait_at(&mut self, at: [f32; 2]) {
        if self.is_empty() {
            self.now.form = Form::Away { at };
            self.settle();
        }
    }

    /// Точки по местам: в таком порядке они лежат в памяти видеокарты.
    pub fn dots(&self) -> &Arc<Vec<Dot>> {
        &self.dots
    }

    /// Что собрано.
    pub fn form(&self) -> &Form {
        &self.now.form
    }

    /// Время сцены в секундах.
    pub fn time(&self) -> f32 {
        self.time
    }

    /// Идёт ли перетекание.
    pub fn is_pouring(&self) -> bool {
        self.pour.is_some()
    }

    /// Собирается ли фигура или занята делом: пока дверь открывается, очертания её меняются.
    pub fn is_busy(&self) -> bool {
        self.is_pouring() || self.time < self.now.whole + self.now.form.busy_for()
    }

    /// Стоит и занята собой: ни полёта, ни указателя рядом, ни всплеска.
    pub fn is_calm(&self) -> bool {
        !self.is_pouring() && self.hand.speed < 4.0 && self.time >= self.quick_until
    }

    /// Видно ли хоть что-нибудь. Если нет, окно поверх экрана можно убрать.
    pub fn is_empty(&self) -> bool {
        !self.is_pouring() && matches!(self.now.form, Form::Away { .. })
    }

    /// Подготовить перетекание в `form`, собранную из `dots`.
    pub fn plan(&self, dots: Vec<Dot>, form: Form, manner: Manner) -> Task {
        Task {
            from: self.stood(),
            to: (dots, form),
            manner,
        }
    }

    /// Что стоит сейчас: чтобы посчитать в стороне, как к этому добавится лист.
    pub fn stood(&self) -> Stood {
        Stood {
            dots: Arc::clone(&self.dots),
            form: self.now.form.clone(),
            setting: Box::new(self.settings[1]),
            seed: self.time.to_bits().into(),
        }
    }

    /// Начать посчитанное перетекание. После этого видеокарте нужны новые [`Stage::dots`].
    pub fn begin(&mut self, ready: Ready) {
        let Ready {
            pour,
            mut form,
            change,
        } = ready;
        let grows = change == Change::Growth;
        let written = change == Change::Words;
        let manner = pour.manner;
        self.dots = Arc::new(pour.dots);
        self.orders = [pour.leaving, pour.coming];
        self.frame.bend = pour.bend;
        self.frame.hub = pour.hub;
        self.frame.pour = [self.time, manner.spread, manner.flight, manner.swirl];
        self.pour = Some((self.time + manner.whole(), manner));
        self.settings[0] = self.settings[1];
        if matches!(self.fresh, Fresh::No) {
            self.fresh = Fresh::Caught;
        }
        if let Form::Rope { .. } = form {
            // Точки, которые ещё догоняли прежнее окно, продолжат с места, где их застали.
            self.trail.clear();
        }
        self.dims[0] = self.dims[1];
        self.same = change != Change::All;
        if change == Change::All {
            self.dims[1] = [0.0; MAX_PARTS];
            *self.dims_to = [0.0; MAX_PARTS];
            self.view = form.guest().map(|guest| guest.view);
        } else {
            match (self.now.form.guest(), form.guest_mut()) {
                // Пока рассчитывали, картина уже чуть сдвинулась.
                (Some(now), Some(new)) => new.view = now.view,
                // Первая картина рядом с собеседником.
                (None, Some(new)) => self.view = Some(new.view),
                _ => {}
            }
        }

        let time = self.time;
        if grows {
            // Лист при картине стоит как стоял.
            let whole = time + manner.whole();
            self.calm_at = self.calm_at.max(whole + CALM);
            self.quick_until = whole + CALM;
            self.sheets[0] = None;
            let (since, whole) = (self.now.since, self.now.whole);
            let form = form.with_sheet(self.now.form.sheet());
            let coming = Standing { form, since, whole };
            self.before = Some(std::mem::replace(&mut self.now, coming));
            self.settle();
            return;
        }
        let stood = self.sheets[1].take().filter(|sheet| sheet.has_closed(time));
        let gone = stood.filter(|_| !written);
        let gone = gone.map(|sheet| sheet.opening(time, &manner));
        let coming = form.sheet().map(|window| {
            if written {
                Sheet::rewritten(stood, window, time, &manner)
            } else {
                Sheet::closing(window, time, &manner)
            }
        });
        let whole = self.time + manner.whole();
        // На пустом экране догонять нечего, лишние кадры там ни к чему.
        let settles = match form {
            Form::Away { .. } => self.time,
            _ => coming.map_or(whole + form.busy_for(), |sheet| sheet.whole_at) + CALM,
        };
        self.calm_at = settles;
        self.quick_until = whole + CALM;
        self.sheets = [gone, coming];
        // Фигура, у которой сменился только лист, продолжает своё движение, а не начинает заново.
        let stands = change != Change::All && matches!(form, Form::Figure { .. });
        let coming = Standing {
            form,
            since: if stands { self.now.since } else { self.time },
            whole: if stands { self.now.whole } else { whole },
        };
        self.before = Some(std::mem::replace(&mut self.now, coming));
        // Следующее перетекание могут начать считать ещё до первого кадра этого.
        self.settle();
    }

    /// Картину показа видно теперь вот так, а середина низа крупной надписи вот здесь: они плавно
    /// встанут туда.
    pub fn look_at(&mut self, view: View, big: [f32; 2]) {
        if self.now.form.guest().is_some() {
            self.view = Some(view);
            self.big = big;
        }
    }

    /// Лист плавно отъезжает на место `window` того же размера, слова на нём прежние.
    pub fn slide(&mut self, window: Rect) {
        const TAKES: f32 = 0.5;
        if let Some(sheet) = &mut self.sheets[1] {
            sheet.slide(window, self.time);
            self.calm_at = self.calm_at.max(self.time + TAKES);
        }
    }

    /// Насколько приглушить каждую часть, от 0 до 1.
    pub fn dim(&mut self, how: impl Fn(usize) -> f32) {
        *self.dims_to = std::array::from_fn(how);
    }

    /// Насколько приглушены части прежней и новой фигуры.
    #[cfg(any(windows, test))]
    pub(crate) fn dims(&self) -> &[[f32; MAX_PARTS]; 2] {
        &self.dims
    }

    /// Части картины получили новые движения; точки остаются на своих частях.
    pub fn redraw(&mut self, figure: Arc<Figure>) {
        let form = std::mem::replace(&mut self.now.form, Self::away(self.screen));
        self.now.form = form.redrawn(figure);
        let whole = self.now.whole + self.now.form.busy_for();
        self.calm_at = self.calm_at.max(whole + CALM);
    }

    /// Сколько секунд картина уже стоит: по этим часам идут движения её частей.
    pub fn age(&self) -> f32 {
        self.time - self.now.whole
    }

    /// Плавно подвинуть картину и приглушить части. Ответ: всё ли уже на месте.
    fn ease(&mut self, dt: f32) -> bool {
        const MOVES: f32 = 4.2;
        const TURNS: f32 = 3.0;
        const DIMS: f32 = 6.0;
        let soft = |speed: f32| 1.0 - (-dt * speed).exp();
        let mut still = true;
        for (dim, to) in self.dims[1].iter_mut().zip(&*self.dims_to) {
            *dim = lerp(*dim, *to, soft(DIMS));
            still &= (*dim - to).abs() < 0.01;
        }
        if let (Some(to), Some(guest)) = (self.view, self.now.form.guest_mut()) {
            let view = &mut guest.view;
            for (at, to) in view.foot.iter_mut().zip(to.foot) {
                *at = lerp(*at, to, soft(MOVES));
                still &= (*at - to).abs() < 0.2;
            }
            view.grow = lerp(view.grow, to.grow, soft(MOVES));
            view.yaw = lerp(view.yaw, to.yaw, soft(TURNS));
            still &= (view.grow - to.grow).abs() < 0.002 && (view.yaw - to.yaw).abs() < 0.1;
            let view = *view;
            if let Some(big) = &mut guest.big {
                *big = std::array::from_fn(|i| lerp(big[i], self.big[i], soft(MOVES)));
            }
            let before = self.before.as_mut().filter(|_| self.same);
            if let Some(was) = before.and_then(|before| before.form.guest_mut()) {
                was.view = view;
            }
        }
        still
    }

    /// Уходящий и пришедший лист.
    pub fn sheets(&self) -> &[Option<Sheet>; 2] {
        &self.sheets
    }

    /// Когда какая часть уходящего и пришедшего листа меняется.
    pub fn orders(&self) -> [Option<&Order>; 2] {
        self.orders.each_ref().map(Option::as_ref)
    }

    /// Чистое окно сомкнулось: буквы стоят точно по точкам экрана, кнопки работают.
    pub fn page_is_whole(&self) -> bool {
        self.sheets[1].is_some_and(|sheet| self.time >= sheet.whole_at)
    }

    /// Указатель хозяина. Далёкий от фигуры её не беспокоит и кадров не просит.
    pub fn point(&mut self, at: [f32; 2]) {
        let moved = self
            .hand
            .at
            .map_or(0.0, |was| (at[0] - was[0]).hypot(at[1] - was[1]));
        self.hand.at = Some(at);
        if self.is_near(at) && moved < 300.0 {
            self.hand.speed = (self.hand.speed + moved * 9.0).min(2600.0);
        }
    }

    fn is_near(&self, at: [f32; 2]) -> bool {
        let middle = self.now.form.middle();
        let (_, reach) = self.now.form.extent();
        (at[0] - middle[0]).hypot(at[1] - middle[1]) < reach * 1.5 + 90.0
    }

    /// Нажатие: точки брызгают из-под пальца.
    pub fn splash(&mut self, at: [f32; 2], power: f32, radius: f32) {
        self.splash = [at[0], at[1], power, radius];
        self.quick_until = self.quick_until.max(self.time + 1.2);
        self.calm_at = self.calm_at.max(self.quick_until);
    }

    /// Громкость от 0 до 1: ею живёт волна и части с движениями `voice` и `beat`. Собеседник чужим
    /// голосом рта не открывает, а слушает.
    pub fn hear(&mut self, level: f32, dt: f32) {
        self.mind.live(level, dt);
        self.loud
            .hear(if self.mind.hears() { 0.0 } else { level }, dt);
    }

    /// Чей ход в беседе.
    pub fn talk(&mut self, turn: Turn) {
        self.mind.pass(turn);
    }

    /// Настоящее окно теперь здесь: обхват встаёт по нему, а не наоборот.
    pub fn follow(&mut self, place: Rect, hold: f32, dt: f32) {
        /// Медленнее этого, в единицах за секунду, окно стоит.
        const STILL: f32 = 8.0;
        if let Form::Rope { window, grip } = &mut self.now.form {
            // Окно бывает на месте одним углом, а другим раскрывается.
            let ends = |at: &Rect| [at.x, at.y, at.x + at.w, at.y + at.h];
            let pairs = ends(&place).into_iter().zip(ends(window));
            let way = pairs
                .map(|(to, from)| (to - from).abs())
                .fold(0.0, f32::max);
            *window = place;
            *grip = hold;
            if way > STILL * dt {
                // Едущему окну нужен каждый такт экрана, и хвосту за ним тоже, пока он не доедет.
                self.quick_until = self.quick_until.max(self.time + Trail::LASTS);
            }
        }
    }

    /// Окно, которое точки обнимают или от которого ещё уходят.
    fn hugged(&self) -> Option<Rect> {
        let mut standing = std::iter::once(&self.now).chain(&self.before);
        standing.find_map(|standing| match standing.form {
            Form::Rope { window, .. } => Some(window),
            _ => None,
        })
    }

    /// Нужен ли следующий кадр. `false` означает, что картинка на экране уже верная и останется
    /// такой, пока кто-нибудь не вмешается.
    pub fn alive(&self) -> bool {
        self.is_pouring()
            || self.now.form.lives()
            || self.time < self.calm_at
            || self.hand.speed > 4.0
    }

    /// Прошло `dt` секунд: пересчитать всё для нового кадра.
    pub fn advance(&mut self, dt: f32) {
        let dt = dt.clamp(0.001, LONGEST_STEP);
        self.time += dt;
        if self.pour.is_some_and(|(end, _)| self.time > end) {
            self.pour = None;
            self.before = None;
            self.sheets[0] = None;
            self.frame.pour = STILL;
        }
        self.hand.speed *= 0.02_f32.powf(dt);
        let wanted = self.hand.at.map_or([0.0; 2], |at| {
            let middle = self.now.form.middle();
            [(at[0] - middle[0]) / 500.0, (at[1] - middle[1]) / 400.0]
        });
        let quick = 1.0 - (-3.7 * dt).exp();
        for (gaze, wanted) in self.hand.gaze.iter_mut().zip(wanted) {
            *gaze += (wanted.clamp(-1.0, 1.0) - *gaze) * quick;
        }
        // Над чужим окном тень от обхвата легла бы на его содержимое, поэтому там она слабее.
        let shade = if matches!(self.now.form, Form::Rope { .. }) {
            0.13
        } else {
            0.42
        };
        self.frame.shade[3] += (shade - self.frame.shade[3]) * (dt * 5.0).min(1.0);

        let sheet = self.sheets[1].as_mut();
        if let Some(window) = sheet.and_then(|sheet| sheet.stretch(self.time)) {
            self.now.form = self.now.form.clone().with_sheet(Some(window));
        }
        if !self.ease(dt) {
            self.calm_at = self.calm_at.max(self.time + CALM);
        }
        self.settle();
        // Точки уже уходят от окна, а отставшие ещё догоняют его: дорога помнится до конца.
        match self.hugged() {
            Some(window) => self.trail.mark(self.time, window),
            None => self.trail.clear(),
        }
        let still = !self.is_pouring() && self.page_is_whole();
        let stays = self.pour.is_some_and(|(_, manner)| manner.stays);
        let written = self.sheets[1].is_some_and(|sheet| sheet.written);
        let had_sheet = matches!(&self.before, Some(before) if before.form.sheet().is_some());
        let torn = self.sheets[0].is_none() && !written && had_sheet;
        let [x, y] = self.hand.at.unwrap_or([-999.0; 2]);
        let frame = &mut self.frame;
        frame.clock = [
            self.time,
            dt,
            f32::from(self.fresh as u8),
            self.dots.len() as f32,
        ];
        frame.hand = [x, y, self.hand.speed * 4.2, 58.0];
        frame.melt = [
            if torn { 1.0 } else { 0.0 },
            if stays { 1.0 } else { 0.0 },
            (self.hand.speed / 500.0).min(1.0),
            if still { 1.0 } else { 0.0 },
        ];
        frame.splash = std::mem::take(&mut self.splash);
        frame.trail = self.trail.lags();
        frame.view = [
            self.screen[0] * self.scale,
            self.screen[1] * self.scale,
            self.scale,
            0.0,
        ];
        let Shift { by, grow } = std::mem::replace(&mut self.shift, Shift::NONE);
        frame.moved = [by[0], by[1], grow, 0.0];
        self.fresh = Fresh::No;
    }

    fn settle(&mut self) {
        let loud = self.loud.level();
        let senses = Senses {
            gaze: self.hand.gaze,
            loud,
            moods: self.mind.moods(loud),
        };
        let time = self.time;
        let [was, is] = &mut *self.settings;
        if let Some(before) = &self.before {
            before.form.settle(before.age(time), senses, was);
        }
        self.now.form.settle(self.now.age(time), senses, is);
        for (sheet, setting) in self.sheets.iter().zip(&mut *self.settings) {
            if let Some(sheet) = sheet {
                let place = &mut setting.places[usize::from(PAPER)];
                *place = place.of(&Place::grow([sheet.dots; 3]));
            }
        }
        for (i, setting) in self.settings.iter().enumerate() {
            self.frame.camera[i] = setting.camera;
            self.frame.wave[i] = setting.wave;
            self.frame.window[i] = setting.window;
            self.frame.rope[i] = setting.rope;
        }
    }

    /// Числа кадра.
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// Места частей прежней и новой фигуры.
    pub fn settings(&self) -> &[Setting; 2] {
        &self.settings
    }

    /// Громкость для волны.
    pub fn loudness(&self, out: &mut [f32; STEPS]) {
        self.loud.fill(self.time, out);
    }
}
