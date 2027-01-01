//! Плеер: что играет, что дальше и как это выглядит.
//!
//! Сам плеер звука не трогает: он говорит, что сделать ([`Ask`]), и слушает, что вышло ([`Heard`]).
//! Поэтому он одинаково работает и в окне, и в проверке без звуковой карты.

mod deck;
mod deeds;
mod list;
mod panel;
mod pattern;
mod view;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

pub use deck::{Deck, Sleep};

use crate::face::{Face, LOUD};
use crate::kit::dress::Dress;
use crate::line::{Mute, Say};
use crate::look::{Look, Palette};
use crate::shelf::{Section, Shelf, Shown, Tags, Track};
use list::List;
use pattern::Pattern;

/// «Назад» после стольких секунд возвращает в начало этой же записи.
const REWIND: f32 = 4.0;
/// С этой длины запись помнит, где её оставили: лекцию продолжают, а нашид слушают сначала.
const LONG: f32 = 600.0;
/// Столько мест в длинных записях помнится.
const PLACES: usize = 200;
/// Громкость неизмеренной записи: ровный тихий узор.
const QUIET: u8 = 26;

/// Что плеер просит у звука и у Windows.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Открыть файл и встать на это место.
    Load {
        /// Номер просьбы: ответы на прежние больше не нужны.
        turn: u32,
        /// Файл.
        path: Arc<Path>,
        /// Секунда записи.
        at: f32,
    },
    /// Перейти на другое место.
    Seek {
        /// Номер просьбы.
        turn: u32,
        /// Секунда записи.
        at: f32,
    },
    /// Играть.
    Play,
    /// Замолчать и ждать.
    Pause,
    /// Скорость: 1 обычная.
    Speed(f32),
    /// Громкость от 0 до 1.
    Volume(f32),
    /// Измерить громкость файла и прочитать, что он о себе знает.
    Measure(Arc<Path>),
    /// Дать хозяину выбрать файлы.
    Pick,
    /// Записать на диск то, что надо помнить.
    Save,
}

/// Чем кончилась запись.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum End {
    /// Не кончилась.
    #[default]
    Not,
    /// Доиграла.
    Done,
    /// Файл не открылся или испорчен.
    Broken,
    /// Звуку некуда играть: ни колонок, ни наушников.
    Mute,
}

/// Что сейчас слышно.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Heard {
    /// На какую просьбу это ответ.
    pub turn: u32,
    /// Секунда записи.
    pub at: f32,
    /// Длина записи.
    pub secs: f32,
    /// Громкость этого мига от 0 до 1.
    pub level: f32,
    /// Звук дошёл до колонок. Раньше этого «играет» было бы неправдой: файл мог и не открыться.
    pub going: bool,
    /// Кончилась ли она.
    pub end: End,
}

/// Просили играть, а звука ещё нет.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Wait {
    #[default]
    No,
    /// Ждут именно эту запись.
    This,
    /// Ждут любую: битую можно пройти мимо.
    Any,
}

/// Просьба к плееру: кнопка, клавиша наушников или слова хозяина.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    /// Играть.
    Play,
    /// Пауза.
    Pause,
    /// Играть или пауза, что сейчас наоборот.
    Flip,
    /// Следующая.
    Next,
    /// Предыдущая.
    Back,
    /// На эту секунду.
    Seek(f32),
    /// Вперёд или назад на столько секунд.
    By(f32),
    /// Скорость.
    Speed(f32),
    /// Громкость.
    Volume(f32),
    /// Когда уснуть.
    Sleep(Sleep),
    /// Добавить в избранное или убрать.
    Star(bool),
}

/// С чем открыть плеер.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wish {
    /// Какой раздел показать.
    pub shown: Option<Shown>,
    /// Что найти.
    pub find: String,
    /// Сразу играть.
    pub play: bool,
}

