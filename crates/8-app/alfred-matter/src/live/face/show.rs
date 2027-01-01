//! Показ на экране: проигрыватель решает, что и когда, а здесь это пишется, лепится и рисуется.

use std::sync::Arc;

use super::super::cast::yields;
use super::super::hall::{Hall, Place};
use super::super::line::Wish;
use super::super::notes::Look;
use super::super::play::{Cue, Desk, Paper, Play};
use super::super::sign::{Mark, Sign};
use super::{Face, Job};
use crate::cloud::Mask;
use crate::layer::{Layer, ShowError};
use crate::scene::Page;
use crate::sketch::Things;
use crate::stage::{Pouring, Ready, Stage};
use crate::sys::Letters;
use crate::worker::Order;

/// Столько стоит готовая картина, если Альфред о ней забыл: обычно он убирает её сам и раньше.
const LOOKED_AT: f64 = 120.0;
/// Столько показ ждёт следующей строки.
const FORGOTTEN: f64 = 600.0;
/// Столько голос молчит между словами, и знак его при этом не гаснет.
const BREATHES: f64 = 0.6;

/// Идущий показ.
#[derive(Default)]
pub(super) struct Show {
    play: Option<(u32, Play)>,
    /// Надписи прежнего показа, которые ещё гаснут.
    fading: Option<Play>,
    /// Во сколько раз крупнее обычных его буквы.
    zoom: f32,
    /// Буквы листа, пока рассчитывается его перетекание.
    letters: Option<Letters>,
    /// Всё сказано и показано.
    is_over: bool,
    /// Когда в показ в последний раз что-то приходило.
    moved: f64,
    /// Следующее дело началось раньше, чем собралась сцена этого.
    is_behind: bool,
    /// Запас вещей: читается один раз и остаётся.
    things: Things,
    /// Знак, что хозяина слышат или о нём думают, и где он стоит.
    mark: Mark,
    spot: Spot,
}

/// Место знака: его середина и во сколько раз он крупнее обычного.
#[derive(Clone, Copy, Default)]
struct Spot {
    at: [f32; 2],
    zoom: f32,
    /// У края экрана, а не под картиной.
    is_low: bool,
}

impl Show {
    /// На смену пришло другое: ничего нового, а надписи гаснут.
    pub(super) fn close(&mut self) {
        if let Some((_, play)) = self.play.take() {
            self.fading = Some(play);
        }
    }

    /// Гаснущие надписи пропадают сразу: места их посчитаны для другого экрана.
    pub(super) fn hush(&mut self) {
        self.fading = None;
    }

    /// Нужны ли кадры надписям.
    pub(super) fn moves(&self) -> bool {
        self.fading.is_some() || self.play.as_ref().is_some_and(|(_, play)| play.moves())
    }

    /// Через сколько секунд показу снова нужен ход.
    pub(super) fn waits(&self, now: f64) -> f64 {
        let play = self.play.as_ref();
        play.map_or(f64::INFINITY, |(_, play)| play.waits(now))
    }

    /// Идёт ли показ с этим номером.
    pub(super) fn is_on(&self, number: u32) -> bool {
        self.play.as_ref().is_some_and(|(own, _)| *own == number)
    }

    /// Когда сядет или уже село то, что в показе прилетело последним. `None`: показа нет.
    pub(super) fn landed(&self) -> Option<f64> {
        self.play.as_ref().map(|(_, play)| play.whole())
    }

    /// Когда кончится или уже кончилось последнее движение в показе.
    pub(super) fn still(&self) -> f64 {
        let play = self.play.as_ref();
        play.map_or(f64::NEG_INFINITY, |(_, play)| play.still())
    }

    /// Стоит ли показ, в котором уже ничего не видно.
    pub(super) fn is_bare(&self, now: f64) -> bool {
        self.play
            .as_ref()
            .is_some_and(|(_, play)| play.is_bare(now))
    }

    /// С какой секунды на место стоящей сцены может прийти следующая.
    fn yields_at(&self) -> f64 {
        yields(self.is_behind, self.moved, self.still())
    }

    /// Начинается сцена дела; раньше секунды `moved` смотреть в ней не на что.
    fn begins(&mut self, moved: f64) {
        self.moved = moved;
        self.is_behind = false;
    }

    /// Следующая сцена уже ждёт. Собралась ли к этому мигу `now` стоящая?
    fn is_awaited(&mut self, now: f64) {
        if let Some((_, play)) = &mut self.play {
            play.hurry();
            self.is_behind |= play.is_working() || now < play.whole();
        }
    }

