//! Дело в открытом окне: то, что хозяин сделал бы рукой, а просит словами.
//!
//! ```text
//! {"do":"own","name":"Покупки","deeds":{"tick":"хлеб","add":["сыр","чай"]}}
//! {"do":"own","name":"Чай","deeds":{"of":"таймер","set":"5 мин","go":true}}
//! {"do":"player","deeds":{"move":"right","size":"more"}}
//! ```
//!
//! В окне: `press` (кнопка, строка списка, один из вариантов), `tick`, `untick`, `add`, `remove`,
//! `write`, `clear`, `back` (вернуть убранное), `go`, `reset`, `by`, `set`, `scroll`. С самим окном:
//! `move`, `size`, `low`, `front`, `pin`. `of`: имя или род части, если таких в окне несколько.
//!
//! Пишет это ИИ, поэтому порядок просьб не важен, каждая делается в своё время: сначала убрать, потом
//! дописать, поставить время и только потом пустить. Непонятое не теряется, а называется в ответе.

use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use crate::own::loose::{many, words, yes};

/// Куда прокрутить.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// На экран вверх.
    Up,
    /// На экран вниз.
    Down,
    /// В самое начало.
    Top,
    /// В самый конец.
    Bottom,
}

/// Где на экране встать.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// У края экрана или в углу: по каждой стороне -1 начало, 1 конец, 0 середина, `None` как стоит.
    Edge([Option<i8>; 2]),
    /// На другом экране, на том же месте.
    Other,
    /// На главном экране.
    Main,
    /// На втором экране. Окно уже там: остаётся.
    Second,
}

/// Какого размера быть окну.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// Побольше.
    More,
    /// Поменьше.
    Less,
    /// На весь экран.
    Full,
    /// Как обычно.
    Usual,
}

/// Одно дело.
#[derive(Clone, Debug, PartialEq)]
pub enum Deed {
    /// Показать впереди.
    Front,
    /// Начать сначала.
    Reset,
    /// Вернуть убранное.
    Back,
    /// Очистить; `true`: только отмеченное.
    Clear(bool),
    /// Убрать эту строку.
    Remove(String),
    /// Написать это вместо того, что в листе.
    Write(String),
    /// Дописать.
    Add(String),
    /// Отметить или снять отметку. Пустое имя это всё сразу.
    Tick(String, bool),
    /// Поставить время, число или вариант.
    Set(Value),
    /// Прибавить столько, а с минусом убавить.
    By(Value),
    /// Нажать то, что так называется.
    Press(String),
    /// Пустить или остановить.
    Go(bool),
    /// Прокрутить.
    Scroll(Way),
    /// Сменить размер окна.
    Size(Size),
    /// Подвинуть окно.
    Move(Spot),
    /// Держать поверх остальных или отпустить.
    Pin(bool),
    /// Свернуть.
    Low,
}

/// Чем кончилось одно дело.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Did {
    /// Здесь такого нет.
    No,
    /// Это умеют несколько частей, и о какой речь, неясно.
    Which,
    /// Так и было.
    Same,
    /// Сделано.
    Done,
}

/// Дела одной просьбы.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Deeds {
    /// О какой части речь: её имя или род. Пусто: о той, которая это умеет.
    pub of: String,
    /// Что сделать, по порядку.
    pub all: Vec<Deed>,
    /// Чего в просьбе не понято.
    pub bad: Vec<String>,
}

/// Что вышло из всех дел вместе.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Что-то сменилось. Нет, и ничего не пропало: всё так и было.
    pub changed: bool,
    /// Чего здесь нет или не бывает.
    pub missed: Vec<String>,
}

impl Outcome {
    /// Учесть одно дело.
    pub fn add(&mut self, deed: &Deed, did: Did) {
        match did {
            Did::No => self.missed.push(deed.told()),
            Did::Which => self.missed.push(format!(
                "{}: several parts can, name one in \"of\"",
                deed.told()
            )),
            Did::Same => {}
            Did::Done => self.changed = true,
        }
    }
}

type Reader = fn(&Value) -> Option<Vec<Deed>>;

