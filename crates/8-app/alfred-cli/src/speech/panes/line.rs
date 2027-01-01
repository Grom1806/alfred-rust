//! Строки для процесса окон и его ответы. Сами просьбы описаны в `alfred-panes/src/line.rs`.

use std::fmt;
use std::io::Write as _;
use std::time::Duration;

use alfred_domain::{PlayerTurn, Shelf};
use alfred_run::RingWhat;
use alfred_turn::NoSound;
use serde_json::{Map, Value, json};

use super::super::face::brief;
use super::ring::Card;
use super::secret::Secret;

/// Кто прислал письмо и куда встанет код: длиннее не нужно и не влезет.
const MOST_NAME: usize = 60;
/// Фраза с кнопки. Длиннее вслух не говорят.
const MOST_PHRASE: usize = 300;

/// Окно Альфреда.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Pane {
    Player,
    /// Код из почты.
    Code,
    /// «Мои данные».
    Mine,
    /// Звонок будильника или таймера.
    Ring,
    /// Своё окно с этим именем.
    Own(String),
}

impl Pane {
    const fn word(&self) -> &'static str {
        match self {
            Self::Player => "player",
            Self::Code => "code",
            Self::Mine => "mine",
            Self::Ring => "ring",
            Self::Own(_) => "own",
        }
    }

    pub(super) fn name(&self) -> &str {
        match self {
            Self::Own(name) => name,
            _ => "",
        }
    }

    /// Имя своего окна; у остальных его нет.
    pub(super) fn own_name(&self) -> Option<Box<str>> {
        match self {
            Self::Own(name) => Some(name.as_str().into()),
            _ => None,
        }
    }

    /// Окно только для хозяина: руки Альфреда туда не достают, и мозг о нём не знает.
    pub(super) const fn is_private(&self) -> bool {
        matches!(self, Self::Code | Self::Mine | Self::Ring)
    }

    /// Карточка: приходит и уходит сама, и «это окно» не о ней.
    pub(super) const fn is_card(&self) -> bool {
        matches!(self, Self::Code | Self::Ring)
    }

    /// То же ли это окно. Имя своему окну пишет мозг, и каждый раз по-своему: «Покупки» и «покупки»
    /// одно окно, и сам процесс считает так же.
    pub(super) fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Own(one), Self::Own(other)) => key(one) == key(other),
            _ => self == other,
        }
    }

    /// Из ответа: `"player"` или `{"own":"Покупки"}`.
    fn told(told: &Value) -> Option<Self> {
        if let Some(name) = told.get("own") {
            return Some(Self::Own(name.as_str()?.to_owned()));
        }
        let word = told.as_str()?;
        let mut all = [Self::Player, Self::Code, Self::Mine, Self::Ring].into_iter();
        all.find(|pane| pane.word() == word)
    }
}

/// Имя своего окна для сравнения.
pub(super) fn key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Что внутри своего окна: части в том виде, в каком их присылают. `Debug` их не печатает, туда
/// пишет и сам хозяин.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Inside(Value);

impl Inside {
    /// Окно пустое или о нём ничего не известно.
    pub(super) fn is_empty(&self) -> bool {
        self.0.as_array().is_none_or(Vec::is_empty)
    }

    /// Одной строкой, для мозга.
    pub(super) fn text(&self) -> String {
        self.0.to_string()
    }

    pub(super) const fn blocks(&self) -> &Value {
        &self.0
    }
}

impl From<Value> for Inside {
    fn from(blocks: Value) -> Self {
        Self(blocks)
    }
}

impl fmt::Debug for Inside {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("•••")
    }
}

/// Описание своего окна от мозга.
pub(super) struct Plan {
    pub(super) name: String,
    plan: Map<String, Value>,
}

impl Plan {
    /// Прочитать. `Err`: это не описание, вот знак, на котором оно сломано.
    pub(super) fn read(plan: &str) -> Result<Self, usize> {
        let plan: Map<String, Value> =
            serde_json::from_str(plan).map_err(|why| why.column().max(1))?;
        let text = |value: &Value| value.as_str().map(str::trim).map(str::to_owned);
        let named = ["name", "title"]
            .iter()
            .find_map(|key| text(plan.get(*key)?));
        let head = || {
            let blocks = plan.get("blocks")?.as_array()?;
            blocks.iter().find_map(|block| text(block.get("head")?))
        };
        // Безымянное окно потом ни показать, ни закрыть.
        let name = named.filter(|name| !name.is_empty()).or_else(head);
        Ok(Self {
            name: name.map_or_else(|| "Окно".to_owned(), |name| brief(&name, MOST_NAME)),
            plan,
        })
    }