    /// Подмастерье рассчитал перемену для показа `number`.
    pub(super) fn made(&mut self, number: u32, ready: Ready) {
        if let Some((own, play)) = &mut self.play
            && *own == number
        {
            play.made(ready);
        }
    }
}

impl Face<'_> {
    /// Прочитать присланное к показу и сделать всё, чему пришло время.
    pub(super) fn perform(&mut self) -> Result<(), ShowError> {
        if let Some(number) = self.wanted.number() {
            if self.layer.is_hushed() {
                // Пока хозяин занят во весь экран, показывать некому, а потом речь уже прозвучит.
                self.want(Wish::Rest);
                return Ok(());
            }
            if self.is_carrying() {
                return Ok(());
            }
            let is_open = self.show.is_on(number);
            // Прежнее сначала рассматривают, а потом на его место приходит новое дело.
            if is_open || self.waits().is_none_or(|wait| wait <= 0.0) {
                if !is_open {
                    self.open_show(number)?;
                }
                while let Some(cue) = self.next_cue(number) {
                    self.hear(cue);
                }
                if self.inbox.has_next(number) {
                    self.show.is_awaited(self.layer.now);
                }
            }
        } else if self.waits().is_none_or(|wait| wait <= 0.0)
            && let Some((_, play)) = &mut self.show.play
        {
            play.cut();
        }
        let Show {
            play: Some((number, play)),
            letters,
            zoom,
            is_over,
            moved,
            ..
        } = &mut self.show
        else {
            return Ok(());
        };
        let mut table = Table {
            number: *number,
            layer: &mut self.layer,
            job: &mut self.job,
            letters,
            zoom: *zoom,
        };
        play.turn(&mut table)?;
        *moved = if play.is_working() {
            self.layer.now
        } else {
            moved.max(play.whole())
        };
        if self.inbox.sign().is_some() {
            // Пока с ним говорят о картине, она никуда не уходит.
            self.leaves = self.layer.now + LOOKED_AT;
        }
        if !*is_over && play.is_over(self.layer.now) {
            *is_over = true;
            self.leaves = self.layer.now + LOOKED_AT;
        }
        Ok(())
    }

    /// Следующее в показе. Сцен может ждать и две, поэтому, рассмотрена ли стоящая, спрашивают каждый
    /// раз заново.
    fn next_cue(&self, number: u32) -> Option<Cue> {
        let is_seen = self.layer.now >= self.show.yields_at();
        self.inbox.cue(number, is_seen)
    }

    fn hear(&mut self, cue: Cue) {
        if cue == Cue::Anew {
            self.show.begins(self.layer.now);
        }
        let Show { play, things, .. } = &mut self.show;
        if let Some((_, play)) = play {
            play.hear(cue, things);
            self.show.is_over = false;
            self.leaves = self.layer.now + FORGOTTEN;
        }
    }

    fn open_show(&mut self, number: u32) -> Result<(), ShowError> {
        self.forget_bare()?;
        self.settle_in()?;
        self.show.close();
        let room = self.room();
        let hall = Hall {
            free: room.free,
            scale: room.scale,
            place: match self.wanted {
                Wish::Work(_) => Place::Corner,
                _ => Place::Centre,
            },
        };
        let salt = format!("{number} {}", self.layer.now);
        self.show.zoom = hall.zoom();
        self.show.play = Some((number, Play::new(hall, None, &salt)));
        // Смотреть в пустом показе не на что, и первая сцена не ждёт.
        self.show.begins(f64::NEG_INFINITY);
        self.hurries = false;
        self.written = None;
        self.shown = self.wanted.clone();
        self.leaves = self.layer.now + FORGOTTEN;
        Ok(())
    }

    /// Экран начат с чистого места: идущему показу продолжать нечего.
    pub(super) fn drop_show(&mut self) {
        self.show.play = None;
        self.show.fading = None;
        if self.shown.number().is_some() && self.shown == self.wanted {
            self.want(Wish::Rest);
        }
    }

    /// Через сколько секунд стоящую сцену сменит следующая, если она уже ждёт.
    pub(super) fn next_scene_in(&self) -> f64 {
        let number = self.wanted.number();
        let number = number.filter(|number| self.show.is_on(*number));
        if number.is_some_and(|number| self.inbox.has_next(number)) {
            (self.show.yields_at() - self.layer.now).max(0.0)
        } else {
            f64::INFINITY
        }
    }

    /// Нужны ли кадры знаку: пока он просится на экран или ещё виден.
    pub(super) fn signs(&self) -> bool {
        self.show.mark.is_seen() || self.sign().is_some()
    }

    /// Какой знак сейчас нужен и где он стоит. Под картиной он на месте субтитров, а пока Альфред
    /// просто думает или говорит, у края экрана: заслонять работу хозяина ему незачем.
    fn sign(&self) -> Option<(Sign, Spot)> {
        if let (Some((_, play)), Some(sign)) = (&self.show.play, self.inbox.sign()) {
            let (at, zoom) = play.speech_spot();
            let is_low = false;
            return Some((sign, Spot { at, zoom, is_low }));
        }
        let sign = match &self.wanted {
            // Короткое раздумье, после которого сразу идёт ответ, не видно вовсе.
            Wish::Think if self.is_shown() || self.shown.number().is_some() => Sign::Think,
            _ if self.voices() => Sign::Listen,
            _ => return None,
        };
        let room = self.room();
        let (at, zoom, is_low) = (room.sign(), room.zoom(), true);
        Some((sign, Spot { at, zoom, is_low }))
    }

    /// Звучит ли голос Альфреда при листе или сцене дела. Пока слов нет, видна сама волна.
    fn voices(&self) -> bool {
        let is_heard = match &self.shown {
            Wish::Say(text) | Wish::Ask(text) => !text.is_empty() && self.goes_on(),
            Wish::Work(_) => self.is_shown(),
            _ => false,
        };
        is_heard && self.inbox.quiet() < BREATHES
    }

    /// Надписи этого кадра.
    pub(super) fn caption(&mut self, dt: f32) -> Result<(), ShowError> {
        let alarms = self.alarm_notes(dt);
        let sign = self.sign();
        let (stage, now) = (&self.layer.stage, self.layer.now);
        let mut notes = Vec::new();
        if let Some(play) = &mut self.show.fading {
            notes.extend(play.notes(stage, now, dt, true));
        }
        self.show.fading.take_if(|play| play.is_gone());
        if let Some((_, play)) = &mut self.show.play {
            if self.inbox.sign().is_some() {
                play.hush_speech();
            }
            notes.extend(play.notes(stage, now, dt, false));
        }
        // С места на место знак не прыгает: на новом он появится, когда погаснет на прежнем.
        let is_low = self.show.spot.is_low;
        let sign = sign.filter(|(_, spot)| !self.show.mark.is_seen() || spot.is_low == is_low);
        if let Some((_, spot)) = sign {
            self.show.spot = spot;
        }
        let Spot { at, zoom, is_low } = self.show.spot;
        // У края волне тесно: громкая ушла бы за край экрана и задела бы лист над собой.
        let calm = if is_low { 0.65 } else { 1.0 };
        let (sign, level) = (sign.map(|(sign, _)| sign), calm * self.inbox.level());
        notes.extend(self.show.mark.turn(sign, level, at, zoom, dt));
        // Предупреждение лежит поверх всего остального.
        notes.extend(alarms);
        self.layer.caption(notes, self.room().zoom())
    }
}

