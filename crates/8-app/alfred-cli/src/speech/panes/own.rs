//! Свои окна хозяина для рук Альфреда: какие есть, что в них, что из этого видел мозг, и просьбы
//! собрать, показать, закрыть, сменить вид.
//!
//! Окно могли закрыть ещё вчера. Его описание лежит на диске у процесса окон, и отсюда его только
//! читают: иначе «открой покупки» и «добавь в покупки молоко» начинали бы с чистого листа.

use std::path::Path;
use std::time::{Duration, Instant, SystemTime};
use std::{fs, io};

use alfred_domain::{Pane as Named, PaneOp, Target};
use alfred_pocket::Part;
use alfred_turn::{Built, OpenWindow, OwnName, OwnWindows, Shown, Unclear};
use serde_json::{Map, Value};

use super::Panes;
use super::known::Answer;
use super::line::{self, Did, Inside, Pane, Plan};
use super::news::Pressed;
use super::room::{NOT_SO, Order};

/// Больше прежних окон не помним: по имени их всё равно уже не спросят.
const MOST: usize = 100;
/// Длиннее запись окна не бывает.
const LONGEST: u64 = 1024 * 1024;

struct Known {
    name: String,
    inside: Inside,
    /// Когда окно это сказало. `None`: с тех пор его закрывали, или так записано на диске.
    at: Option<Instant>,
    /// Таким окно видел мозг в нынешней просьбе.
    seen: Option<Inside>,
    /// Мозгу уже говорили, что часть описания окно не поняло.
    was_short: bool,
}

impl Known {
    fn new(name: &str, inside: Inside) -> Self {
        Self {
            name: name.to_owned(),
            inside,
            at: None,
            seen: None,
            was_short: false,
        }
    }

    fn is(&self, name: &str) -> bool {
        line::key(&self.name) == line::key(name)
    }

    /// Каким окно стало с того ответа: часы в открытом идут, а в закрытом стоят.
    fn now(&self, is_open: bool) -> Inside {
        let at = self.at.filter(|_| is_open);
        self.inside.later(at.map(|at| at.elapsed()))
    }
}

/// Окна, о которых Альфред знает.
#[derive(Default)]
pub(super) struct Owns {
    /// Свои окна, открытые и закрытые, новые в конце.
    all: Vec<Known>,
    /// Что на экране, открытое последним в конце. Карточек здесь нет: о них отвечают иначе.
    open: Vec<Pane>,
    /// В этом окне хозяин сейчас: клавиатура у него.
    front: Option<Pane>,
    /// Что видно в плеере.
    player: Inside,
}

impl Owns {
    /// Прежние окна с диска, последнее в конце. О тех, что уже открывали, известно лучше.
    pub(super) fn remember(&mut self, was: Vec<(String, Inside)>) {
        let news = std::mem::take(&mut self.all);
        let was = was
            .into_iter()
            .map(|(name, inside)| Known::new(&name, inside));
        self.all = was
            .filter(|old| !news.iter().any(|new| new.is(&old.name)))
            .collect();
        self.all.extend(news);
    }

    pub(super) fn learn(&mut self, pressed: &Pressed) {
        match pressed {
            Pressed::Opened(pane) if !pane.is_card() => {
                self.open.retain(|other| !other.is(pane));
                self.open.push(pane.clone());
                if let Pane::Own(name) = pane {
                    // Об окне теперь знаем и тогда, когда о содержимом оно не сказало.
                    self.known(name);
                }
            }
            Pressed::Closed(pane) => self.closed(pane),
            Pressed::Inside { name, blocks } => {
                let own = self.known(name);
                (own.inside, own.at) = (blocks.clone(), Some(Instant::now()));
            }
            Pressed::Listed(inside) => self.player = inside.clone(),
            Pressed::Front(pane) => {
                self.front.clone_from(pane);
                if let Some(pane) = pane {
                    self.turn_to(pane);
                }
            }
            Pressed::Did(Did { pane, .. }) | Pressed::Dressed(pane) => self.turn_to(pane),
            _ => {}
        }
    }

