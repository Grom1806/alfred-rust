//! Свои окна и плеер Альфреда на столе: на экране их нет, а отвечают они как настоящие.
//!
//! Своё окно здесь то же самое, что и на ПК, только его никто не рисует: описание и дела в нём
//! разбирает оно само. Чего не поняло бы настоящее окно, не поймёт и это.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use alfred_domain::{Pane, PaneOp, PlayerOp};
use alfred_panes::body::Body as _;
use alfred_panes::deed::{Deed, Deeds, Did, Outcome};
use alfred_panes::line::{Open, Order, Say, read};
use alfred_panes::look::Look;
use alfred_panes::own::{Own as Window, Plan};
use alfred_panes::store::Store;
use alfred_pocket::Part;
use alfred_turn::{
    Built, InWindow, OpenWindow, OwnName, OwnPlayer, OwnWindows, Played, Shown, Unclear,
};
use serde_json::{Map, Value, json};

use super::stage::Stage;

/// Сколько секунд окно сцены уже на экране: по часам в нём видно, не начал ли их кто-нибудь заново.
const STOOD: f64 = 137.0;

struct Own {
    name: Box<str>,
    window: Window,
    /// Когда оно появилось: по этим секундам идут его часы.
    since: Instant,
    /// Что в нём, его же словами, и когда оно это сказало.
    blocks: Value,
    said: Instant,
    /// Таким его видел мозг.
    seen: Option<Value>,
    is_open: bool,
    /// Мозгу уже говорили, что часть описания не понята.
    was_short: bool,
}

/// Кого открыли последним, тот «это окно».
#[derive(Clone, PartialEq, Eq)]
enum Which {
    Player,
    Mine,
    Own(Box<str>),
}

#[derive(Default)]
struct State {
    all: Vec<Own>,
    /// На экране, открытое последним в конце.
    open: Vec<Which>,
    /// Хозяин сейчас в этом окне.
    front: Option<Which>,
    /// Что видно в плеере.
    player: Value,
}

/// Окна Альфреда на столе.
pub(super) struct DeskPanes {
    state: Mutex<State>,
    stage: Stage,
}

fn is_same(one: &str, other: &str) -> bool {
    one.trim().to_lowercase() == other.trim().to_lowercase()
}

/// Окно одной строкой: её же мозг видит и на ПК.
#[cfg(feature = "voice")]
fn brief(said: &Value, passed: Duration) -> Box<str> {
    crate::speech::panes::told(said, passed)
        .unwrap_or_default()
        .into()
}

/// В сборке без голоса строки окон нет: мозг видит то, что окно сказало о себе само.
#[cfg(not(feature = "voice"))]
fn brief(said: &Value, _passed: Duration) -> Box<str> {
    said.to_string().into()
}

impl Own {
    fn new(plan: Plan) -> Self {
        let now = Instant::now();
        // Такой папки нет: стол не помнит ни своих прошлых окон, ни окон хозяина.
        let nothing = Store::new(&std::env::temp_dir().join("alfred-desk-remembers-nothing"));
        Self {
            name: plan.name.as_str().into(),
            window: Window::new(plan, Look::default(), &nothing, || 0.0),
            since: now,
            blocks: Value::Null,
            said: now,
            seen: None,
            is_open: false,
            was_short: false,
        }
    }

    /// Выслушать окно и вернуть фразы его кнопок.
    fn listen(&mut self) -> Vec<Box<str>> {
        let mut asks = Vec::new();
        for say in self.window.says() {
            match say {
                Say::Inside { blocks, .. } => (self.blocks, self.said) = (blocks, Instant::now()),
                Say::Ask(phrase) => asks.push(phrase.into()),
                _ => {}
            }
        }
        asks
    }

    /// Часы окна дошли до этой секунды.
    fn tick(&mut self) {
        let now = self.since.elapsed().as_secs_f64();
        self.window.does(&Deeds::default(), now);
        self.listen();
    }