/// Что помнится между запусками.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// Что стояло последним.
    now: Option<PathBuf>,
    /// На какой секунде.
    at: f32,
    speed: f32,
    volume: f32,
    shown: Shown,
    mine: Vec<PathBuf>,
    stars: Vec<PathBuf>,
    /// Где остановились в длинных записях, новые в конце.
    places: Vec<(PathBuf, f32)>,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            now: None,
            at: 0.0,
            speed: 1.0,
            volume: 0.8,
            shown: Shown::All,
            mine: Vec::new(),
            stars: Vec::new(),
            places: Vec::new(),
        }
    }
}

/// Громкость записи по времени.
#[derive(Clone, Debug)]
struct Wave {
    loud: Rc<[u8]>,
    /// Растёт, когда измерено больше.
    version: u32,
}

/// Плеер.
pub struct Player {
    look: Look,
    paint: Palette,
    shelf: Shelf,
    deck: Deck,
    /// Играет или стоит.
    on: bool,
    at: f32,
    secs: f32,
    level: f32,
    end: End,
    wait: Wait,
    turn: u32,
    speed: f32,
    volume: f32,
    sleep: Sleep,
    clock: f64,
    places: Vec<(PathBuf, f32)>,
    waves: HashMap<Arc<Path>, Wave>,
    small: HashMap<Arc<Path>, (u32, Rc<Face>)>,
    pattern: Pattern,
    list: List,
    /// Карточка «Вид».
    dress: Dress,
    /// Узор ведут пальцем.
    led: bool,
    /// Какая по счёту запись стоит: по нему узор узнаёт, что она сменилась.
    count: u32,
    asks: Vec<Ask>,
    says: Vec<Say>,
}

impl Player {
    /// Плеер с полкой в папке `home` и тем, что запомнилось.
    pub fn new(home: &Path, saved: Saved, look: Look) -> Self {
        let shelf = Shelf::open(home, saved.mine, saved.stars);
        let mut player = Self {
            paint: look.palette(),
            look,
            shelf,
            deck: Deck::default(),
            on: false,
            at: 0.0,
            secs: 0.0,
            level: 0.0,
            end: End::Not,
            wait: Wait::No,
            turn: 0,
            speed: saved.speed.clamp(0.5, 2.0),
            volume: saved.volume.clamp(0.0, 1.0),
            sleep: Sleep::Off,
            clock: 0.0,
            places: saved.places,
            waves: HashMap::new(),
            small: HashMap::new(),
            pattern: Pattern::default(),
            list: List::new(saved.shown),
            dress: Dress::default(),
            led: false,
            count: 0,
            asks: Vec::new(),
            says: Vec::new(),
        };
        let last = saved.now.as_deref().and_then(|path| player.shelf.get(path));
        let first = last.cloned().or_else(|| {
            let all = player.shelf.list(saved.shown, "");
            all.into_iter().next()
        });
        if let Some(track) = first {
            let same = saved.now.as_deref() == Some(&*track.path);
            let section = player.shelf.list(Shown::Only(track.section), "");
            player.load(
                section,
                &track.path,
                Some(if same { saved.at } else { 0.0 }),
            );
        } else {
            player.shelf.lay_out();
        }
        player.asks.push(Ask::Speed(player.speed));
        player.asks.push(Ask::Volume(player.volume));
        player
    }

    /// Что запомнить до следующего раза.
    pub fn saved(&self) -> Saved {
        Saved {
            now: self.deck.now().map(|track| track.path.to_path_buf()),
            at: self.at,
            speed: self.speed,
            volume: self.volume,
            shown: self.list.shown(),
            mine: self.shelf.mine().to_vec(),
            stars: self.shelf.stars().to_vec(),
            places: self.places.clone(),
        }
    }

    /// Краски окна.
    pub fn paint(&self) -> &Palette {
        &self.paint
    }

    /// Запись о виде.
    pub fn look(&self) -> &Look {
        &self.look
    }

    /// Надеть другой вид.
    pub fn wear(&mut self, look: Look) {
        self.paint = look.palette();
        self.look = look;
        self.asks.push(Ask::Save);
    }

    /// Играет ли сейчас.
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Что стоит, на какой секунде и сколько всего.
    pub fn now(&self) -> Option<(&Track, f32, f32)> {
        self.deck.now().map(|track| (track, self.at, self.secs))
    }