/// Рабочий стол проигрывателя: настоящий слой и подмастерье.
struct Table<'a> {
    number: u32,
    layer: &'a mut Layer,
    job: &'a mut Job,
    letters: &'a mut Option<Letters>,
    zoom: f32,
}

impl Desk for Table<'_> {
    type Error = ShowError;

    fn stage(&mut self) -> &mut Stage {
        &mut self.layer.stage
    }

    fn now(&self) -> f64 {
        self.layer.now
    }

    fn note(&mut self, text: &str, look: Look) -> Result<[f32; 2], ShowError> {
        self.layer.measure(text, look, self.zoom)
    }

    fn page(&mut self, page: &Page, most: [f32; 2]) -> Result<Paper, ShowError> {
        let (letters, mask) = self.layer.write_within(page, most, self.zoom)?;
        let size = letters.size();
        *self.letters = Some(letters);
        let mask = Arc::new(mask);
        Ok(Paper { size, mask })
    }

    fn big(&mut self, text: &str, most: [f32; 2]) -> Result<Arc<Mask>, ShowError> {
        self.layer.headline(text, most).map(Arc::new)
    }

    fn is_free(&self) -> bool {
        matches!(self.job, Job::Nothing)
    }

    fn pour(&mut self, pour: Pouring) {
        self.layer.worker.ask(Order::Pour(pour));
        *self.job = Job::Playing(self.number);
    }

    fn begin(&mut self, ready: Ready) {
        let letters = if ready.keeps_sheet() {
            None
        } else {
            self.letters.take()
        };
        self.layer.begin(ready, letters);
    }
}
