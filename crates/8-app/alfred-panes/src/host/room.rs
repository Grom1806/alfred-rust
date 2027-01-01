//! Комната: какие окна открыты, чего просит Альфред и кому пора рисовать.

use std::collections::HashMap;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use super::Options;
use super::flying::Sky;
use super::pane::Pane;
use super::playing::Playing;
use super::ringing::Rings;
use super::trial::{Deed, Trial};
use crate::body::Body;
use crate::code::Code;
use crate::frame::Asked;
use crate::line::{self, Kind, Open, Order, Say, Which};
use crate::look::Look;
use crate::mine::Mine;
use crate::own::Own;
use crate::player::Player;
use crate::ring::Ring;
use crate::spot::Place;
use crate::store::Store;
use crate::sys::{self, Bell, Event, Gpu, Result, Scribe, Turn, Window};

/// Видеокарта, отказавшая чаще, чем раз в столько секунд, больше не вернётся.
const AGAIN: f64 = 10.0;

/// До чего можно спать.
#[derive(Default)]
pub(super) struct Rest {
    /// Последнее окно закрыто, или Альфред ушёл.
    pub(super) over: bool,
    /// Не дольше этого.
    pub(super) limit: Option<Duration>,
    /// Чьи кадры ждём.
    pub(super) turns: Vec<Turn>,
}

/// Открытое окно и то, что в нём живёт.
pub(super) struct Shown {
    kind: Kind,
    /// Под этим именем окно помнит своё место и вид.
    key: String,
    pub(super) pane: Pane,
    pub(super) body: Box<dyn Body>,
    /// Название на панели задач.
    title: String,
    pub(super) rings: Rings,
}

impl Shown {
    /// Как это окно называется в ответах.
    pub(super) fn which(&self) -> Which {
        self.kind.named(self.body.name())
    }

    /// В содержимом что-то сменилось: название, размер и кадр должны успеть за ним.
    pub(super) fn freshen(&mut self) {
        self.pane.refit(self.body.manner());
        self.pane.stale();
        let title = self.body.title();
        if self.title != title {
            self.pane.window.name(&title);
            self.title = title;
        }
    }

    /// Окно на экране. Что оно о себе говорит, идёт раньше: «открыто» кончает просьбу.
    fn told(&mut self) {
        self.speak();
        tell(&Say::Opened(self.which()));
    }
}

/// Имя, под которым запоминаются место и вид: у плеера одно, у каждого своего окна своё. «Покупки» и
/// «покупки» это одно окно: пишет их ИИ, и каждый раз по-своему.
pub(super) fn key_of(kind: Kind, name: &str) -> String {
    let kind = match kind {
        Kind::Player => "player",
        Kind::Code => "code",
        Kind::Mine => "mine",
        Kind::Own => "own",
        Kind::Ring => "ring",
    };
    if name.is_empty() {
        kind.to_owned()
    } else {
        format!("{kind}:{}", name.trim().to_lowercase())
    }
}

/// Комната окон.
pub(super) struct Room {
    store: Store,
    home: PathBuf,
    bell: Bell,
    lines: Receiver<Option<String>>,
    gpu: Gpu,
    scribe: Scribe,
    pub(super) shown: Vec<Shown>,
    /// Окна, ждущие кадра, в том порядке, в каком отданы их сигналы.
    waiting: Vec<isize>,
    /// Окно, в котором сейчас хозяин, и какое из них названо Альфреду.
    front: Option<isize>,
    named: Option<Which>,
    looks: HashMap<String, Look>,
    places: HashMap<String, [i32; 4]>,
    sky: Sky,
    trial: Option<Trial>,
    start: Instant,
    /// Когда видеокарта отказала в последний раз.
    failed: f64,
    /// Ввод закрыт: Альфреда нет, или окна ему больше не нужны. Раньше комната не уходит, даже
    /// пустая: сколько ей ещё ждать следующей просьбы, решает он.
    alone: bool,
    over: bool,
}