    /// Окно открыли не сейчас: таймер, который в нём идёт, идёт уже [`STOOD`] секунд.
    fn has_stood(&mut self) {
        let nothing = Store::new(&std::env::temp_dir().join("alfred-desk-remembers-nothing"));
        // Записывается окно с нулевой секунды, поэтому до неё на диск ничего не ложится.
        self.window.turn(-STOOD, &nothing);
        self.tick();
    }

    fn brief(&self) -> Box<str> {
        brief(&self.blocks, self.said.elapsed())
    }
}

impl State {
    fn named(&self, pane: &Pane) -> Option<Which> {
        match pane {
            Pane::Player => Some(Which::Player),
            Pane::Mine => Some(Which::Mine),
            Pane::Own(name) => {
                let own = self
                    .all
                    .iter()
                    .find(|own| is_same(&own.name, name.as_str()))?;
                Some(Which::Own(own.name.clone()))
            }
            Pane::Last => self.open.iter().rfind(|w| **w != Which::Mine).cloned(),
        }
    }

    fn put(&mut self, which: Which, is_open: bool) {
        self.open.retain(|other| *other != which);
        if let Which::Own(name) = &which {
            for own in self.all.iter_mut().filter(|own| own.name == *name) {
                own.is_open = is_open;
            }
        }
        if is_open {
            self.open.push(which);
        } else {
            self.front.take_if(|front| *front == which);
        }
    }

    fn build(&mut self, plan: &str) -> Shown {
        let mut parts: Map<String, Value> = match serde_json::from_str(plan) {
            Ok(parts) => parts,
            Err(why) => return Shown::Unclear(Unclear::Form(why.column().max(1))),
        };
        let text = |value: Option<&Value>| {
            let text = value.and_then(Value::as_str).map(str::trim);
            text.filter(|text| !text.is_empty()).map(str::to_owned)
        };
        let head = || {
            let blocks = parts.get("blocks")?.as_array()?;
            blocks.iter().find_map(|block| text(block.get("head")))
        };
        let name = text(parts.get("name")).or_else(|| text(parts.get("title")));
        let name = name.or_else(head).unwrap_or_else(|| "Окно".to_owned());
        let at = self.all.iter().position(|own| is_same(&own.name, &name));
        if let Some(seen) = at.and_then(|at| self.all[at].seen.clone()) {
            parts.insert("seen".to_owned(), seen);
        }
        parts.insert("open".to_owned(), "own".into());
        parts.insert("name".to_owned(), name.into());
        let Ok(Order::Open(Open::Own(mut plan))) = read(&Value::Object(parts).to_string()) else {
            return Shown::Failed;
        };
        let is_lost = plan.is_lost();
        let skipped = match plan.skipped() {
            Some(Say::Skipped { parts, .. }) => parts.into_iter().map(Into::into).collect(),
            _ => Vec::new(),
        };
        if is_lost {
            return Shown::Unclear(Unclear::Parts(skipped));
        }
        let at = if let Some(at) = at {
            self.all[at].tick();
            self.all[at].window.take(Order::Open(Open::Own(plan)));
            at
        } else {
            self.all.push(Own::new(plan));
            self.all.len() - 1
        };
        let own = &mut self.all[at];
        own.listen();
        let is_short = !skipped.is_empty();
        let was_short = std::mem::replace(&mut own.was_short, is_short);
        let built = Built {
            name: own.name.clone(),
            is_new: !own.is_open,
            skipped,
        };
        self.put(Which::Own(built.name.clone()), true);
        // О том же второй раз не спорят, как и настоящее окно.
        if is_short && !was_short {
            Shown::Short(built)
        } else {
            Shown::Built(built)
        }
    }

    fn shut(&mut self, which: Which) -> Shown {
        if !self.open.contains(&which) {
            return Shown::WasClosed;
        }
        self.put(which, false);
        Shown::Closed
    }