/// Имена просьб, в том порядке, в каком их делают, и как их ещё называют.
const DEEDS: [(&[&str], Reader); 20] = [
    (&["front", "show", "raise"], |v| Some(on(v, Deed::Front))),
    (&["reset", "restart"], |v| Some(on(v, Deed::Reset))),
    (&["back", "undo", "return"], |v| Some(on(v, Deed::Back))),
    (&["clear"], |v| Some(vec![Deed::Clear(is_done(v))])),
    (&["remove", "delete"], removed),
    (&["write", "text"], |v| Some(vec![Deed::Write(words(v)?)])),
    (&["add", "append"], |v| each(v, Deed::Add)),
    (&["untick", "uncheck"], |v| ticked(v, false)),
    (&["tick", "check", "done"], |v| ticked(v, true)),
    (&["set"], |v| Some(vec![Deed::Set(v.clone())])),
    (&["by"], |v| Some(vec![Deed::By(v.clone())])),
    (&["press", "click", "choose"], |v| each(v, Deed::Press)),
    (&["go", "start", "play"], |v| Some(vec![Deed::Go(goes(v))])),
    (&["stop", "pause"], |v| Some(on(v, Deed::Go(false)))),
    (&["scroll"], |v| Some(vec![Deed::Scroll(way(v)?)])),
    (&["size"], |v| Some(vec![Deed::Size(size(v)?)])),
    (&["move"], |v| Some(vec![Deed::Move(spot(v)?)])),
    (&["pin"], |v| Some(vec![Deed::Pin(yes(v))])),
    (&["low", "minimize"], |v| Some(on(v, Deed::Low))),
    // Имя части читается отдельно; здесь оно только затем, чтобы не считаться непонятым.
    (&["of", "in", "part"], |_| Some(Vec::new())),
];

/// Дело, у которого нет подробностей. `false`: просят как раз не делать.
fn on(value: &Value, deed: Deed) -> Vec<Deed> {
    // «"reset":""» тоже просьба: пустым бывает значение, а не дело.
    let off = matches!(value, Value::Bool(false));
    if off { Vec::new() } else { vec![deed] }
}

/// Каждое имя отдельным делом.
fn each(value: &Value, deed: fn(String) -> Deed) -> Option<Vec<Deed>> {
    let all: Vec<_> = many(value).iter().filter_map(words).map(deed).collect();
    (!all.is_empty()).then_some(all)
}

/// «Всё» вместо имени.
fn is_all(name: &str) -> bool {
    matches!(&*name.to_lowercase(), "all" | "*" | "все" | "всё")
}

/// Речь только об отмеченном.
fn is_done(value: &Value) -> bool {
    value.as_str().is_some_and(|text| {
        let text = text.to_lowercase();
        matches!(&*text, "done" | "ticked" | "checked") || text.starts_with("отмечен")
    })
}

fn removed(value: &Value) -> Option<Vec<Deed>> {
    if is_done(value) {
        return Some(vec![Deed::Clear(true)]);
    }
    if value.as_str().is_some_and(is_all) {
        return Some(vec![Deed::Clear(false)]);
    }
    each(value, Deed::Remove)
}

fn ticked(value: &Value, on: bool) -> Option<Vec<Deed>> {
    if yes(value) && !value.is_string() || value.as_str().is_some_and(is_all) {
        return Some(vec![Deed::Tick(String::new(), on)]);
    }
    let names = many(value).iter().filter_map(words);
    let all: Vec<_> = names.map(|name| Deed::Tick(name, on)).collect();
    (!all.is_empty()).then_some(all)
}

fn goes(value: &Value) -> bool {
    match value.as_str() {
        Some(word) => !matches!(
            &*word.to_lowercase(),
            "false" | "stop" | "pause" | "off" | "no" | "стоп" | "пауза" | "нет"
        ),
        None => yes(value),
    }
}

/// Слова значения по одному: «top left», «верхний правый угол».
fn said(value: &Value) -> Vec<String> {
    let text = words(value).unwrap_or_default().to_lowercase();
    let apart = |c: char| !c.is_alphanumeric();
    let all = text.split(apart).filter(|word| !word.is_empty());
    all.map(str::to_owned).collect()
}

fn way(value: &Value) -> Option<Way> {
    let said = said(value);
    let has = |all: &[&str]| said.iter().any(|word| all.contains(&word.as_str()));
    Some(match () {
        () if has(&["top", "start", "начало"]) => Way::Top,
        () if has(&["bottom", "end", "конец"]) => Way::Bottom,
        () if has(&["up", "вверх", "выше"]) => Way::Up,
        () if has(&["down", "вниз", "ниже"]) => Way::Down,
        () => return None,
    })
}

fn size(value: &Value) -> Option<Size> {
    let said = said(value);
    let has = |all: &[&str]| said.iter().any(|word| all.contains(&word.as_str()));
    Some(match () {
        () if has(&["more", "bigger", "larger", "больше", "побольше"]) => Size::More,
        () if has(&["less", "smaller", "меньше", "поменьше"]) => Size::Less,
        () if has(&["full", "max", "maximize", "maximized", "весь"]) => Size::Full,
        () if has(&["usual", "normal", "restore", "обычный"]) => Size::Usual,
        () => return None,
    })
}