impl Room {
    pub(super) fn new(
        options: Options,
        bell: Bell,
        lines: Receiver<Option<String>>,
    ) -> Result<Self> {
        let store = Store::new(&options.data);
        Ok(Self {
            looks: store.read("look"),
            places: store.read("places"),
            store,
            home: options.home,
            bell,
            lines,
            gpu: Gpu::open()?,
            scribe: Scribe::new()?,
            shown: Vec::new(),
            waiting: Vec::new(),
            front: None,
            named: None,
            sky: Sky::new(&options.data),
            trial: options.shots.map(Trial::new),
            start: Instant::now(),
            failed: f64::NEG_INFINITY,
            alone: false,
            over: false,
        })
    }

    pub(super) fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    /// Освободился кадр окна, которое ждало `n`-м.
    pub(super) fn ready(&mut self, n: usize) {
        let id = self.waiting.get(n).copied();
        for shown in &mut self.shown {
            if Some(shown.pane.window.id()) == id {
                shown.pane.ready();
            }
        }
        self.sky.ready(id);
    }

    /// Разобрать всё, что случилось, и нарисовать, кому пора.
    pub(super) fn turn(&mut self, inside: fn()) -> Rest {
        let now = self.now();
        for (id, event) in sys::events() {
            self.event(id, &event, now);
        }
        while let Ok(line) = self.lines.try_recv() {
            match line {
                Some(line) => self.line(&line, inside),
                None => self.alone = true,
            }
        }
        for shown in &mut self.shown {
            if shown.body.turn(now, &self.store) {
                shown.freshen();
            }
        }
        self.keep_looks();
        if let Err(why) = self.draw(now) {
            tell(&Say::Bad(why.to_string()));
            self.over = true;
        }
        let is_flying = !self.sky.is_empty();
        self.sky.draw(&self.gpu, now);
        if is_flying {
            self.relax();
        }
        self.shown.iter_mut().for_each(Shown::speak);
        while let Some(at) = self.shown.iter().position(|s| s.body.is_done()) {
            self.close(at);
        }
        self.tell_front();
        // Открытые окна без Альфреда не остаются, а закрытому точки дают долететь.
        self.over |= self.alone && (!self.shown.is_empty() || self.sky.is_empty());
        self.rest()
    }

    fn rest(&mut self) -> Rest {
        let now = self.now();
        let mut until: Option<f64> = None;
        let mut turns = Vec::new();
        self.waiting.clear();
        for shown in &self.shown {
            let ticks = shown.body.next_turn(now);
            let latest = shown.pane.latest(now);
            for at in [shown.pane.wakes(), latest, ticks].into_iter().flatten() {
                if at > now || shown.pane.turn().is_none() {
                    until = Some(until.map_or(at, |was| was.min(at)));
                } else if let Some(turn) = shown.pane.turn() {
                    turns.push(turn);
                    self.waiting.push(shown.pane.window.id());
                }
            }
        }
        for (id, turn, at) in self.sky.waits(now) {
            until = Some(until.map_or(at, |was| was.min(at)));
            if let Some(turn) = turn {
                turns.push(turn);
                self.waiting.push(id);
            }
        }
        Rest {
            over: self.over,
            limit: until.map(|at| Duration::from_secs_f64((at - now).max(0.0))),
            turns,
        }
    }

    /// Мышь, клавиши и просьбы самой Windows.
    fn event(&mut self, id: isize, event: &Event, now: f64) {
        let Some(at) = self.shown.iter().position(|s| s.pane.window.id() == id) else {
            return;
        };
        let Some(shown) = self.shown.get_mut(at) else {
            return;
        };
        match event {
            Event::Dropped(files) => shown.body.dropped(files.clone()),
            // Пока окно было свёрнуто, в нём могли дописать: размер догоняет, когда его подняли.
            Event::Resized => shown.pane.refit(shown.body.manner()),
            Event::Listen(true) => {
                self.front = Some(id);
                if shown.body.entered() {
                    shown.freshen();
                }
            }
            Event::Listen(false) if self.front == Some(id) => self.front = None,
            Event::Press(_) => shown.pressed(),
            _ => {}
        }
        let asked = shown.pane.event(event, now);
        self.asked(at, asked);
    }

