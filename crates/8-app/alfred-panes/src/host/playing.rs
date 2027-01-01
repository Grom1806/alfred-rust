//! Плеер в деле: его просьбы уходят звуку, полке и Windows, а новости возвращаются к нему.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use crate::body::{Body, Manner};
use crate::deed::{Deeds, Outcome};
use crate::kit::{Rect, Ui};
use crate::line::{Open, Order, Say};
use crate::look::{Look, Palette};
use crate::player::{Ask, Player};
use crate::store::Store;
use crate::sys::{self, Bell, Meter, Session, Sound, Window};

/// Столько секунд ждёт запись на диск: пока ведут ползунок, она была бы на каждый кадр.
const LATER: f64 = 1.5;
/// Как часто запоминать место, пока запись играет: свет может и погаснуть.
const PLACE: f64 = 15.0;
/// Как часто говорить Windows, где мы в записи.
const TOLD: f64 = 5.0;

/// Плеер вместе со звуком.
pub(super) struct Playing {
    player: Player,
    sound: Sound,
    meter: Meter,
    /// Клавиши наушников; без них плеер работает.
    session: Option<Session>,
    window: isize,
    bell: Bell,
    /// Открыто окно выбора файлов.
    picked: Option<Receiver<Vec<PathBuf>>>,
    /// Когда записать на диск.
    save: Option<f64>,
    /// Когда записывали в последний раз.
    saved: f64,
    told: Told,
}

/// Что Windows уже знает о записи.
#[derive(Default, PartialEq)]
struct Told {
    title: String,
    author: String,
    on: Option<bool>,
    secs: f32,
    /// Когда и какое место названо.
    when: f64,
    at: f32,
}

impl Playing {
    /// Как плеер держится на экране.
    pub(super) const MANNER: Manner = Manner {
        size: Player::SIZE,
        least: Player::LEAST,
        quiet: false,
        private: false,
    };

    pub(super) fn new(player: Player, bell: &Bell, window: &Window, store: &Store) -> Self {
        let session = Session::new(window, bell);
        if let Err(why) = &session {
            eprintln!("Плеер: {why}");
        }
        Self {
            player,
            sound: Sound::start(bell),
            meter: Meter::start(bell, store.waves()),
            session: session.ok(),
            window: window.id(),
            bell: bell.clone(),
            picked: None,
            save: None,
            saved: 0.0,
            told: Told::default(),
        }
    }