fn spot(value: &Value) -> Option<Spot> {
    let said = said(value);
    let has = |starts: &[&str]| {
        let mut words = said.iter();
        words.any(|word| starts.iter().any(|start| word.starts_with(start)))
    };
    if has(&["main", "first", "primary", "главн", "основн", "перв"]) {
        return Some(Spot::Main);
    }
    if has(&["second", "втор"]) {
        return Some(Spot::Second);
    }
    if has(&["other", "next", "screen", "друг", "экран"]) {
        return Some(Spot::Other);
    }
    let middle = has(&["cent", "middle", "центр", "серед"]);
    let side = |from: &[&str], to: &[&str]| match (has(from), has(to)) {
        (true, _) => Some(-1),
        (_, true) => Some(1),
        _ => middle.then_some(0),
    };
    let at = [
        side(&["left", "лев", "влев"], &["right", "прав", "вправ"]),
        side(
            &["top", "up", "верх", "вверх"],
            &["bottom", "down", "низ", "ниж", "вниз"],
        ),
    ];
    (at != [None, None]).then_some(Spot::Edge(at))
}

impl Way {
    /// Куда прокрутить с места `at`, если на экран помещается `page`, а конец на `far`.
    pub(crate) fn from(self, at: f32, page: f32, far: f32) -> f32 {
        let to = match self {
            Self::Up => at - page * 0.8,
            Self::Down => at + page * 0.8,
            Self::Top => 0.0,
            Self::Bottom => far,
        };
        to.clamp(0.0, far)
    }

    /// Дальше в эту сторону крутить некуда.
    pub(crate) fn is_over(self, at: f32, far: f32) -> bool {
        match self {
            Self::Up | Self::Top => at < 1.0,
            Self::Down | Self::Bottom => at > far - 1.0,
        }
    }
}

impl Deed {
    /// Имя вещи, о которой просят, если её надо найти.
    pub(crate) fn name(&self) -> Option<&str> {
        match self {
            Self::Press(name) | Self::Remove(name) | Self::Tick(name, _) => {
                Some(&**name).filter(|name| !name.is_empty())
            }
            _ => None,
        }
    }

    /// То же дело с вещью, названной точно.
    pub(crate) fn about(&self, name: String) -> Self {
        match self {
            Self::Press(_) => Self::Press(name),
            Self::Remove(_) => Self::Remove(name),
            Self::Tick(_, on) => Self::Tick(name, *on),
            other => other.clone(),
        }
    }

    /// Относится ли дело к самому окну, а не к тому, что в нём.
    pub const fn is_outer(&self) -> bool {
        matches!(
            self,
            Self::Front | Self::Size(_) | Self::Move(_) | Self::Pin(_) | Self::Low
        )
    }

    /// Каким словом его просили и о чём: этим дело называется в ответе.
    fn told(&self) -> String {
        let (word, about) = match self {
            Self::Front => ("front", ""),
            Self::Reset => ("reset", ""),
            Self::Back => ("back", ""),
            Self::Clear(_) => ("clear", ""),
            Self::Remove(name) => ("remove", &**name),
            Self::Write(_) => ("write", ""),
            Self::Add(_) => ("add", ""),
            Self::Tick(name, true) => ("tick", &**name),
            Self::Tick(name, false) => ("untick", &**name),
            Self::Set(value) => return format!("set {value}"),
            Self::By(value) => return format!("by {value}"),
            Self::Press(name) => ("press", &**name),
            Self::Go(_) => ("go", ""),
            Self::Scroll(_) => ("scroll", ""),
            Self::Size(_) => ("size", ""),
            Self::Move(Spot::Edge(_)) => ("move", ""),
            Self::Move(_) => ("move: there is only one screen", ""),
            Self::Pin(_) => ("pin", ""),
            Self::Low => ("low", ""),
        };
        format!("{word} {about}").trim_end().to_owned()
    }
}

impl<'de> Deserialize<'de> for Deeds {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        Map::deserialize(from).map(|line| Self::read(&line))
    }
}