    /// Нажать и поменять что-то внутри. К личному окну просьбу не поймёт и настоящее.
    fn act(&mut self, pane: &Pane, deeds: &str, stage: &Stage) -> Shown {
        let deeds: Map<String, Value> = match serde_json::from_str(deeds) {
            Ok(deeds) => deeds,
            Err(why) => return Shown::Unclear(Unclear::Form(why.column().max(1))),
        };
        let Some(which) = self.named(pane) else {
            return Shown::NotFound;
        };
        let line = match &which {
            Which::Player => json!({"do": "player", "deeds": deeds}),
            Which::Mine => json!({"do": "mine", "deeds": deeds}),
            Which::Own(name) => json!({"do": "own", "name": name, "deeds": deeds}),
        };
        let Ok(Order::Do(_, _, mut deeds)) = read(&line.to_string()) else {
            return Shown::NotFound;
        };
        let was_open = self.open.contains(&which);
        self.put(which.clone(), true);
        let bad = std::mem::take(&mut deeds.bad);
        let own = self.all.iter_mut().find(|own| match &which {
            Which::Own(name) => own.name == *name,
            _ => false,
        });
        let (mut done, asks, now) = if let Some(own) = own {
            let done = own.window.does(&deeds, own.since.elapsed().as_secs_f64());
            let asks = own.listen();
            (done, asks, own.brief())
        } else {
            // Записей на столе нет: что в плеере нашлось бы, он не знает, и в счёт такое не идёт.
            let changed = deeds.all.iter().any(|deed| !deed.is_outer());
            if changed {
                stage.cannot("нажать в плеере");
            }
            let missed = Vec::new();
            let now = brief(&self.player, Duration::ZERO);
            (Outcome { changed, missed }, Vec::new(), now)
        };
        done.missed.extend(bad);
        self.place(&which, &deeds, &mut done);
        Shown::Did(InWindow {
            name: match which {
                Which::Own(name) => Some(name),
                _ => None,
            },
            // Закрытое окно сменилось уже тем, что появилось на экране.
            changed: done.changed || !was_open && done.missed.is_empty(),
            missed: done.missed.into_iter().map(Into::into).collect(),
            asks,
            handed: false,
            now,
        })
    }

    /// Дела с самим окном: места на столе нет, помним только, в каком окне хозяин.
    fn place(&mut self, which: &Which, deeds: &Deeds, done: &mut Outcome) {
        for deed in deeds.all.iter().filter(|deed| deed.is_outer()) {
            let is_front = self.front.as_ref() == Some(which);
            let did = match deed {
                Deed::Front if is_front => Did::Same,
                Deed::Front => {
                    self.front = Some(which.clone());
                    Did::Done
                }
                Deed::Low => {
                    self.front.take_if(|front| front == which);
                    Did::Done
                }
                _ => Did::Done,
            };
            done.add(deed, did);
        }
    }

    fn play(&mut self, title: &str) -> Played {
        self.put(Which::Player, true);
        self.player = json!({"title": title, "on": !title.is_empty()});
        if title.is_empty() {
            Played::Opened
        } else {
            Played::Playing(title.into())
        }
    }
}