    /// Строка для процесса. `seen`: каким мозг видел это окно, когда его правил.
    pub(super) fn line(mut self, seen: Option<&Inside>) -> Secret {
        self.plan.insert("open".to_owned(), json!("own"));
        self.plan.insert("name".to_owned(), json!(self.name));
        if let Some(Inside(seen)) = seen {
            self.plan.insert("seen".to_owned(), seen.clone());
        }
        line(&Value::Object(self.plan))
    }
}

/// Дела в окне, как их описал мозг. Что из них можно, знает само окно.
pub(super) struct Deeds(Map<String, Value>);

impl Deeds {
    /// Прочитать. `Err`: это не описание дел, вот знак, на котором оно сломано.
    pub(super) fn read(deeds: &str) -> Result<Self, usize> {
        let deeds = serde_json::from_str(deeds).map_err(|why| why.column().max(1))?;
        Ok(Self(deeds))
    }

    /// Строка для процесса. Для личных окон её нет вовсе.
    pub(super) fn line(self, pane: &Pane) -> Option<Secret> {
        let mut deeds = json!({"do": pane.word(), "deeds": self.0});
        if let Pane::Own(name) = pane {
            deeds["name"] = json!(name);
        }
        (!pane.is_private()).then(|| line(&deeds))
    }
}

/// Что вышло в окне, где нажимали словами. Имена строк и фразы кнопок пишет и сам хозяин, поэтому
/// `Debug` их не печатает.
#[derive(Debug, PartialEq)]
pub(crate) struct Did {
    pub(super) pane: Pane,
    pub(super) changed: bool,
    /// Чего в окне нет или не бывает.
    pub(super) missed: Vec<Secret>,
    /// Фразы нажатых кнопок.
    pub(super) asks: Vec<Secret>,
}

/// Так полка названа в окне, и так же называется её папка.
pub(super) const fn shelf_name(shelf: Shelf) -> &'static str {
    match shelf {
        Shelf::Nasheeds => "Нашиды",
        Shelf::Quran => "Коран",
        Shelf::Lectures => "Лекции",
        Shelf::Starred => "Избранное",
        Shelf::Mine => "Мои файлы",
    }
}

/// Какой код и куда просит Альфред.
#[derive(Debug, Clone)]
pub(crate) struct CodeAsk {
    /// Куда код встанет: «github.com», «Steam».
    pub(crate) place: String,
    /// Сколько ждать ответа.
    pub(crate) left: Duration,
    pub(crate) rows: Vec<CodeRow>,
}

/// Одно письмо с кодом. Самого кода здесь нет.
#[derive(Debug, Clone)]
pub(crate) struct CodeRow {
    /// Кто прислал. Это пишет сам отправитель.
    pub(crate) from: String,
    /// Как давно пришло, если видно.
    pub(crate) ago: Option<Duration>,
    /// Отправитель похож на открытое место.
    pub(crate) ours: bool,
}

/// Что сказал процесс окон.
#[derive(Debug, PartialEq)]
pub(super) enum Said {
    Opened(Pane),
    Closed(Pane),
    /// Вид окна сменился.
    Dressed(Pane),
    Playing {
        title: String,
        author: String,
        section: String,
        secs: f64,
    },
    Paused,
    Ended,
    /// Такого на полке нет.
    NothingFound(String),
    /// Просили играть, а звука нет.
    NoSound(NoSound),
    /// Плеер подкручен, а `false`: отметить нечего.
    Turned(bool),
    /// Нажато «Вставить» у этой строки.
    Put(usize),
    Keep {
        part: String,
        text: Secret,
    },
    Forget(String),
    /// Фраза с кнопки своего окна.
    Ask(String),
    /// В своём окне вышло время таймера с этим именем.
    Rang(String),
    /// Хозяин отозвался на звонок.
    Heard,
    /// Чего в описании своего окна не понято.
    Skipped {
        name: String,
        parts: Vec<String>,
    },
    /// Что в своём окне сейчас.
    Inside {
        name: String,
        blocks: Inside,
    },
    /// Дела в окне кончились.
    Did(Did),
    /// Хозяин вошёл в это окно, а `None`: вышел.
    Front(Option<Pane>),
    /// Что видно в плеере.
    Listed(Inside),
    /// Просьба не понята. Причину не держим: в ней бывают слова из самого окна.
    Bad,
}