    /// Хозяин вошёл сюда или только что просил об этом окне: «это окно» теперь оно.
    fn turn_to(&mut self, pane: &Pane) {
        self.open.sort_by_key(|other| other.is(pane));
    }

    fn closed(&mut self, pane: &Pane) {
        self.open.retain(|other| !other.is(pane));
        self.front.take_if(|front| front.is(pane));
        match pane {
            Pane::Player => self.player = Inside::default(),
            Pane::Own(name) => {
                // Таймер закрытого окна стоит на том, на чём его закрыли.
                if let Some(own) = self.all.iter_mut().find(|own| own.is(name)) {
                    (own.inside, own.at) = (own.now(true), None);
                }
            }
            Pane::Code | Pane::Mine | Pane::Ring => {}
        }
    }

    pub(super) fn is_open(&self, pane: &Pane) -> bool {
        self.open.iter().any(|other| other.is(pane))
    }

    fn find(&self, name: &str) -> Option<&Known> {
        self.all.iter().find(|own| own.is(name))
    }

    /// Окно с этим именем; нет такого: заводится.
    fn known(&mut self, name: &str) -> &mut Known {
        let at = self.all.iter().position(|own| own.is(name));
        let at = at.unwrap_or_else(|| {
            self.all.push(Known::new(name, Inside::default()));
            self.all.len() - 1
        });
        &mut self.all[at]
    }

    /// Какое окно назвали; `None`: такого нет.
    fn named(&self, pane: &Named) -> Option<Pane> {
        match pane {
            Named::Player => Some(Pane::Player),
            Named::Mine => Some(Pane::Mine),
            Named::Own(name) => {
                let own = self.find(name.as_str())?;
                Some(Pane::Own(own.name.clone()))
            }
            // У «Моих данных» вид один: на них вид не меняют и о них не говорят «это окно».
            Named::Last => self.open.iter().rfind(|pane| !pane.is_private()).cloned(),
        }
    }

    fn names(&self) -> Vec<OwnName> {
        let named = |name: &String, is_open| OwnName {
            name: name.as_str().into(),
            is_open,
        };
        let open = self.open.iter().rev().filter_map(|pane| match pane {
            Pane::Own(name) => Some(named(name, true)),
            _ => None,
        });
        let is_closed = |own: &&Known| !self.is_open(&Pane::Own(own.name.clone()));
        let closed = self.all.iter().rev().filter(is_closed);
        open.chain(closed.map(|own| named(&own.name, false)))
            .collect()
    }

    fn show_brain(&mut self, names: &[Box<str>]) -> Vec<(Box<str>, Box<str>)> {
        let mut shown = Vec::new();
        for own in &mut self.all {
            let is_asked = names.iter().any(|name| own.is(name)) && !own.inside.is_empty();
            let pane = Pane::Own(own.name.clone());
            let is_open = self.open.iter().any(|other| other.is(&pane));
            own.seen = is_asked.then(|| own.now(is_open));
            if let Some(seen) = &own.seen {
                shown.push((own.name.as_str().into(), seen.text().into()));
            }
        }
        shown
    }

    /// Что в этом окне сейчас, одной строкой для мозга.
    pub(super) fn brief(&self, pane: &Pane) -> String {
        let told = match pane {
            Pane::Player => self.player.player(),
            Pane::Own(name) => {
                let own = self.find(name);
                own.and_then(|own| own.now(self.is_open(pane)).brief())
            }
            Pane::Code | Pane::Mine | Pane::Ring => None,
        };
        told.unwrap_or_else(|| "it has not said what is in it".to_owned())
    }

    /// Окна на экране, кроме личных, последнее первым.
    fn shown(&self) -> Vec<OpenWindow> {
        let open = self.open.iter().rev().filter(|pane| !pane.is_private());
        let told = open.map(|pane| OpenWindow {
            name: pane.own_name(),
            is_front: self.front.as_ref().is_some_and(|front| front.is(pane)),
            brief: self.brief(pane).into(),
        });
        told.collect()
    }
}

