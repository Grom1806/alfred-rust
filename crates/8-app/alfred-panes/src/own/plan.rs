//! Описание своего окна: что в нём стоит сверху вниз.
//!
//! ```text
//! {"open":"own","name":"Покупки","size":[460,560],"blocks":[ части сверху вниз ]}
//! {"head":"Чай"}  {"text":"Абзац."}  {"note":"лист для записей"}
//! {"list":["хлеб",{"name":"молоко","done":true}]}
//! {"timer":600}  {"timer":{"secs":600,"name":"Чай","go":true}}  {"watch":"Бег"}  {"clock":true}
//! {"count":{"name":"Подходы","at":0,"goal":5}}
//! {"number":{"name":"Шаги","at":"8 432","note":"из 10 000"}}
//! {"bars":[["Пн",3],["Вт",5]]}  {"table":{"head":["Имя","Лет"],"rows":[["Анна",30]]}}
//! {"buttons":[{"name":"Включить нашиды","say":"включи нашиды"}]}
//! {"slider":{"name":"Громкость","low":0,"high":100,"at":40,"say":"громкость {}"}}
//! {"choice":{"name":"Размер","of":["S","M","L"],"at":"M","say":"размер {}"}}
//! {"picture":["..##..",".#rr#."]}  {"row":[ части рядом ]}
//! ```
//!
//! Лишнего не требуется: чего нет, то обычное. Незнакомая часть пропускается, остальные рисуются.
//! `"seen"` рядом с `"blocks"`: каким мозг видел окно, когда его правил.

use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use super::loose::{many, number, words};
use super::read;
use crate::line::Say;

/// Больше частей в одном окне не бывает: дальше это уже не окно, а простыня.
const MOST: usize = 60;

/// Описание окна.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Имя: стоит в строке окна, по нему окно находят и помнят.
    pub name: String,
    /// Размер, если обычный не подходит.
    pub size: Option<[f32; 2]>,
    /// Части сверху вниз.
    pub(super) blocks: Vec<Block>,
    /// Те же части, как их прислали: по ним окно открывается заново.
    pub(super) raw: Value,
    /// Имена частей, которых окно не знает или в которых пусто.
    pub(super) bad: Vec<String>,
    /// Каким мозг видел окно, когда писал это описание. Без этого неизвестно, стёр он дописанное
    /// хозяином или просто о нём не знал.
    pub(super) seen: Option<Vec<Block>>,
    /// Что в окне, на диск не пишется: «Журнал» каждый раз собирают заново.
    pub(super) passing: bool,
}

/// Строка списка.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Item {
    pub(super) text: String,
    /// Стоит ли отметка, если об этом сказано.
    pub(super) done: Option<bool>,
}

/// Кнопка: что на ней написано и что она говорит Альфреду.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Press {
    pub(super) name: String,
    pub(super) say: String,
}

/// Сколько секунд на часах и идут ли они. Так о себе говорит окно, а в описании это есть, только когда
/// мозг переписывает увиденное.
pub(super) type Run = Option<(f64, bool)>;

/// Часть окна.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Block {
    Head(String),
    Text(String),
    Note {
        name: String,
        text: String,
    },
    List {
        name: String,
        items: Vec<Item>,
    },
    Timer {
        name: String,
        secs: f64,
        go: bool,
        run: Run,
    },
    Watch {
        name: String,
        go: bool,
        run: Run,
    },
    Clock {
        name: String,
        /// Часы другого города: на сколько часов он впереди Гринвича.
        utc: Option<f64>,
    },
    Count {
        name: String,
        at: u32,
        goal: Option<u32>,
    },
    Number {
        name: String,
        at: String,
        note: String,
    },
    Bars {
        name: String,
        of: Vec<(String, f64)>,
    },
    Table {
        head: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Buttons(Vec<Press>),
    Slider {
        name: String,
        span: [f64; 2],
        at: f64,
        step: Option<f64>,
        say: String,
    },
    Choice {
        name: String,
        of: Vec<String>,
        at: usize,
        say: String,
    },
    Picture(Vec<String>),
    Row(Vec<Block>),
}