    /// Разобрать новости и выполнить просьбы.
    fn news(&mut self, now: f64, store: &Store) -> bool {
        let mut fresh = false;
        let pressed: Vec<_> = self.session.iter().flat_map(Session::take).collect();
        for what in pressed {
            self.player.act(what);
            fresh = true;
        }
        match self.picked.as_ref().map(Receiver::try_recv) {
            Some(Ok(files)) => {
                self.picked = None;
                self.player.take_files(files);
                fresh = true;
            }
            Some(Err(TryRecvError::Disconnected)) => self.picked = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        for made in self.meter.take() {
            if let Some(tags) = &made.tags {
                self.player.learn(&made.path, tags);
            }
            if let Some(loud) = made.loud {
                self.player.measured(made.path, loud);
            }
            fresh = true;
        }
        let was = self.player.is_on();
        self.player.tick(now, &self.sound.heard());
        for ask in self.player.take_asks() {
            fresh |= self.ask(ask, now);
        }
        self.remember(now, store);
        self.tell(now);
        fresh || was != self.player.is_on()
    }

    fn ask(&mut self, ask: Ask, now: f64) -> bool {
        match ask {
            Ask::Measure(path) => self.meter.measure(path),
            Ask::Pick if self.picked.is_none() => {
                self.picked = Some(sys::pick(self.window, &self.bell));
            }
            Ask::Pick => {}
            Ask::Save => self.save = Some(self.save.unwrap_or(now + LATER)),
            Ask::Load { .. } => {
                self.sound.tell(ask);
                return true;
            }
            _ => self.sound.tell(ask),
        }
        false
    }

    fn remember(&mut self, now: f64, store: &Store) {
        let due = self.save.is_some_and(|at| at <= now);
        if due || (self.player.is_on() && now - self.saved > PLACE) {
            self.write(now, store);
        }
    }

    fn write(&mut self, now: f64, store: &Store) {
        self.save = None;
        self.saved = now;
        if let Err(why) = store.write("player", &self.player.saved()) {
            eprintln!("Плеер: не запомнил, где остановился: {why}");
        }
    }

    /// Рассказать Windows, что играет: по этому работают клавиши наушников и слова «пауза», «дальше».
    fn tell(&mut self, now: f64) {
        let (Some(session), Some((track, at, secs))) = (&self.session, self.player.now()) else {
            return;
        };
        let on = self.player.is_on();
        if *self.told.title != *track.title || *self.told.author != *track.author {
            session.name(&track.title, &track.author);
            self.told.title = track.title.to_string();
            self.told.author = track.author.to_string();
        }
        let expected = self.told.at
            + if on {
                (now - self.told.when) as f32
            } else {
                0.0
            };
        let moved = (expected - at).abs() > 1.5 || (self.told.secs - secs).abs() > 0.1;
        if self.told.on != Some(on) {
            session.status(on);
        }
        if self.told.on != Some(on) || moved || (on && now - self.told.when > TOLD) {
            session.place(at, secs);
            (self.told.on, self.told.secs) = (Some(on), secs);
            (self.told.when, self.told.at) = (now, at);
        }
    }
}

impl Body for Playing {
    fn manner(&self) -> Manner {
        Self::MANNER
    }

    fn name(&self) -> &'static str {
        "Плеер"
    }

    /// На панели задач видно, что играет, как у любого плеера.
    fn title(&self) -> String {
        match self.player.now() {
            Some((track, ..)) => format!("{} · Плеер", track.title),
            None => "Плеер".to_owned(),
        }
    }

    fn paint(&self) -> Palette {
        self.player.paint().clone()
    }

    fn sign(&self, ui: &mut Ui<'_>, at: [f32; 2]) {
        self.player.sign(ui, at);
    }

    fn draw(&mut self, ui: &mut Ui<'_>, body: Rect) {
        self.player.draw(ui, body);
    }

    fn take(&mut self, order: Order) {
        match order {
            Order::Open(Open::Player(wish)) => self.player.wish(&wish),
            Order::Player(what) => self.player.told(what),
            _ => {}
        }
    }

    fn does(&mut self, deeds: &Deeds, _now: f64) -> Outcome {
        self.player.does(deeds)
    }

    fn says(&mut self) -> Vec<Say> {
        let mut says = self.player.take_says();
        says.extend(self.player.listed());
        says
    }

    fn look(&self) -> Option<&Look> {
        Some(self.player.look())
    }

    fn wear(&mut self, look: Look) {
        self.player.wear(look);
    }

    fn flip_look(&mut self) {
        self.player.flip_panel();
    }

    fn dropped(&mut self, files: Vec<PathBuf>) {
        self.player.take_files(files);
    }

    fn turn(&mut self, now: f64, store: &Store) -> bool {
        self.news(now, store)
    }

    fn entered(&mut self) -> bool {
        self.player.fill()
    }

    fn next_turn(&self, now: f64) -> Option<f64> {
        let own = self.player.next_tick().map(|secs| now + secs);
        let told = self.player.is_on().then_some(now + TOLD);
        [own, told, self.save]
            .into_iter()
            .flatten()
            .min_by(f64::total_cmp)
    }

    fn leave(&mut self, now: f64, store: &Store) {
        self.player.act(crate::player::Do::Pause);
        for ask in self.player.take_asks() {
            self.sound.tell(ask);
        }
        self.write(now, store);
    }
}