/// Прочитать прежние окна. Папки нет или запись испорчена: такого окна просто не помним.
pub(super) fn from_disk(data: &Path) -> Vec<(String, Inside)> {
    fn one(entry: io::Result<fs::DirEntry>) -> Option<(SystemTime, String, Inside)> {
        let entry = entry.ok()?;
        let file = entry.path();
        let is_own = file.file_stem()?.to_str()?.starts_with("own-");
        let about = entry.metadata().ok()?;
        if !is_own || file.extension()? != "json" || about.len() > LONGEST {
            return None;
        }
        let kept = fs::read(file).ok()?;
        let mut kept: Map<String, Value> = serde_json::from_slice(&kept).ok()?;
        let name = kept.get("name")?.as_str().filter(|name| !name.is_empty())?;
        let name = name.to_owned();
        let inside = kept.remove("inside").unwrap_or_default();
        Some((about.modified().ok()?, name, inside.into()))
    }
    let Ok(files) = fs::read_dir(data.join("panes")) else {
        return Vec::new();
    };
    let mut found: Vec<_> = files.filter_map(one).collect();
    found.sort_by_key(|(at, ..)| *at);
    let old = found.len().saturating_sub(MOST);
    let kept = found.into_iter().skip(old);
    kept.map(|(_, name, inside)| (name, inside)).collect()
}

impl OwnWindows for Panes {
    fn run(&self, op: &PaneOp, within: Duration) -> Shown {
        match op {
            PaneOp::Build(plan) => self.build(plan.as_str(), within),
            PaneOp::Show(pane) => match self.named(pane) {
                Some(pane) => self.show(&pane, within),
                None => Shown::NotFound,
            },
            PaneOp::Close(None) => self.shut_all(within),
            PaneOp::Close(Some(pane)) => match self.named(pane) {
                Some(pane) => self.shut(pane, within),
                None => Shown::NotFound,
            },
            PaneOp::Do(pane, deeds) => self.act(pane, deeds.as_str(), within),
            PaneOp::Dress(pane, view) => match self.named(pane) {
                Some(pane) => self.dress(&pane, view.as_ref().map(Target::as_str), within),
                None => Shown::NotFound,
            },
        }
    }

    fn names(&self) -> Vec<OwnName> {
        self.heard.news().own.names()
    }

    fn has_last(&self) -> bool {
        self.named(&Named::Last).is_some()
    }

    fn show_brain(&self, names: &[Box<str>]) -> Vec<(Box<str>, Box<str>)> {
        self.heard.news().own.show_brain(names)
    }

    fn forgot(&self, part: Part) {
        self.ask(Order::Answer(Answer::Gone(part.key().to_owned())));
    }

    fn open(&self) -> Vec<OpenWindow> {
        self.heard.news().own.shown()
    }

    fn press_for_him(&self, phrase: &str) {
        let mut news = self.heard.news();
        news.pressed.push_back(Pressed::Ask(phrase.to_owned()));
    }
}

impl Panes {
    pub(super) fn named(&self, pane: &Named) -> Option<Pane> {
        self.heard.news().own.named(pane)
    }

    fn build(&self, plan: &str, within: Duration) -> Shown {
        let plan = match Plan::read(plan) {
            Ok(plan) => plan,
            Err(at) => return Shown::Unclear(Unclear::Form(at)),
        };
        let name = plan.name.clone();
        let pane = Pane::Own(name.clone());
        let is_new = !self.is_open(&pane);
        // Своё описание мозг знает и так: по увиденному сверяют только первую правку.
        let seen = {
            let mut news = self.heard.news();
            news.own
                .find(&name)
                .is_some()
                .then(|| news.own.known(&name).seen.take())
        };
        let answers = self.hear(Some(pane), within);
        self.ask(Order::Own(name, plan.line(seen.flatten().as_ref())));
        let mut skipped: Vec<Box<str>> = Vec::new();
        for answer in answers {
            match answer {
                Pressed::Skipped { parts, .. } => {
                    skipped = parts.into_iter().map(String::into_boxed_str).collect();
                }
                Pressed::Opened(Pane::Own(name)) => return self.built(&name, is_new, skipped),
                Pressed::Failed(Some(_), _) if !skipped.is_empty() => {
                    return Shown::Unclear(Unclear::Parts(skipped));
                }
                Pressed::Failed(..) => return Shown::Failed,
                _ => {}
            }
        }
        Shown::Silent
    }