impl<'de> Deserialize<'de> for Plan {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        Map::deserialize(from).map(Self::read)
    }
}

impl Plan {
    fn read(mut line: Map<String, Value>) -> Self {
        let name = line.remove("name").as_ref().and_then(words);
        let size = line.remove("size").as_ref().and_then(size);
        let seen = line.remove("seen").filter(|seen| !seen.is_null());
        let passing = line
            .remove("passing")
            .is_some_and(|is| is == Value::Bool(true));
        // Части могли положить и прямо в строку, без списка.
        let raw = line.remove("blocks").unwrap_or(if line.is_empty() {
            Value::Null
        } else {
            Value::Object(line)
        });
        Self {
            size,
            passing,
            seen: seen.map(|seen| Self::of(String::new(), seen).blocks),
            ..Self::of(name.unwrap_or_default(), raw)
        }
    }

    /// Описывали, но не поняли из этого ничего.
    pub fn is_lost(&self) -> bool {
        self.blocks.is_empty() && !self.bad.is_empty()
    }

    /// Чего в описании не понято, короткими словами.
    pub fn skipped(&mut self) -> Option<Say> {
        let parts = std::mem::take(&mut self.bad);
        let short = |part: &String| part.chars().take(40).collect();
        (!parts.is_empty()).then(|| Say::Skipped {
            name: self.name.clone(),
            parts: parts.iter().map(short).collect(),
        })
    }

    /// В описании нет ни одной понятной части.
    pub(super) fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// Описание из одних частей.
    pub(super) fn of(name: String, raw: Value) -> Self {
        let mut plan = Self {
            name,
            ..Self::default()
        };
        for part in many(&raw) {
            read::block(part, &mut plan.blocks, &mut plan.bad);
        }
        plan.blocks.truncate(MOST);
        plan.raw = raw;
        if plan.name.is_empty() {
            plan.name = plan.own_name();
        }
        plan.name = capital(&plan.name);
        plan
    }

    /// Имя окну не дали: оно называется по тому, что в нём главное.
    fn own_name(&self) -> String {
        let named = self.blocks.iter().find_map(|block| match block {
            Block::Head(text) => Some(text.clone()),
            Block::Timer { name, .. } | Block::Count { name, .. } if !name.is_empty() => {
                Some(name.clone())
            }
            _ => None,
        });
        named.unwrap_or_else(|| {
            let first = self.blocks.iter().find(|b| !matches!(b, Block::Text(_)));
            let name = match first {
                None | Some(Block::Note { .. }) => "Листок",
                Some(Block::List { .. }) => "Список",
                Some(Block::Timer { .. }) => "Таймер",
                Some(Block::Watch { .. }) => "Секундомер",
                Some(Block::Clock { .. }) => "Часы",
                Some(Block::Count { .. }) => "Счётчик",
                Some(Block::Bars { .. } | Block::Table { .. } | Block::Number { .. }) => "Числа",
                Some(Block::Picture(_)) => "Рисунок",
                Some(Block::Buttons(_) | Block::Slider { .. } | Block::Choice { .. }) => "Пульт",
                Some(_) => "Окно",
            };
            name.to_owned()
        })
    }
}

/// Имя с большой буквы: «покупки» и «Покупки» это одно окно, и строка его не должна прыгать.
fn capital(name: &str) -> String {
    let mut letters = name.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

/// Размер окна: `[460,560]`, числа могут быть и строками.
fn size(value: &Value) -> Option<[f32; 2]> {
    let [wide, high] = many(value) else {
        return None;
    };
    let side = |value, most| number(value).map(|side| side.clamp(240.0, most) as f32);
    Some([side(wide, 1_600.0)?, side(high, 1_200.0)?])
}