    /// Сказать, в каком окне теперь хозяин, если это сменилось. О личном молчим.
    fn tell_front(&mut self) {
        let is_open = |shown: &&Shown| Some(shown.pane.window.id()) == self.front;
        let front = self.shown.iter().find(is_open);
        let which = front.filter(|s| !s.kind.is_private()).map(Shown::which);
        if self.named != which {
            tell(&Say::Front(which.clone()));
            self.named = which;
        }
    }

    /// Чего хозяин хочет от самого окна.
    fn asked(&mut self, at: usize, asked: Option<Asked>) {
        let Some(shown) = self.shown.get_mut(at) else {
            return;
        };
        match asked {
            None => {}
            Some(Asked::Look) => {
                shown.body.flip_look();
                shown.pane.stale();
            }
            Some(Asked::Low) => shown.pane.window.minimize(),
            Some(Asked::Wide) => shown.pane.window.widen(),
            Some(Asked::Close) => {
                shown.body.dismissed();
                self.close(at);
            }
        }
    }

    /// Вид сменили руками в карточке: запомнить и его.
    fn keep_looks(&mut self) {
        let mut fresh = false;
        for shown in &self.shown {
            let Some(look) = shown.body.look() else {
                continue;
            };
            if self.looks.get(&shown.key) != Some(look) {
                self.looks.insert(shown.key.clone(), look.clone());
                fresh = true;
            }
        }
        if fresh {
            self.keep("look", &self.looks);
        }
    }

    fn close(&mut self, at: usize) {
        let now = self.now();
        let mut shown = self.shown.remove(at);
        let window = &shown.pane.window;
        // Тихое окно всякий раз встаёт туда, где сейчас работают.
        if !shown.body.manner().quiet && !window.is_wide() && !window.is_low() {
            self.places.insert(shown.key.clone(), window.place());
            self.keep("places", &self.places);
        }
        shown.body.leave(now, &self.store);
        shown.speak();
        shown.left();
        tell(&Say::Closed(shown.which()));
        // Альфред уходит: лететь уже некогда.
        if !self.over {
            let (gpu, scribe, page) = (&self.gpu, &mut self.scribe, &*shown.body);
            shown.pane.leave(gpu, scribe, page, &mut self.sky, now);
        }
        self.relax();
    }

    /// Окон больше нет: видеокарте незачем держать их запас, пока комната ждёт следующей просьбы.
    fn relax(&self) {
        if self.shown.is_empty() && self.sky.is_empty() {
            self.gpu.relax();
        }
    }

    /// Закрыть всё, что открыто.
    pub(super) fn leave(&mut self) {
        self.over = true;
        while !self.shown.is_empty() {
            self.close(0);
        }
    }

    /// Не записалось: окна работают и без этого, а в журнал Альфреда уходит причина.
    fn keep<T: serde::Serialize>(&self, name: &str, value: &T) {
        if let Err(why) = self.store.write(name, value) {
            eprintln!("Окна: {name} не записалось: {why}");
        }
    }

    /// Строка от Альфреда.
    fn line(&mut self, line: &str, inside: fn()) {
        if line.trim().is_empty() {
            return;
        }
        let now = self.now();
        if let Some(deed) = self.trial.as_ref().and_then(|trial| trial.line(line)) {
            self.try_out(deed, now);
            return;
        }
        match line::read(line) {
            Ok(order) => {
                if let Err(why) = self.order(order, inside) {
                    tell(&Say::Bad(why.to_string()));
                }
            }
            Err(why) => tell(&Say::Bad(why.to_string())),
        }
    }