/// Готовая строка из JSON без личного.
fn line(json: &Value) -> Secret {
    Secret::from(format!("{json}\n"))
}

pub(super) fn player(shelf: Option<Shelf>, find: &str, play: bool) -> Secret {
    let mut wish = json!({"open": "player", "play": play});
    if let Some(shelf) = shelf {
        wish["section"] = json!(shelf_name(shelf));
    }
    if !find.trim().is_empty() {
        wish["find"] = json!(find.trim());
    }
    line(&wish)
}

pub(super) fn turn(turn: PlayerTurn) -> Secret {
    let part = |percent: u16| f64::from(percent) / 100.0;
    let said = match turn {
        PlayerTurn::Star(true) => json!("star"),
        PlayerTurn::Star(false) => json!("unstar"),
        PlayerTurn::Speed(percent) => json!({"speed": part(percent)}),
        PlayerTurn::Volume(percent) => json!({"volume": part(percent.into())}),
        PlayerTurn::Sleep(minutes) => json!({"sleep": u32::from(minutes) * 60}),
        PlayerTurn::SleepAtEnd => json!("sleep-at-end"),
        PlayerTurn::StayAwake => json!({"sleep": 0}),
    };
    line(&json!({"player": said}))
}

/// Сменить вид окна. `None`: вид описан не объектом JSON.
pub(super) fn look(pane: &Pane, view: &str) -> Option<Secret> {
    let view: Map<String, Value> = serde_json::from_str(view).ok()?;
    let look = json!({"look": pane.word(), "name": pane.name(), "set": view});
    Some(line(&look))
}

/// Вернуть обычный вид.
pub(super) fn look_back(pane: &Pane) -> Secret {
    line(&json!({"look": pane.word(), "name": pane.name(), "reset": true}))
}

/// Показать своё окно таким, каким его оставили.
pub(super) fn own(name: &str) -> Secret {
    line(&json!({"open": "own", "name": name}))
}

/// Собрать своё окно заново таким, каким оно было, когда процесс упал.
pub(super) fn own_again(name: &str, Inside(blocks): &Inside) -> Secret {
    line(&json!({"open": "own", "name": name, "blocks": blocks, "seen": blocks}))
}

pub(super) fn close(pane: &Pane) -> Secret {
    line(&json!({"close": pane.word(), "name": pane.name()}))
}

/// Карточка с кодами и номера строк, у которых код нашёлся. Код идёт от зовущего сразу в строку,
/// и другой его копии нет.
pub(super) fn code(
    ask: &CodeAsk,
    mut code_of: impl FnMut(usize, &mut dyn FnMut(&str)),
) -> (Secret, Vec<usize>) {
    let mut line = Secret::default();
    let mut rows = Vec::new();
    // В память запись не срывается никогда.
    let _ = write!(
        line,
        r#"{{"open":"code","place":{},"left":{},"rows":["#,
        json!(brief(&ask.place, MOST_NAME)),
        ask.left.as_secs()
    );
    for (row, letter) in ask.rows.iter().enumerate() {
        code_of(row, &mut |code| {
            if code.is_empty() || rows.last() == Some(&row) {
                return;
            }
            let comma = if rows.is_empty() { "" } else { "," };
            let from = json!(brief(&letter.from, MOST_NAME));
            let ago = json!(letter.ago.map(|ago| ago.as_secs()));
            let ours = letter.ours;
            let _ = write!(
                line,
                r#"{comma}{{"from":{from},"ago":{ago},"ours":{ours},"code":"#
            );
            let _ = serde_json::to_writer(&mut line, code);
            let _ = line.write_all(b"}");
            rows.push(row);
        });
    }
    let _ = line.write_all(b"]}\n");
    (line, rows)
}