    fn built(&self, name: &str, is_new: bool, skipped: Vec<Box<str>>) -> Shown {
        let is_short = !skipped.is_empty();
        let mut news = self.heard.news();
        let was_short = std::mem::replace(&mut news.own.known(name).was_short, is_short);
        let built = Built {
            name: name.into(),
            is_new,
            skipped,
        };
        // Второй раз о том же не говорим: лучше окно без одной части, чем спор о ней.
        if is_short && !was_short {
            Shown::Short(built)
        } else {
            Shown::Built(built)
        }
    }

    fn show(&self, pane: &Pane, within: Duration) -> Shown {
        let answers = self.hear(Some(pane.clone()), within);
        if !self.ask_to_show(pane) {
            return Shown::Failed;
        }
        for answer in answers {
            match answer {
                Pressed::Opened(_) => return Shown::Opened(pane.name().into()),
                Pressed::Failed(..) => return Shown::Failed,
                _ => {}
            }
        }
        Shown::Silent
    }

    /// `false`: показывать нечего.
    pub(super) fn ask_to_show(&self, pane: &Pane) -> bool {
        match pane {
            Pane::Player => self.open_player(None, "", false),
            Pane::Own(name) => self.ask(Order::Show(name.clone())),
            Pane::Mine => match self.mine.known() {
                Some(known) => self.ask(Order::Mine(known)),
                None => return false,
            },
            // Код открывает только почта, а звонок показывает себя сам.
            Pane::Code | Pane::Ring => return false,
        }
        true
    }

    fn shut(&self, pane: Pane, within: Duration) -> Shown {
        if !self.is_open(&pane) {
            return Shown::WasClosed;
        }
        let answers = self.hear(Some(pane.clone()), within);
        self.ask(Order::Close(Some(pane)));
        for answer in answers {
            match answer {
                Pressed::Closed(_) => return Shown::Closed,
                Pressed::Failed(..) => return Shown::Failed,
                _ => {}
            }
        }
        Shown::Silent
    }

    fn shut_all(&self, within: Duration) -> Shown {
        let is_empty = || self.heard.news().own.open.is_empty();
        let was_empty = is_empty();
        let mut answers = self.hear(None, within);
        // Карточка с кодом уходит тоже, хотя здесь о ней не знают.
        self.ask(Order::Close(None));
        if was_empty {
            return Shown::WasClosed;
        }
        let is_done = answers.any(|answer| match answer {
            Pressed::Closed(_) => is_empty(),
            _ => false,
        });
        if is_done {
            Shown::Closed
        } else {
            Shown::Silent
        }
    }

    /// Сменить вид. Закрытое окно заодно открывается: иначе не видно, что вышло.
    fn dress(&self, pane: &Pane, view: Option<&str>, within: Duration) -> Shown {
        let line = match view {
            None => line::look_back(pane),
            Some(view) => match line::look(pane, view) {
                Some(line) => line,
                None => return Shown::Unclear(Unclear::Look),
            },
        };
        let is_open = self.is_open(pane);
        let answers = self.hear(Some(pane.clone()), within);
        self.ask(Order::Look(pane.clone(), line));
        if !is_open && !self.ask_to_show(pane) {
            return Shown::Failed;
        }
        for answer in answers {
            match answer {
                Pressed::Dressed(_) if is_open => return Shown::Dressed,
                Pressed::Opened(_) => return Shown::Dressed,
                Pressed::Failed(Some(_), NOT_SO) => return Shown::Unclear(Unclear::Look),
                Pressed::Failed(..) => return Shown::Failed,
                _ => {}
            }
        }
        Shown::Silent
    }
}