    fn order(&mut self, order: Order, inside: fn()) -> Result<()> {
        match order {
            Order::Open(open) => self.open(open, inside)?,
            Order::Player(_) => self.pass(Kind::Player, order),
            Order::Mine(_) => self.pass(Kind::Mine, order),
            Order::Look(kind, name, look) => {
                let key = key_of(kind, &name);
                let was = self.looks.get(&key).cloned().unwrap_or_default();
                let look = look.map_or_else(Look::default, |news| was.with(&news));
                if let Some(shown) = self.shown.iter_mut().find(|shown| shown.key == key) {
                    shown.body.wear(look.clone());
                    shown.pane.sign(&*shown.body, &mut self.scribe);
                    shown.pane.stale();
                }
                self.looks.insert(key, look);
                self.keep("look", &self.looks);
                tell(&Say::Dressed(kind.named(&name)));
            }
            Order::Do(kind, name, deeds) => self.deeds(kind, &name, deeds),
            Order::Close(kind, name) => {
                match kind {
                    Some(Kind::Ring) => self.hush(),
                    // «Закрой все окна» это и ответ звонку.
                    None => self.shown.iter_mut().for_each(|s| s.body.dismissed()),
                    Some(_) => {}
                }
                let key = kind.map(|kind| key_of(kind, &name));
                while let Some(at) = self.shown.iter().position(|s| {
                    kind.is_none_or(|kind| s.kind == kind)
                        && (name.is_empty() || key.as_ref() == Some(&s.key))
                }) {
                    self.close(at);
                }
            }
        }
        Ok(())
    }

    /// Отдать просьбу окну этого рода. Нет его: так и сказать.
    fn pass(&mut self, kind: Kind, order: Order) {
        match self.find(&key_of(kind, "")) {
            Some(shown) => {
                shown.body.take(order);
                shown.freshen();
            }
            None => tell(&Say::Closed(kind.named(""))),
        }
    }

    /// Где на экране стоят открытые окна. Развёрнутое занимает весь экран, рядом с ним не встать.
    fn taken(&self) -> Vec<Place> {
        let windows = self.shown.iter().map(|shown| &shown.pane.window);
        let stand = windows.filter(|window| !window.is_low() && !window.is_wide());
        stand.map(Window::place).collect()
    }

    pub(super) fn find(&mut self, key: &str) -> Option<&mut Shown> {
        self.shown.iter_mut().find(|shown| shown.key == key)
    }

    fn open(&mut self, mut open: Open, inside: fn()) -> Result<()> {
        if let Open::Own(plan) = &mut open
            && plan.is_lost()
        {
            // Пустое окно вместо того, о чём просили, хуже честного отказа.
            plan.skipped().iter().for_each(tell);
            tell(&Say::Bad(
                "в описании окна нет ни одной понятной части".to_owned(),
            ));
            return Ok(());
        }
        if let Open::Ring(card) = &open
            && card.here
            && self.rise(card.missed)
        {
            return Ok(());
        }
        let kind = open.kind();
        let key = key_of(kind, open.name());
        if let Some(shown) = self.shown.iter_mut().find(|shown| shown.key == key) {
            shown.body.take(Order::Open(open));
            // Свёрнутому окну размер не сменить, поэтому сначала оно поднимается.
            shown.pane.window.lift();
            shown.freshen();
            // Знак своего окна говорит, что в нём главное, а описание могло смениться.
            shown.pane.sign(&*shown.body, &mut self.scribe);
            shown.told();
            return Ok(());
        }
        let look = self.looks.get(&key).cloned().unwrap_or_default();
        let place = self.places.get(&key).copied();
        let taken = self.taken();
        let pane = |room: &Self, body: &dyn Body| {
            Pane::new(&room.gpu, &body.title(), body.manner(), place, inside)
        };
        let (pane, body): (Pane, Box<dyn Body>) = match open {
            Open::Player(wish) => {
                let mut player = Player::new(&self.home, self.store.read("player"), look);
                player.wish(&wish);
                // Клавиши наушников держатся за окно, поэтому оно открывается раньше звука.
                let pane = Pane::new(&self.gpu, "Плеер", Playing::MANNER, place, inside)?;
                let body = Playing::new(player, &self.bell, &pane.window, &self.store);
                (pane, Box::new(body))
            }
            Open::Code(card) => {
                let mut body = Code::new(card);
                body.wear(look);
                (pane(self, &body)?, Box::new(body))
            }
            Open::Ring(card) => {
                let mut body = Ring::new(card);
                body.wear(look);
                (pane(self, &body)?, Box::new(body))
            }
            Open::Mine(known) => {
                let mut body = Mine::new(known);
                body.wear(look);
                (pane(self, &body)?, Box::new(body))
            }
            Open::Own(plan) => {
                let body = Own::new(plan, look, &self.store, sys::offset);
                let pane = pane(self, &body)?;
                if !body.is_led() {
                    // Место помнится с прошлого раза, а размер теперь по содержимому.
                    pane.window.fit(body.manner().size);
                }
                (pane, Box::new(body))
            }
        };
        pane.window.step_aside(&taken);
        pane.sign(&*body, &mut self.scribe);
        let mut shown = Shown {
            kind,
            key,
            title: String::new(),
            rings: Rings::default(),
            pane,
            body,
        };
        shown.told();
        self.shown.push(shown);
        Ok(())
    }