/// Карточка звонка.
pub(super) fn ring(card: &Card) -> Secret {
    let what = match card.what {
        RingWhat::Alarm => "alarm",
        RingWhat::Timer => "timer",
    };
    line(&json!({
        "open": "ring",
        "what": what,
        "at": card.at,
        "text": card.text,
        "missed": card.missed,
        "here": card.here,
    }))
}

/// «Мои данные»: что известно и что не прочиталось.
pub(super) fn mine(known: &[(String, Secret)], unread: &[String]) -> Secret {
    let mut line = Secret::default();
    let _ = line.write_all(br#"{"open":"mine","known":{"#);
    for (at, (part, text)) in known.iter().enumerate() {
        let comma = if at == 0 { "" } else { "," };
        let _ = write!(line, "{comma}{}:", json!(part));
        let _ = serde_json::to_writer(&mut line, text.text());
    }
    let _ = writeln!(line, r#"}},"unread":{}}}"#, json!(unread));
    line
}

pub(super) fn kept(part: &str) -> Secret {
    line(&json!({"mine": {"kept": part}}))
}

pub(super) fn gone(part: &str) -> Secret {
    line(&json!({"mine": {"gone": part}}))
}

pub(super) fn refused(part: &str, why: &str) -> Secret {
    line(&json!({"mine": {"refused": part, "why": why}}))
}

/// Разобрать ответ процесса. `None`: незнакомый.
pub(super) fn said(line: &Secret) -> Option<Said> {
    fn text(told: &mut Value) -> Option<String> {
        match told.take() {
            Value::String(text) => Some(text),
            _ => None,
        }
    }
    fn hidden(told: Option<&Value>) -> Vec<Secret> {
        let all = told.and_then(Value::as_array).into_iter().flatten();
        let all = all.filter_map(Value::as_str);
        all.map(|text| brief(text, MOST_PHRASE).into()).collect()
    }
    let mut line: Value = serde_json::from_slice(line.bytes()).ok()?;
    match line.as_str() {
        Some("paused") => return Some(Said::Paused),
        Some("ended") => return Some(Said::Ended),
        Some("heard") => return Some(Said::Heard),
        _ => {}
    }
    let (what, told) = line.as_object_mut()?.iter_mut().next()?;
    Some(match what.as_str() {
        "opened" => Said::Opened(Pane::told(told)?),
        "closed" => Said::Closed(Pane::told(told)?),
        "dressed" => Said::Dressed(Pane::told(told)?),
        "playing" => Said::Playing {
            title: text(told.get_mut("title")?)?,
            author: text(told.get_mut("author")?)?,
            section: text(told.get_mut("section")?)?,
            secs: told.get("secs")?.as_f64()?,
        },
        "none" => Said::NothingFound(text(told)?),
        "mute" => Said::NoSound(match told.as_str()? {
            "file" => NoSound::File,
            "speakers" => NoSound::Speakers,
            _ => return None,
        }),
        "turned" => Said::Turned(told.as_bool()?),
        "put" => Said::Put(usize::try_from(told.as_u64()?).ok()?),
        "keep" => {
            // Вписанное забираем первым: что бы ни вышло дальше, оно затрётся.
            let kept = Secret::from(text(told.get_mut("text")?)?);
            Said::Keep {
                part: text(told.get_mut("part")?)?,
                text: kept,
            }
        }
        "forget" => Said::Forget(text(told)?),
        "ask" => Said::Ask(brief(told.as_str()?, MOST_PHRASE)),
        "rang" => Said::Rang(brief(told.as_str()?, MOST_NAME)),
        "skipped" => Said::Skipped {
            name: text(told.get_mut("name")?)?,
            parts: serde_json::from_value(told.get_mut("parts")?.take()).ok()?,
        },
        "inside" => Said::Inside {
            name: text(told.get_mut("name")?)?,
            blocks: told.get_mut("blocks")?.take().into(),
        },
        "did" => Said::Did(Did {
            pane: Pane::told(told.get("window")?)?,
            changed: told.get("changed")?.as_bool()?,
            missed: hidden(told.get("missed")),
            asks: hidden(told.get("asks")),
        }),
        "front" if told.is_null() => Said::Front(None),
        "front" => Said::Front(Some(Pane::told(told)?)),
        "listed" => Said::Listed(told.take().into()),
        "bad" => Said::Bad,
        _ => return None,
    })
}