impl Deeds {
    fn read(line: &Map<String, Value>) -> Self {
        let mut deeds = Self::default();
        for (names, read) in DEEDS {
            for (name, value) in line {
                let name = name.trim().to_lowercase();
                if !names.contains(&&*name) || value.is_null() {
                    continue;
                }
                match read(value) {
                    Some(all) if names.contains(&"of") => {
                        deeds.of = words(value).unwrap_or_default();
                        deeds.all.extend(all);
                    }
                    Some(all) => deeds.all.extend(all),
                    None => deeds.bad.push(format!("{name} {value}")),
                }
            }
        }
        let known = |name: &str| {
            let name = name.trim().to_lowercase();
            DEEDS.iter().any(|(names, _)| names.contains(&&*name))
        };
        let strange = line.keys().filter(|name| !known(name)).cloned();
        deeds.bad.extend(strange);
        deeds
    }
}

/// Слова для сравнения: без знаков, больших букв и «ё».
pub(crate) fn plain(text: &str) -> Vec<String> {
    let text = text.to_lowercase().replace('ё', "е");
    let apart = |c: char| !c.is_alphanumeric();
    let all = text.split(apart).filter(|word| !word.is_empty());
    all.map(str::to_owned).collect()
}

/// Одно ли это слово в разных формах: «сметану» и «сметана», «молока» и «молоко».
fn is_same_word(one: &str, other: &str) -> bool {
    let (one, other): (Vec<_>, Vec<_>) = (one.chars().collect(), other.chars().collect());
    let (short, long) = (one.len().min(other.len()), one.len().max(other.len()));
    let common = one.iter().zip(&other).take_while(|(a, b)| a == b).count();
    let tail = if short > 5 { 2 } else { 1 };
    long == common || (short >= 4 && common + tail >= short && long <= common + 3)
}

/// Какое из имён `names` назвали. Сначала то же самое имя, потом то, в котором есть все названные
/// слова. Подходят два разных: не угадываем.
pub(crate) fn pick<'a>(asked: &str, names: impl Iterator<Item = &'a str> + Clone) -> Option<usize> {
    let asked = plain(asked);
    if asked.is_empty() {
        return None;
    }
    if let Some(at) = names.clone().position(|name| plain(name) == asked) {
        return Some(at);
    }
    let has = |name: &str| {
        let name = plain(name);
        let is_here = |word: &String| name.iter().any(|other| is_same_word(word, other));
        asked.iter().all(is_here)
    };
    let mut near = names.enumerate().filter(|(_, name)| has(name));
    match (near.next(), near.next()) {
        (Some((at, _)), None) => Some(at),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(line: Value) -> Deeds {
        serde_json::from_value(line).unwrap()
    }

    #[test]
    fn deeds_are_done_in_their_own_order_however_they_are_written() {
        let deeds = read(json!({"go": true, "set": "5 мин", "of": "Чай"}));
        assert_eq!(deeds.of, "Чай");
        assert_eq!(deeds.all, [Deed::Set(json!("5 мин")), Deed::Go(true)]);
        let deeds = read(json!({"tick": "хлеб", "add": ["хлеб", "чай"], "remove": "сыр"}));
        let name = |name: &str| name.to_owned();
        assert_eq!(
            deeds.all,
            [
                Deed::Remove(name("сыр")),
                Deed::Add(name("хлеб")),
                Deed::Add(name("чай")),
                Deed::Tick(name("хлеб"), true),
            ]
        );
        let deeds = read(json!({"pause": true, "Move": "верхний правый угол", "size": "bigger"}));
        let corner = Deed::Move(Spot::Edge([Some(1), Some(-1)]));
        assert_eq!(deeds.all, [Deed::Go(false), Deed::Size(Size::More), corner]);
        let deeds = read(json!({"tick": "все", "remove": "done", "move": "other screen"}));
        assert_eq!(
            deeds.all,
            [
                Deed::Clear(true),
                Deed::Tick(String::new(), true),
                Deed::Move(Spot::Other)
            ]
        );
        let deeds = read(json!({"dance": 1, "move": "куда-нибудь", "low": false}));
        assert_eq!(deeds.all, []);
        assert_eq!(deeds.bad, ["move \"куда-нибудь\"", "dance"]);
    }

    #[test]
    fn a_thing_is_found_by_its_words_but_never_guessed() {
        let names = ["Хлеб", "Молоко 3,2%", "Сметана", "Молоко топлёное", "Сыр"];
        let pick = |asked| pick(asked, names.into_iter());
        assert_eq!(pick("хлеб"), Some(0));
        assert_eq!(pick("сметану"), Some(2));
        assert_eq!(pick("топленое молоко"), Some(3));
        // Молока два, а «хлебушек» и «сырники» это другое.
        for unknown in ["молоко", "хлебушек", "сырники", "чай", ""] {
            assert_eq!(pick(unknown), None, "{unknown}");
        }
    }
}
