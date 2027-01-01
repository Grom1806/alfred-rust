//! Слой: окно поверх экрана, видеокарта и сцена вместе. Здесь один кадр от начала до конца, сон
//! между кадрами и уход с экрана, когда хозяин занят. Что показывать, решают [`crate::show`] и
//! [`crate::live`].

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::cloud::Mask;
use crate::form::{Form, silhouette};
use crate::live::{Look, Note};
use crate::report::Report;
use crate::scene::Page;
use crate::stage::{Ready, Shift, Stage};
use crate::sys::{
    Bell, Gpu, Letters, Overlay, Painter, Paper, Screen, Scribe, Stopwatch, Surface, SysError,
    Touch, is_owner_busy, load, save, wait,
};
use crate::worker::{Gone, Worker};

/// Почему показ не состоялся.
#[derive(Debug, thiserror::Error)]
pub enum ShowError {
    /// Windows или видеокарта отказали.
    #[error(transparent)]
    System(#[from] SysError),
    /// Экрана с таким номером нет.
    #[error("экрана с номером {0} нет")]
    NoScreen(usize),
    /// Второй экран выключен, а главный без спроса занимать нельзя.
    #[error("второго экрана нет, а главный нужно назвать прямо: --screen 0")]
    OnlyMain,
    /// Окно закрыло бы хозяину мышь.
    #[error("мышь не проходит сквозь прозрачное окно, показ отменён")]
    Blocking,
    /// Windows принимает за игру саму материю: показываться значило бы мигать.
    #[error("Windows принимает материю за игру во весь экран, ухожу")]
    TakenForGame,
    /// Лепка точек остановилась.
    #[error("лепка точек остановилась")]
    Stuck,
    /// Кадр не записался.
    #[error("кадр не записался: {0}")]
    Shot(#[from] std::io::Error),
}

impl From<Gone> for ShowError {
    fn from(_: Gone) -> Self {
        Self::Stuck
    }
}

/// Как открыть слой.
#[derive(Clone, Debug)]
pub(crate) struct Setup {
    /// Сколько точек.
    pub(crate) dots: usize,
    /// Прозрачный слой, а не обычное окно для проб.
    pub(crate) clear: bool,
    /// Складывать кадры картинками в эту папку.
    pub(crate) shots: Option<PathBuf>,
}

/// Прежний слой: он виден, пока на новом экране не показан первый кадр, иначе всё бы моргнуло.
struct Leaving {
    /// Держит на экране последний кадр.
    _surface: Surface,
    _overlay: Overlay,
    /// Сколько ещё кадров нового слоя ему стоять.
    frames: u32,
}

/// Открытый слой.
pub(crate) struct Layer {
    pub(crate) screen: Screen,
    pub(crate) stage: Stage,
    pub(crate) report: Report,
    /// Часы показа в секундах: идут и в кадрах, и во сне. Программа живёт неделями, а шаг кадра в
    /// 1/240 секунды при малой точности потерялся бы уже на вторые сутки.
    pub(crate) now: f64,
    setup: Setup,
    letters: [Option<Letters>; 2],
    /// Надписи поверх точек и картинки их букв.
    notes: Vec<Note>,
    captions: Vec<(Look, Box<str>, Letters)>,
    /// Во сколько раз они крупнее обычных.
    zoom: f32,
    /// Когда фигура примерена к нажатиям и двигалась ли она тогда: на каждом кадре мерить незачем.
    felt: Option<(f64, bool)>,
    /// Можно ли нажимать на фигуры; на лист можно и без этого.
    pub(crate) figures_take_presses: bool,
    /// Нажатия сейчас нужны программам под материей, ей самой ни одного.
    through: bool,
    hushed: bool,
    /// Когда в последний раз спрашивали, не занят ли хозяин, и когда вернулись после «занят».
    checked: f64,
    returned: f64,
    /// Сколько раз подряд «занят» приходило сразу после возвращения.
    blinks: u32,
    last: Option<Instant>,
    /// Сколько тактов экрана держится кадр и сколько секунд длится такт, по замеру.
    beats: u32,
    beat: f32,
    // Порядок полей ниже важен: сначала отпускается поверхность, потом окна и видеокарта.
    pub(crate) worker: Worker,
    leaving: Option<Leaving>,
    surface: Option<Surface>,
    stopwatch: Stopwatch,
    painter: Painter,
    scribe: Scribe,
    gpu: Gpu,
    touch: Touch,
    overlay: Overlay,
    bell: Bell,
}

impl Layer {
    /// Открыть видеокарту и окна. На экране пока ничего нет.
    pub(crate) fn open(screen: Screen, setup: Setup, bell: &Bell) -> Result<Self, ShowError> {
        let began = Instant::now();
        let gpu = Gpu::open()?;
        let ring = bell.clone();
        let mut layer = Self {
            stage: Stage::new(setup.dots, screen.units(), screen.scale),
            report: Report::new(gpu.name(), setup.dots, screen.size, screen.scale),
            now: 0.0,
            letters: [None, None],
            notes: Vec::new(),
            captions: Vec::new(),
            zoom: 1.0,
            felt: None,
            figures_take_presses: true,
            through: false,
            hushed: false,
            checked: f64::NEG_INFINITY,
            returned: f64::NEG_INFINITY,
            blinks: 0,
            last: None,
            beats: 1,
            beat: 1.0 / 60.0,
            worker: Worker::hire(move || ring.ring()),
            leaving: None,
            surface: None,
            stopwatch: Stopwatch::new(&gpu)?,
            painter: Painter::new(&gpu, setup.dots)?,
            scribe: Scribe::new()?,
            touch: Touch::new()?,
            overlay: Overlay::new(&screen, setup.clear)?,
            gpu,
            bell: bell.clone(),
            screen,
            setup,
        };
        layer.aim();
        layer.report.started(began.elapsed(), load());
        Ok(layer)
    }

    /// Сколько всего точек.
    pub(crate) fn dots(&self) -> usize {
        self.setup.dots
    }

    /// Хозяин занят во весь экран, слоя на экране нет.
    pub(crate) fn is_hushed(&self) -> bool {
        self.hushed
    }

    /// Начать всё с пустого экрана `screen`. Прежнее исчезает сразу, без полёта.
    pub(crate) fn start_over(&mut self, screen: Screen) -> Result<(), ShowError> {
        self.clear_screen();
        if screen != self.screen {
            self.overlay = Overlay::new(&screen, self.setup.clear)?;
            self.screen = screen;
        }
        self.stage = Stage::new(self.setup.dots, screen.units(), screen.scale);
        self.letters = [None, None];
        self.notes.clear();
        self.captions.clear();
        self.aim();
        Ok(())
    }

    /// Перейти на экран `screen`, а всё видимое оставить где было, посреди полёта тоже.
    pub(crate) fn move_to(&mut self, screen: Screen) -> Result<(), ShowError> {
        /// Первый кадр ложится на экран не сразу, как показан.
        const OVERLAP: u32 = 3;
        let overlay = Overlay::new(&screen, self.setup.clear)?;
        self.touch.cover(&self.screen, &[]);
        self.felt = None;
        let was = std::mem::replace(&mut self.screen, screen);
        let left = std::mem::replace(&mut self.overlay, overlay);
        if let Some(surface) = self.surface.take() {
            self.leaving = Some(Leaving {
                _surface: surface,
                _overlay: left,
                frames: OVERLAP,
            });
        }
        let shift = Shift {
            by: screen.inside(was.at),
            grow: was.scale / screen.scale,
        };
        if (shift.grow - 1.0).abs() > 0.001 {
            // Буквы надписей написаны под прежний масштаб.
            self.notes.clear();
            self.captions.clear();
        }
        self.stage.rebase(screen.units(), screen.scale, shift);
        Ok(())
    }

    /// Пока на экране пусто, начать часы сцены заново: движение считается из них, и за много часов
    /// их точности ему перестало бы хватать.
    pub(crate) fn rewind(&mut self) {
        const LONG: f32 = 600.0;
        if self.stage.is_empty() && self.stage.time() > LONG {
            self.stage = Stage::new(self.setup.dots, self.screen.units(), self.screen.scale);
            self.letters = [None, None];
            self.aim();
        }
    }

    fn aim(&mut self) {
        let dots = Arc::clone(self.stage.dots());
        self.painter.aim(&self.gpu, &dots, self.stage.orders());
    }

    /// Написать лист шириной `width`: картинка букв и места, где они стоят.
    pub(crate) fn write(&self, page: &Page, width: f32) -> Result<(Letters, Mask), ShowError> {
        self.write_within(page, [width, f32::INFINITY], 1.0)
    }

    /// Написать лист не больше `most` буквами в `zoom` раз крупнее обычных.
    pub(crate) fn write_within(
        &self,
        page: &Page,
        most: [f32; 2],
        zoom: f32,
    ) -> Result<(Letters, Mask), ShowError> {
        let paper = self.paper(zoom);
        Ok(self.scribe.page(&self.gpu, page, most, paper)?)
    }

    /// Размер надписи поверх точек вместе с полями.
    pub(crate) fn measure(&self, text: &str, look: Look, zoom: f32) -> Result<[f32; 2], ShowError> {
        Ok(self.scribe.note_size(text, look, self.paper(zoom))?)
    }

    /// Места букв крупной надписи не больше `most`.
    pub(crate) fn headline(&self, text: &str, most: [f32; 2]) -> Result<Mask, ShowError> {
        let scale = self.screen.scale;
        Ok(self.scribe.big(&self.gpu, text, most, scale)?)
    }

    /// Надписи следующего кадра. Буквы рисуются один раз и держатся, пока надпись на экране.
    pub(crate) fn caption(&mut self, notes: Vec<Note>, zoom: f32) -> Result<(), ShowError> {
        if (self.zoom - zoom).abs() > 0.001 {
            self.captions.clear();
            self.zoom = zoom;
        }
        let is_for = |(look, text, _): &(Look, Box<str>, Letters), note: &Note| {
            *look == note.look && *text == note.text
        };
        self.captions
            .retain(|caption| notes.iter().any(|note| is_for(caption, note)));
        for note in &notes {
            if !self.captions.iter().any(|caption| is_for(caption, note)) {
                let paper = self.paper(zoom);
                let letters = self.scribe.note(&self.gpu, &note.text, note.look, paper)?;
                let caption = (note.look, note.text.clone(), letters);
                self.captions.push(caption);
            }
        }
        self.notes = notes;
        Ok(())
    }

    fn paper(&self, zoom: f32) -> Paper {
        let scale = self.screen.scale;
        Paper { scale, zoom }
    }

    /// Начать рассчитанное перетекание; `letters`: буквы, если в нём пришёл новый лист.
    pub(crate) fn begin(&mut self, ready: Ready, letters: Option<Letters>) {
        self.touch.cover(&self.screen, &[]);
        self.felt = None;
        let keeps_sheet = ready.keeps_sheet();
        self.stage.begin(ready);
        self.aim();
        if !keeps_sheet {
            self.letters.swap(0, 1);
            self.letters[1] = letters;
        }
    }

    /// Нажатие по материи: точки брызгают. Ответ: какая кнопка листа под ним, если она есть.
    pub(crate) fn press(&mut self, at: [f32; 2]) -> Option<usize> {
        self.stage.splash(at, 1150.0, 56.0);
        self.report.presses += 1;
        self.key_at(at)
    }

    /// Какая кнопка листа в этом месте.
    pub(crate) fn key_at(&self, at: [f32; 2]) -> Option<usize> {
        let (Form::Page { window }, Some(letters)) = (self.stage.form(), &self.letters[1]) else {
            return None;
        };
        letters.button_at([at[0] - window.x, at[1] - window.y])
    }

    /// Насколько открыта первая кнопка красного окна, от 0 до 1.
    pub(crate) fn open_key(&mut self, opened: f32) {
        if let Some(letters) = &mut self.letters[1] {
            letters.opened = opened;
        }
    }

    /// Встать поверх окон, которые тоже держатся сверху.
    pub(crate) fn raise(&self) {
        self.overlay.raise();
    }

    /// Пропускать ли все нажатия насквозь. Отдаёт место под собой сразу, не дожидаясь перетекания.
    pub(crate) fn let_through(&mut self, through: bool) {
        if through != self.through {
            self.through = through;
            self.felt = None;
            self.touch.cover(&self.screen, &[]);
        }
    }

    /// Спросить про занятость хозяина сразу, а не когда подойдёт срок.
    pub(crate) fn ask_soon(&mut self) {
        self.checked = f64::NEG_INFINITY;
    }

    /// Уйти с экрана, если хозяин играет или смотрит во весь экран, и вернуться потом.
    ///
    /// `false`: `patience` раз подряд только вернулись, а Windows уже снова говорит «занят». Похоже,
    /// за игру она принимает саму материю. Мигать на экране хуже, чем закончить показ.
    pub(crate) fn be_polite(&mut self, patience: u32) -> bool {
        const EVERY: f64 = 1.0;
        const TOO_SOON: f64 = 3.0;
        if !self.setup.clear || self.now - self.checked < EVERY {
            return true;
        }
        self.checked = self.now;
        let busy = is_owner_busy();
        if busy && !self.hushed {
            // На пустом экране за игру принимать нечего: это правда игра.
            let blink = self.surface.is_some() && self.now - self.returned < TOO_SOON;
            self.blinks = if blink { self.blinks + 1 } else { 0 };
            self.report.hushed += 1;
            self.report.taken_for_game = self.blinks >= patience;
            self.clear_screen();
        } else if self.hushed && !busy {
            self.returned = self.now;
        }
        self.hushed = busy;
        !self.report.taken_for_game
    }

    /// Убрать всё с экрана и отдать память, которая была для него нужна.
    pub(crate) fn clear_screen(&mut self) {
        self.touch.cover(&self.screen, &[]);
        self.felt = None;
        self.last = None;
        self.leaving = None;
        if self.surface.take().is_some() {
            self.overlay.hide();
            self.painter.relax();
            self.scribe.relax();
            self.gpu.relax();
        }
    }

    /// Не осталось ли на экране ничего: ни точек, ни надписей.
    fn is_empty(&self) -> bool {
        self.stage.is_empty() && self.notes.is_empty()
    }

    /// Нужен ли сейчас кадр.
    pub(crate) fn needs_frame(&self) -> bool {
        // Стоящее окно кадров не просит, но после чужой игры его нужно нарисовать заново.
        let wiped = self.surface.is_none() && !self.is_empty();
        (self.stage.alive() || wiped) && !self.hushed
    }

    /// Дождаться очереди кадра. Ответ: сколько секунд прошло с прошлого и сколько на деле.
    pub(crate) fn await_frame(&mut self) -> Result<(f32, Option<Duration>), ShowError> {
        if self.surface.is_none() {
            self.overlay.show();
            if !self.overlay.lets_through(&self.screen) {
                return Err(ShowError::Blocking);
            }
            let window = self.overlay.handle();
            let (size, clear) = (self.screen.size, self.setup.clear);
            self.surface = Some(Surface::new(&self.gpu, window, size, clear)?);
        }
        if let Some(surface) = &self.surface {
            surface.await_turn();
        }
        let real = self.last.replace(Instant::now()).map(|was| was.elapsed());
        // Для снимков время идёт ровными шагами, как бы долго кадр ни рисовался.
        let dt = match (&self.setup.shots, real) {
            (None, Some(real)) => real.as_secs_f32(),
            _ => 1.0 / 60.0,
        };
        self.now += f64::from(dt);
        if real.is_some() {
            self.beat += (dt / self.beats as f32 - self.beat) * 0.1;
        }
        Ok((dt, real))
    }

    /// Через сколько секунд начатый кадр окажется на экране.
    pub(crate) fn ahead(&self) -> f32 {
        self.beat * self.beats as f32
    }

    /// Сколько тактов экрана держать этот кадр. Полёт и ответ на мышь идут с полной частотой, а
    /// спокойной фигуре на экране в 240 герц хватает каждого третьего такта.
    fn pace(&self) -> u32 {
        const ENOUGH: f32 = 1.0 / 75.0;
        /// Знаку из четырёх точек хватает и этого.
        const FEW: f32 = 1.0 / 48.0;
        let enough = if self.stage.is_empty() { FEW } else { ENOUGH };
        if self.stage.is_calm() {
            (enough / self.beat.max(0.001)) as u32
        } else {
            1
        }
        .clamp(1, 4)
    }

    /// Нарисовать и показать кадр, на котором сцена стоит сейчас.
    pub(crate) fn draw(&mut self, real: Option<Duration>) -> Result<(), ShowError> {
        self.feel();
        let work = Instant::now();
        let gpu_ms = self.stopwatch.start(&self.gpu);
        // Видны одни надписи: двигать и рисовать все точки ради них незачем.
        let is_empty = self.stage.is_empty();
        if !is_empty {
            self.painter.step(&self.gpu, &self.stage)?;
        }
        let letters = self.letters.each_ref().map(Option::as_ref);
        let Some(surface) = &self.surface else {
            return Ok(());
        };
        let notes = self.notes.iter().filter_map(|note| {
            let mut known = self.captions.iter();
            known
                .find(|(look, text, _)| *look == note.look && *text == note.text)
                .map(|(.., letters)| (note, letters))
        });
        let notes = (notes, self.zoom);
        if is_empty {
            self.painter.jot(&self.gpu, surface, &self.stage, notes)?;
        } else {
            self.painter
                .draw(&self.gpu, surface, &self.stage, letters, notes)?;
        }
        self.stopwatch.stop(&self.gpu);
        if let Some(folder) = &self.setup.shots {
            const EACH: usize = 6;
            if self.report.frames().is_multiple_of(EACH) {
                let (size, pixels) = surface.picture(&self.gpu)?;
                let name = format!("{:05}.bmp", self.report.frames());
                save(&folder.join(name), size, &pixels)?;
            }
        }
        self.report.frame(real, work.elapsed(), gpu_ms);
        self.beats = self.pace();
        surface.show(self.beats)?;
        self.leaving.take_if(|leaving| {
            leaving.frames -= 1;
            leaving.frames == 0
        });
        if !self.stage.is_pouring() {
            self.letters[0] = None;
        }
        Ok(())
    }

    /// Когда фигура встала, нажатия принимает она сама, а всё вокруг остаётся программам. Пока она
    /// занята делом, мерка быстро стареет: лупа ушла, а нажатия под ней нужны уже программе.
    fn feel(&mut self) {
        const STALE: f64 = 0.2;
        let moving = self.stage.is_busy();
        let fits = self
            .felt
            .is_some_and(|(at, moved)| moving == moved && (!moving || self.now - at < STALE));
        if !self.setup.clear || self.through || self.stage.is_pouring() || fits {
            return;
        }
        let parts = match self.stage.form() {
            Form::Page { window } if self.stage.page_is_whole() => vec![*window],
            Form::Figure { .. } if self.figures_take_presses => {
                let (dots, place) = (self.stage.dots(), &self.stage.settings()[1]);
                silhouette(dots, place, self.screen.units(), 10.0)
            }
            _ => return,
        };
        self.felt = Some((self.now, moving));
        self.touch.cover(&self.screen, &parts);
    }

    /// Поток спит не дольше `limit` секунд. Если на экране пусто, прозрачное окно на это время
    /// убрано совсем. `idle`: впрок ничего не готовится, и сон идёт в замер покоя.
    pub(crate) fn sleep(&mut self, limit: f64, idle: bool) {
        if self.is_empty() || self.hushed {
            self.clear_screen();
        } else {
            self.feel();
        }
        self.last = None;
        // Пока на экране что-то стоит, нужно заметить начавшуюся игру, а пока показ скрыт, её
        // конец. Чаще раза в две секунды незачем. На пустом экране не нужно и это.
        let limit = if self.hushed || self.surface.is_some() {
            limit.min(2.0)
        } else {
            limit
        };
        let limit = limit
            .is_finite()
            .then(|| Duration::from_secs_f64(limit.max(0.0)));
        let (before, began) = (load(), Instant::now());
        wait(&self.bell, limit);
        let (slept, after) = (began.elapsed(), load());
        self.now += slept.as_secs_f64();
        if idle {
            self.report.rest(slept, before, after);
            if self.surface.is_none() {
                self.report.emptied(after, self.gpu.memory());
            }
        }
    }

    /// Показ окончен.
    pub(crate) fn finish(mut self) -> Report {
        self.report.ended(load(), self.gpu.memory());
        self.report
    }
}