    /// Просьбы, накопленные с прошлого раза.
    pub fn take_asks(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.asks)
    }

    /// Что сказать Альфреду.
    pub fn take_says(&mut self) -> Vec<Say> {
        std::mem::take(&mut self.says)
    }

    /// Открыть или закрыть карточку «Вид».
    pub fn flip_panel(&mut self) {
        self.dress.flip();
    }

    /// Поставить запись из списка. Без места длинная запись продолжится там, где её оставили.
    fn load(&mut self, list: Vec<Track>, path: &Path, at: Option<f32>) {
        self.keep_place();
        self.deck.set(list, path);
        self.begin(at);
    }

    /// Начать то, на чём стоит очередь.
    fn begin(&mut self, at: Option<f32>) {
        let Some(track) = self.deck.now().cloned() else {
            return;
        };
        let kept = || {
            let (_, at) = self.places.iter().find(|(path, _)| **path == *track.path)?;
            Some(*at)
        };
        self.at = at.or_else(kept).unwrap_or(0.0).max(0.0);
        self.secs = track.secs;
        self.count += 1;
        self.level = 0.0;
        self.end = End::Not;
        self.turn += 1;
        self.asks.push(Ask::Load {
            turn: self.turn,
            path: Arc::clone(&track.path),
            at: self.at,
        });
        self.asks.push(Ask::Measure(track.path));
        self.asks.push(Ask::Save);
        self.wait = Wait::No;
        if self.on {
            self.asks.push(Ask::Play);
            self.wait = Wait::This;
        }
    }

    /// Просили не эту запись, а любую.
    fn any(&mut self) {
        if self.on {
            self.wait = Wait::Any;
        }
    }

    /// Запомнить, где остановились в длинной записи.
    fn keep_place(&mut self) {
        let Some(track) = self.deck.now() else { return };
        self.places.retain(|(path, _)| **path != *track.path);
        let inside = self.at > 30.0 && self.at < self.secs - 30.0;
        if self.secs >= LONG && inside {
            self.places.push((track.path.to_path_buf(), self.at));
            if self.places.len() > PLACES {
                self.places.remove(0);
            }
        }
    }

    fn tell(&mut self) {
        let said = self.deck.now().map(|track| Say::Playing {
            title: track.title.to_string(),
            author: track.author.to_string(),
            section: track.section.name().to_owned(),
            secs: self.secs,
        });
        self.says.extend(said);
    }

    /// Просьба Альфреда. Скорость, громкость и сон ничем себя не выдают, а он ждёт, послушались ли.
    pub fn told(&mut self, what: Do) {
        let turned = match what {
            Do::Star(_) => Some(self.deck.now().is_some()),
            Do::Speed(_) | Do::Volume(_) | Do::Sleep(_) => Some(true),
            _ => None,
        };
        self.act(what);
        self.says.extend(turned.map(Say::Turned));
    }

    /// Кнопка, клавиша наушников или [`Player::told`].
    pub fn act(&mut self, what: Do) {
        match what {
            Do::Play => self.play(),
            Do::Pause => self.pause(),
            Do::Flip => {
                if self.on {
                    self.pause();
                } else {
                    self.play();
                }
            }
            Do::Next => {
                self.keep_place();
                if self.deck.step(1) {
                    self.begin(None);
                    self.any();
                }
            }
            Do::Back if self.at > REWIND => self.seek(0.0),
            Do::Back => {
                self.keep_place();
                if self.deck.step(-1) {
                    self.begin(None);
                } else {
                    self.seek(0.0);
                }
            }
            Do::Seek(at) => self.seek(at),
            Do::By(secs) => self.seek(self.at + secs),
            Do::Speed(speed) => {
                self.speed = speed.clamp(0.5, 2.0);
                self.asks.push(Ask::Speed(self.speed));
                self.asks.push(Ask::Save);
            }
            Do::Volume(volume) => {
                self.volume = volume.clamp(0.0, 1.0);
                self.asks.push(Ask::Volume(self.volume * self.sleep.hush()));
                self.asks.push(Ask::Save);
            }
            Do::Sleep(sleep) => {
                self.sleep = sleep;
                self.asks.push(Ask::Volume(self.volume * sleep.hush()));
            }
            Do::Star(on) => self.star(on),
        }
    }

    /// Очередь пуста, но на полку могли что-то положить уже после запуска: первая запись встаёт в
    /// узор. `false`: очередь не пуста или класть в неё нечего.
    pub fn fill(&mut self) -> bool {
        if self.deck.now().is_some() {
            return false;
        }
        self.shelf.refresh();
        self.list.stale();
        let list = self.shelf.list(Shown::All, "");
        let Some(first) = list.first().map(|track| Arc::clone(&track.path)) else {
            return false;
        };
        self.load(list, &first, None);
        true
    }

    fn play(&mut self) {
        if self.deck.now().is_none() {
            self.on = true;
            if self.fill() {
                self.any();
            } else {
                self.on = false;
                self.says.push(Say::None("записи".to_owned()));
            }
            return;
        }
        if self.end != End::Not {
            let from_start = (self.end == End::Done).then_some(0.0);
            self.on = true;
            self.begin(from_start.or(Some(self.at)));
            return;
        }
        if !self.on {
            self.on = true;
            self.asks.push(Ask::Play);
            self.wait = Wait::This;
        }
    }

    fn pause(&mut self) {
        if self.on {
            self.on = false;
            self.wait = Wait::No;
            self.level = 0.0;
            self.keep_place();
            self.asks.extend([Ask::Pause, Ask::Save]);
            self.says.push(Say::Paused);
        }
    }

    fn seek(&mut self, at: f32) {
        if self.deck.now().is_none() {
            return;
        }
        let far = if self.secs > 0.0 { self.secs } else { f32::MAX };
        self.at = at.clamp(0.0, far);
        if self.end == End::Not {
            self.turn += 1;
            self.asks.push(Ask::Seek {
                turn: self.turn,
                at: self.at,
            });
        } else {
            self.begin(Some(self.at));
        }
    }

    fn star(&mut self, on: bool) {
        let Some(track) = self.deck.now() else { return };
        if track.star == on {
            return;
        }
        let path = Arc::clone(&track.path);
        let on = self.shelf.star(&path);
        for track in self.deck.each().filter(|track| track.path == path) {
            track.star = on;
        }
        self.list.stale();
        self.asks.push(Ask::Save);
    }

    /// Открыли с просьбой: «включи нашиды», «найди лекцию о терпении».
    pub fn wish(&mut self, wish: &Wish) {
        self.shelf.refresh();
        self.list.stale();
        let shown = wish.shown.unwrap_or(Shown::All);
        if wish.shown.is_some() || !wish.find.is_empty() {
            self.list.open(shown, "");
        }
        let found = if wish.find.is_empty() {
            let mut list = self.shelf.list(shown, "");
            let asked = wish.shown.is_some() && !list.is_empty();
            asked.then(|| list.swap_remove(0))
        } else {
            self.shelf.best(shown, &wish.find)
        };
        match found {
            Some(track) if wish.play || !wish.find.is_empty() => {
                self.on |= wish.play;
                let around = match shown {
                    Shown::All => Shown::Only(track.section),
                    shown => shown,
                };
                let list = self.shelf.list(around, "");
                self.load(list, &track.path, None);
                if wish.find.is_empty() {
                    self.any();
                }
            }
            None if !wish.find.is_empty() => {
                self.list.open(Shown::All, &wish.find);
                self.says.push(Say::None(wish.find.clone()));
            }
            // Просили только открыть полку: что она пуста, скажет само окно.
            None if wish.shown.is_some() => {
                let said = wish.play.then(|| Say::None(shown.name().to_owned()));
                self.says.extend(said);
            }
            None if wish.play => {
                self.play();
                // Уже играло: тот, кто просил, всё равно ждёт ответа.
                if self.on && self.wait == Wait::No {
                    self.tell();
                }
            }
            _ => {}
        }
    }

    /// На окно бросили файлы или хозяин их выбрал: первый сразу играет.
    pub fn take_files(&mut self, files: Vec<PathBuf>) {
        let added = self.shelf.add(files);
        let Some(first) = added.first().cloned() else {
            return;
        };
        self.list.stale();
        let tracks = |shelf: &Shelf| {
            let known = added.iter().filter_map(|path| shelf.get(path));
            known.cloned().collect::<Vec<_>>()
        };
        let list = tracks(&self.shelf);
        self.on = true;
        self.load(list, &first, None);
    }

    /// Звук рассказал, где он. Звать и тогда, когда окна не видно: записи кончаются и без него.
    pub fn tick(&mut self, now: f64, heard: &Heard) {
        let passed = ((now - self.clock) as f32).clamp(0.0, 2.0);
        self.clock = now;
        if heard.turn == self.turn && self.end == End::Not {
            self.at = heard.at;
            self.level = if self.on { heard.level } else { 0.0 };
            if heard.secs > 0.0 && (heard.secs - self.secs).abs() > 0.05 {
                self.secs = heard.secs;
                self.learn_length();
            }
            if heard.going && std::mem::take(&mut self.wait) != Wait::No {
                self.tell();
            }
            self.end = match heard.end {
                // Кончилась, не издав ни звука: такой файл всё равно что не открылся.
                End::Done if self.wait != Wait::No => End::Broken,
                end => end,
            };
            self.ended();
        }
        if self.on {
            let was = self.sleep.hush();
            if self.sleep.pass(passed) {
                self.pause();
            }
            let hush = self.sleep.hush();
            if (hush - was).abs() > 0.001 {
                self.asks.push(Ask::Volume(self.volume * hush));
            }
        }
    }

    /// Запись кончилась сама или не заиграла.
    fn ended(&mut self) {
        let why = match self.end {
            End::Not => return,
            End::Done => return self.over(),
            End::Broken if self.wait == Wait::Any && self.deck.step(1) => {
                self.begin(None);
                return self.any();
            }
            End::Broken => Mute::File,
            End::Mute => Mute::Speakers,
        };
        self.on = false;
        if std::mem::take(&mut self.wait) != Wait::No {
            self.says.push(Say::Mute(why));
        }
        self.says.push(Say::Paused);
    }

    /// Через сколько секунд снова позвать [`Player::tick`], даже если ничего не случилось.
    pub fn next_tick(&self) -> Option<f64> {
        match self.sleep {
            Sleep::After(left) if self.on && left > 7.0 => Some(1.0),
            Sleep::After(_) if self.on => Some(0.05),
            _ => None,
        }
    }

    /// Запись доиграла.
    fn over(&mut self) {
        self.at = 0.0;
        self.keep_place();
        let sleeps = self.sleep == Sleep::AtEnd;
        if sleeps {
            self.sleep = Sleep::Off;
        }
        if !sleeps && self.deck.step(1) {
            self.begin(None);
            self.any();
            return;
        }
        self.on = false;
        self.at = self.secs;
        self.says.push(Say::Ended);
    }

    /// Длина стала известна: она нужна и в списке.
    fn learn_length(&mut self) {
        let Some(path) = self.deck.now().map(|track| Arc::clone(&track.path)) else {
            return;
        };
        let tags = Tags {
            secs: self.secs,
            ..Tags::default()
        };
        self.learn(&path, &tags);
    }

    /// Файл рассказал о себе.
    pub fn learn(&mut self, path: &Path, tags: &Tags) {
        self.shelf.learn(path, tags);
        for track in self.deck.each().filter(|track| *track.path == *path) {
            track.learn(tags);
        }
        self.list.learn(path, tags);
    }

    /// Измерена громкость файла, целиком или пока только начало.
    pub fn measured(&mut self, path: Arc<Path>, loud: Vec<u8>) {
        let version = self.waves.get(&path).map_or(1, |wave| wave.version + 1);
        let loud = Rc::from(loud);
        self.waves.insert(path, Wave { loud, version });
    }

    /// Громкость записи; пока её не измерили, ровный тихий узор.
    fn wave(&self, path: &Path) -> (Rc<[u8]>, u32) {
        self.waves.get(path).map_or_else(
            || (Rc::from([QUIET; LOUD].as_slice()), 0),
            |wave| (Rc::clone(&wave.loud), wave.version),
        )
    }

    /// Маленький узор записи.
    fn small(&mut self, path: &Arc<Path>, side: f32) -> Rc<Face> {
        const KEPT: usize = 400;
        let (loud, version) = self.wave(path);
        if let Some((known, face)) = self.small.get(path)
            && *known == version
        {
            return Rc::clone(face);
        }
        if self.small.len() >= KEPT {
            self.small.clear();
        }
        let face = Rc::new(Face::small(side, &loud));
        self.small
            .insert(Arc::clone(path), (version, Rc::clone(&face)));
        face
    }

    /// Какая часть записи прошла.
    fn part(&self) -> f32 {
        if self.secs > 0.0 {
            (self.at / self.secs).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Раздел, из которого сейчас играет.
    pub fn section(&self) -> Option<Section> {
        self.deck.now().map(|track| track.section)
    }
}

/// Время записи так, как его читают: «3:07», «1:02:33».
pub fn clock(secs: f32) -> String {
    let all = secs.max(0.0) as u32;
    let (hours, minutes, secs) = (all / 3_600, all / 60 % 60, all % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes}:{secs:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_player_finds_what_was_put_into_the_folders_it_names() {
        let home = std::env::temp_dir().join(format!("alfred-player-new-{}", std::process::id()));
        let mut player = Player::new(&home, Saved::default(), Look::default());
        assert!(!player.fill());
        // Папку плеер завёл сам: он зовёт хозяина класть записи туда.
        std::fs::write(home.join("Коран").join("а.mp3"), b"").unwrap();
        player.take_asks();
        assert!(player.fill());
        assert_eq!(&*player.deck.now().unwrap().title, "а");
        let asks = player.take_asks();
        assert!(!asks.contains(&Ask::Play), "сама она не играет: {asks:?}");
        assert!(!player.fill());
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn a_record_plays_only_when_it_is_heard_and_a_broken_one_is_passed_by() {
        let home = std::env::temp_dir().join(format!("alfred-player-{}", std::process::id()));
        std::fs::create_dir_all(home.join("Нашиды")).unwrap();
        for name in ["а.mp3", "б.mp3"] {
            std::fs::write(home.join("Нашиды").join(name), b"").unwrap();
        }
        let mut player = Player::new(&home, Saved::default(), Look::default());
        let hear = |player: &mut Player, end: End| {
            let heard = Heard {
                turn: player.turn,
                going: end == End::Not,
                end,
                ..Heard::default()
            };
            player.tick(0.0, &heard);
            player.take_says()
        };
        let any = Wish {
            shown: Some(Shown::Only(Section::Nasheeds)),
            play: true,
            ..Wish::default()
        };
        // Любой нашид: первый не открылся, играет второй.
        player.wish(&any);
        assert_eq!(player.take_says(), []);
        assert_eq!(hear(&mut player, End::Broken), []);
        let said = hear(&mut player, End::Not);
        assert!(matches!(&said[..], [Say::Playing { title, .. }] if title == "б"));
        // Именно этот: молча включить другой нельзя.
        player.wish(&Wish {
            find: "а".to_owned(),
            ..any.clone()
        });
        let said = hear(&mut player, End::Broken);
        assert_eq!(said, [Say::Mute(Mute::File), Say::Paused]);
        // Кончилась без единого звука: тоже не заиграла.
        player.wish(&any);
        assert_eq!(hear(&mut player, End::Done), []);
        let said = hear(&mut player, End::Done);
        assert_eq!(said, [Say::Mute(Mute::File), Say::Paused]);
        std::fs::remove_dir_all(home).unwrap();
    }
}