    /// Нарисовать всех, кому пора и чей кадр экран готов взять.
    fn draw(&mut self, now: f64) -> Result<()> {
        let mut asked = Vec::new();
        for (at, shown) in self.shown.iter_mut().enumerate() {
            if !shown.pane.wants(now) || !shown.pane.may() {
                continue;
            }
            let drawn = shown.pane.paint(
                &self.gpu,
                &mut self.scribe,
                &mut *shown.body,
                &self.sky,
                now,
            );
            match drawn {
                Ok(what) => {
                    shown.drawn();
                    asked.push((at, what));
                }
                Err(why) => {
                    if now - self.failed < AGAIN {
                        return Err(why);
                    }
                    // Драйвер обновился или видеокарта сбросилась: открываем её заново.
                    self.failed = now;
                    return self.renew();
                }
            }
        }
        // Закрывать с конца: номера остальных окон тогда не съезжают.
        for (at, what) in asked.into_iter().rev() {
            self.asked(at, what);
        }
        Ok(())
    }

    /// Открыть видеокарту заново и вернуть на неё все окна.
    fn renew(&mut self) -> Result<()> {
        self.gpu = Gpu::open()?;
        self.sky.clear();
        for shown in std::mem::take(&mut self.shown) {
            let pane = shown.pane.renew(&self.gpu)?;
            self.shown.push(Shown { pane, ..shown });
        }
        Ok(())
    }

    /// Проба: рука и снимок по строке.
    fn try_out(&mut self, deed: Deed, now: f64) {
        let at = self.shown.len().saturating_sub(1);
        match deed {
            Deed::Fly(name) => self.sky.shoot(name),
            Deed::Hand(events) => {
                let id = self.shown.get(at).map(|shown| shown.pane.window.id());
                for event in events {
                    self.event(id.unwrap_or_default(), &event, now);
                }
            }
            Deed::Size(size) => {
                if let Some(shown) = self.shown.get(at) {
                    shown.pane.window.set_size(size);
                }
            }
            Deed::Clip(text) => {
                let window = self.shown.get(at).map(|shown| &shown.pane.window);
                let done = window.map(|window| crate::sys::write_clip(window, &text, true));
                if let Some(Err(why)) = done {
                    eprintln!("Окна: скопировать не вышло: {why}");
                }
            }
            Deed::Shot(path) => {
                let Some(shown) = self.shown.get_mut(at) else {
                    return;
                };
                match shown.pane.read(&self.gpu, &mut self.scribe) {
                    Ok((size, pixels)) => Trial::save(&path, size, &pixels),
                    Err(why) => eprintln!("Окна: снимок не вышел: {why}"),
                }
            }
        }
    }
}

/// Сказать Альфреду. Он мог уже уйти, тогда слышать некому.
pub(super) fn tell(say: &Say) {
    if let Ok(line) = serde_json::to_string(say) {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{line}").and_then(|()| out.flush());
    }
}