impl DeskPanes {
    /// `open`: окна, которые уже на экране, имя и части. В последнем из них хозяин сейчас.
    pub(super) fn new(stage: &Stage, open: &[[String; 2]]) -> Self {
        let mut room = State::default();
        for [name, blocks] in open {
            let blocks = serde_json::from_str(blocks).unwrap_or(Value::Null);
            let plan = json!({"name": name, "blocks": blocks});
            let is_whole = plan["blocks"].is_array();
            if !is_whole || !matches!(room.build(&plan.to_string()), Shown::Built(_)) {
                stage.cannot(&format!("поставить своё окно {name}"));
            }
        }
        room.all.iter_mut().for_each(Own::has_stood);
        room.front = room.open.last().cloned();
        Self {
            state: Mutex::new(room),
            stage: stage.clone(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Какими свои окна остались после просьбы, по строке на окно.
    pub(super) fn left(&self) -> Vec<String> {
        let mut state = self.lock();
        state.all.iter_mut().for_each(Own::tick);
        let told = |own: &Own| {
            let how = if own.is_open { "" } else { ", закрыто" };
            format!("«{}»{how}: {}", own.name, own.brief())
        };
        state.all.iter().map(told).collect()
    }
}

impl OwnWindows for DeskPanes {
    fn run(&self, op: &PaneOp, _within: Duration) -> Shown {
        let mut state = self.lock();
        let which = match op {
            PaneOp::Build(plan) => return state.build(plan.as_str()),
            PaneOp::Do(pane, deeds) => return state.act(pane, deeds.as_str(), &self.stage),
            PaneOp::Close(None) => {
                if state.open.is_empty() {
                    return Shown::WasClosed;
                }
                state.open.clear();
                state.front = None;
                state.all.iter_mut().for_each(|own| own.is_open = false);
                return Shown::Closed;
            }
            PaneOp::Show(pane) | PaneOp::Close(Some(pane)) | PaneOp::Dress(pane, _) => {
                state.named(pane)
            }
        };
        let Some(which) = which else {
            return Shown::NotFound;
        };
        match op {
            PaneOp::Close(_) => state.shut(which),
            PaneOp::Dress(..) => {
                state.put(which, true);
                Shown::Dressed
            }
            _ => {
                let name = match &which {
                    Which::Own(name) => name.clone(),
                    _ => Box::default(),
                };
                state.put(which, true);
                Shown::Opened(name)
            }
        }
    }

    fn names(&self) -> Vec<OwnName> {
        let state = self.lock();
        let name = |own: &Own| OwnName {
            name: own.name.clone(),
            is_open: own.is_open,
        };
        let open = state.open.iter().rev().filter_map(|which| match which {
            Which::Own(name) => Some(OwnName {
                name: name.clone(),
                is_open: true,
            }),
            _ => None,
        });
        let closed = state.all.iter().rev().filter(|own| !own.is_open).map(name);
        open.chain(closed).collect()
    }

    fn has_last(&self) -> bool {
        self.lock().named(&Pane::Last).is_some()
    }

    fn show_brain(&self, names: &[Box<str>]) -> Vec<(Box<str>, Box<str>)> {
        let mut shown = Vec::new();
        for own in &mut self.lock().all {
            let is_asked = names.iter().any(|name| is_same(name, &own.name));
            own.seen = is_asked.then(|| own.blocks.clone());
            if let Some(seen) = &own.seen {
                shown.push((own.name.clone(), seen.to_string().into()));
            }
        }
        shown
    }

    fn forgot(&self, _part: Part) {}

    fn open(&self) -> Vec<OpenWindow> {
        let state = self.lock();
        let told = |which: &Which| {
            let (name, brief) = match which {
                Which::Mine => return None,
                Which::Player => (None, brief(&state.player, Duration::ZERO)),
                Which::Own(name) => {
                    let own = state.all.iter().find(|own| own.name == *name)?;
                    (Some(name.clone()), own.brief())
                }
            };
            Some(OpenWindow {
                name,
                is_front: state.front.as_ref() == Some(which),
                brief,
            })
        };
        state.open.iter().rev().filter_map(told).collect()
    }

    /// На ПК фраза идёт следующей просьбой, а здесь просьба всегда одна.
    fn press_for_him(&self, _phrase: &str) {
        self.stage
            .cannot("выполнить фразу кнопки, которую нажал сам код");
    }
}

impl OwnPlayer for DeskPanes {
    fn run(&self, op: &PlayerOp, _within: Duration) -> Played {
        let mut state = self.lock();
        match op {
            PlayerOp::Open(_) => state.play(""),
            PlayerOp::Play(_) => state.play("Запись"),
            PlayerOp::Find(words) => state.play(words.as_str()),
            PlayerOp::Close => match state.shut(Which::Player) {
                Shown::Closed => Played::Closed,
                _ => Played::WasClosed,
            },
            PlayerOp::Turn(_) => {
                if state.open.contains(&Which::Player) {
                    Played::Turned
                } else {
                    Played::Idle
                }
            }
        }
    }

    fn is_open(&self) -> bool {
        self.lock().open.contains(&Which::Player)
    }
}
