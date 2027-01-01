//! Строки, которыми Альфред говорит с окнами, и что окна отвечают. Одна строка это один JSON.
//!
//! ```text
//! {"open":"player","section":"Нашиды","play":true}
//! {"open":"player","find":"о терпении","play":true}
//! {"player":"pause"}            play, pause, flip, next, back, star, unstar
//! {"player":{"by":-15}}         seek, by, speed, volume, sleep (секунды, 0 не спать)
//! {"player":"sleep-at-end"}
//! {"open":"code","place":"github.com","left":60,"rows":[{"from":"GitHub","ago":12,"code":"123456"}]}
//! {"open":"mine","known":{"city":"Берлин"},"unread":["phone"]}
//! {"mine":{"kept":"city"}}      kept, gone; {"mine":{"refused":"phone","why":"слишком длинно"}}
//! {"open":"own","name":"Покупки","blocks":[{"list":["хлеб","молоко"]}]}
//! {"open":"ring","what":"alarm","at":"8:00","text":"принять таблетки"}   звенит; what: alarm, timer
//! {"look":"player","set":{"face":"wave","tone":"dark"}}
//! {"look":"own","name":"Покупки","reset":true}
//! {"do":"own","name":"Покупки","deeds":{"tick":"хлеб"}}     все дела в `deed.rs`
//! {"do":"player","deeds":{"press":"Лекции","move":"right"}}
//! {"close":"player"}            all закрывает все окна
//! ```
//!
//! В ответ: `{"opened":"player"}`, `{"closed":"player"}`, `{"dressed":"player"}` (вид сменился), а о
//! своём окне вместо `"player"` стоит `{"own":"Покупки"}`; `{"playing":{…}}`, `"paused"`, `"ended"`,
//! `{"none":"что не нашлось"}`, `{"mute":"file"}` (просили играть, а файл не открылся; `"speakers"`:
//! нет ни колонок, ни наушников), `{"put":0}` (вставить код из этой строки),
//! `{"keep":{"part":"city","text":"…"}}`, `{"forget":"city"}`, `{"ask":"фраза с кнопки"}`,
//! `{"rang":"Чай"}` (вышло время таймера), `"heard"` (хозяин отозвался на звонок, и его пора гасить),
//! `{"skipped":{"name":"Покупки","parts":["graph"]}}` (чего в описании не понято),
//! `{"inside":{"name":"Покупки","blocks":[…]}}` (что в своём окне сейчас), `{"bad":"почему строка не
//! понята"}`. Код и данные хозяина ни в `bad`, ни в журнал не попадают. `skipped`, `inside` и `listed`
//! приходят раньше `opened` и `did`.
//!
//! Звук звонка играет сам Альфред. `{"close":"ring"}` значит, что звонок погашен, и таймер в своём окне
//! тоже успокаивается. Со словом `"missed":true` карточка говорит, что никто не отозвался. На `"here":true`
//! (звенит таймер своего окна) вместо карточки выходит вперёд само окно, и за `opened` сразу идёт `closed`.
//!
//! Дела сделаны: `{"did":{"window":{"own":"Покупки"},"changed":true,"missed":["press старт"],
//! "asks":["фраза кнопки"]}}`. Ни `changed`, ни `missed`: всё так и было. Окна нет: `closed` вместо
//! `did`. В `code`, `mine` и `ring` словами не лезут, там ответ `bad`. Что видно в плеере, когда сменилось:
//! `{"listed":{"title":"что стоит","on":true,"section":"Лекции","rows":["…"]}}`, где `section` это
//! открытый раздел или «Дальше», а `rows` первые строки под ним. Хозяин вошёл в окно, и клавиатура
//! у него: `{"front":{"own":"Покупки"}}`, `{"front":"player"}`; вышел: `{"front":null}`. О личных окнах
//! `front` молчит.

use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::code::Card;
use crate::deed::Deeds;
use crate::hidden::Hidden;
use crate::look::Look;
use crate::mine::{Answer, Known, Part};
use crate::own::Plan;
use crate::player::{Do, Sleep, Wish};
use crate::ring;
use crate::shelf::Shown;

/// Какое окно.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Плеер.
    Player,
    /// Код из почты.
    Code,
    /// «Мои данные».
    Mine,
    /// Своё окно по просьбе хозяина. Их может быть несколько, различаются именем.
    Own,
    /// Звонок будильника или таймера.
    Ring,
}

/// О каком окне ответ.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Which {
    /// Плеер.
    Player,
    /// Код из почты.
    Code,
    /// «Мои данные».
    Mine,
    /// Своё окно с этим именем.
    Own(String),
    /// Звонок.
    Ring,
}

/// Почему просили играть, а звука нет.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mute {
    /// Файл не открылся или испорчен.
    File,
    /// Нет ни колонок, ни наушников.
    Speakers,
}

impl Kind {
    /// То же окно в ответе.
    pub fn named(self, name: &str) -> Which {
        match self {
            Self::Player => Which::Player,
            Self::Code => Which::Code,
            Self::Mine => Which::Mine,
            Self::Own => Which::Own(name.to_owned()),
            Self::Ring => Which::Ring,
        }
    }

    /// Лежит ли в просьбах к этому окну то, что видит только хозяин.
    pub(crate) const fn is_private(self) -> bool {
        matches!(self, Self::Code | Self::Mine | Self::Ring)
    }
}

/// С чем открыть окно.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "open", rename_all = "lowercase")]
pub enum Open {
    /// Плеер.
    Player(#[serde(deserialize_with = "wish")] Wish),
    /// Код из почты.
    Code(Card),
    /// «Мои данные».
    Mine(Known),
    /// Своё окно.
    Own(Plan),
    /// Звонок.
    Ring(ring::Card),
}

impl Open {
    /// Какое это окно.
    pub const fn kind(&self) -> Kind {
        match self {
            Self::Player(_) => Kind::Player,
            Self::Code(_) => Kind::Code,
            Self::Mine(_) => Kind::Mine,
            Self::Own(_) => Kind::Own,
            Self::Ring(_) => Kind::Ring,
        }
    }

    /// Имя среди окон одного рода.
    pub fn name(&self) -> &str {
        match self {
            Self::Own(plan) => &plan.name,
            _ => "",
        }
    }
}

/// Просьба Альфреда.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    /// Открыть окно или вывести открытое вперёд.
    Open(Open),
    /// Сказать что-то плееру.
    Player(Do),
    /// Ответ окну «Мои данные».
    Mine(Answer),
    /// Сменить вид окна с этим именем; `None`: вернуть обычный.
    Look(Kind, String, Option<Look>),
    /// Сделать в окне с этим именем то, что хозяин сделал бы рукой.
    Do(Kind, String, Deeds),
    /// Закрыть окно с этим именем; без имени все такие, без рода все.
    Close(Option<Kind>, String),
}

/// Что окна говорят Альфреду.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Say {
    /// Окно на экране.
    Opened(Which),
    /// Окно закрыто.
    Closed(Which),
    /// Вид окна сменился.
    Dressed(Which),
    /// Играет эта запись: звук уже слышен.
    Playing {
        /// Название.
        title: String,
        /// Кто читает.
        author: String,
        /// Раздел.
        section: String,
        /// Длина в секундах, ноль, пока неизвестна.
        secs: f32,
    },
    /// Звук остановлен.
    Paused,
    /// Записи кончились.
    Ended,
    /// Такого на полке нет.
    None(String),
    /// Просили играть, а звука нет.
    Mute(Mute),
    /// Открытый плеер подкручен. `false`: отметить нечего, ни одна запись не выбрана.
    Turned(bool),
    /// Хозяин нажал «Вставить» у этой строки.
    Put(usize),
    /// Хозяин вписал данное.
    Keep {
        /// Какое.
        part: Part,
        /// Что вписал.
        text: Hidden,
    },
    /// Хозяин попросил забыть данное.
    Forget(Part),
    /// Нажата кнопка своего окна: это фраза, как если бы хозяин её сказал.
    Ask(String),
    /// В своём окне вышло время таймера с этим именем.
    Rang(String),
    /// Хозяин отозвался на звонок: нажал «Стоп» или занялся окном, в котором звенит.
    Heard,
    /// Чего в описании своего окна не понято. Остальное на экране.
    Skipped {
        /// Имя окна.
        name: String,
        /// Незнакомые или пустые части.
        parts: Vec<String>,
    },
    /// Что в своём окне сейчас, вместе со сделанным хозяином.
    Inside {
        /// Имя окна.
        name: String,
        /// Части в том виде, в каком их присылают.
        blocks: Value,
    },
    /// Чем кончились дела словами.
    Did {
        /// В каком окне.
        window: Which,
        /// Что-то сменилось. Нет, и ничего не пропало: всё так и было.
        changed: bool,
        /// Чего в окне нет или не бывает.
        missed: Vec<String>,
        /// Фразы нажатых кнопок: их хозяин просил, как если бы сказал сам.
        asks: Vec<String>,
    },
    /// В каком окне хозяин сейчас пишет; `None`: ни в каком из этих.
    Front(Option<Which>),
    /// Что видно в плеере.
    Listed(Value),
    /// Строка не понята.
    Bad(String),
}

/// Почему строка не понята.
#[derive(Debug, thiserror::Error)]
pub enum LineError {
    /// Это не JSON. Самой строки в ошибке нет: в ней мог быть код.
    #[error("это не просьба, знак {0}")]
    Form(usize),
    /// В просьбе незнакомое поле или не то значение.
    #[error("{0}")]
    Field(String),
    /// То же в строке для личного окна: что в ней было, не говорим.
    #[error("просьба к личному окну не понята")]
    Private,
    /// В строке ничего не просят.
    #[error("в строке нет просьбы")]
    Empty,
    /// Такого слова плеер не знает.
    #[error("плеер не знает «{0}»")]
    Word(String),
}

/// О чём строка: по одному слову видно, как читать остальное.
#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
struct About {
    open: Option<Kind>,
    player: Option<IgnoredAny>,
    mine: Option<IgnoredAny>,
    look: Option<Kind>,
    #[serde(rename = "do")]
    deeds: Option<Kind>,
    close: Option<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
#[derive(Default)]
struct WishLine {
    section: Option<String>,
    find: String,
    play: bool,
}

fn wish<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Wish, D::Error> {
    let line = WishLine::deserialize(from)?;
    Ok(Wish {
        shown: line.section.as_deref().and_then(Shown::named),
        find: line.find,
        play: line.play,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlayerLine {
    player: Told,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Told {
    Word(String),
    Number(Number),
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
enum Number {
    Seek(f32),
    By(f32),
    Speed(f32),
    Volume(f32),
    Sleep(f32),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MineLine {
    mine: Answer,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LookLine {
    look: Kind,
    #[serde(default)]
    name: String,
    set: Option<Look>,
    #[serde(default)]
    reset: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DoLine {
    #[serde(rename = "do")]
    kind: Kind,
    #[serde(default)]
    name: String,
    deeds: Deeds,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CloseLine {
    close: Shut,
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Shut {
    All,
    #[serde(untagged)]
    One(Kind),
}

/// Прочитать строку.
///
/// # Errors
/// Строка не понята; в ошибке нет ничего личного.
pub fn read(line: &str) -> Result<Order, LineError> {
    fn whole<'a, T: Deserialize<'a>>(line: &'a str) -> Result<T, LineError> {
        serde_json::from_str(line).map_err(|why| LineError::Field(why.to_string()))
    }
    let about: About = serde_json::from_str(line).map_err(|why| LineError::Form(why.column()))?;
    if let Some(kind) = about.open {
        let open = whole(line).map(Order::Open);
        return open.map_err(|why| {
            if kind.is_private() {
                LineError::Private
            } else {
                why
            }
        });
    }
    if about.player.is_some() {
        return whole(line).and_then(|line: PlayerLine| told(line.player));
    }
    if about.mine.is_some() {
        let line: Result<MineLine, _> = whole(line);
        return line
            .map(|line| Order::Mine(line.mine))
            .map_err(|_| LineError::Private);
    }
    if about.look.is_some() {
        let line: LookLine = whole(line)?;
        let set = line.set.filter(|_| !line.reset);
        return Ok(Order::Look(line.look, line.name, set));
    }
    if let Some(kind) = about.deeds {
        // Туда, где лежат код и данные хозяина, руки Альфреда не достают никогда.
        if kind.is_private() {
            return Err(LineError::Private);
        }
        // Место ошибки, а не она сама: в делах лежат слова хозяина.
        let line: Result<DoLine, _> = serde_json::from_str(line);
        return line
            .map(|line| Order::Do(line.kind, line.name, line.deeds))
            .map_err(|why| LineError::Form(why.column()));
    }
    if about.close.is_some() {
        let line: CloseLine = whole(line)?;
        let kind = match line.close {
            Shut::All => None,
            Shut::One(kind) => Some(kind),
        };
        return Ok(Order::Close(kind, line.name));
    }
    Err(LineError::Empty)
}

fn told(told: Told) -> Result<Order, LineError> {
    Ok(Order::Player(match told {
        Told::Word(word) => named(&word).ok_or(LineError::Word(word))?,
        Told::Number(number) => match number {
            Number::Seek(at) => Do::Seek(at),
            Number::By(secs) => Do::By(secs),
            Number::Speed(speed) => Do::Speed(speed),
            Number::Volume(volume) => Do::Volume(volume),
            Number::Sleep(secs) if secs > 0.0 => Do::Sleep(Sleep::After(secs)),
            Number::Sleep(_) => Do::Sleep(Sleep::Off),
        },
    }))
}

fn named(word: &str) -> Option<Do> {
    Some(match word {
        "play" => Do::Play,
        "pause" => Do::Pause,
        "flip" => Do::Flip,
        "next" => Do::Next,
        "back" => Do::Back,
        "star" => Do::Star(true),
        "unstar" => Do::Star(false),
        "sleep-at-end" => Do::Sleep(Sleep::AtEnd),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_of_the_page_above_is_understood() {
        let good = [
            r#"{"open":"player","section":"Нашиды","play":true}"#,
            r#"{"open":"player","find":"о терпении","play":true}"#,
            r#"{"player":"pause"}"#,
            r#"{"player":{"by":-15}}"#,
            r#"{"player":"sleep-at-end"}"#,
            r#"{"open":"code","place":"github.com","left":60,"rows":[{"from":"GitHub","ago":12,"code":"123456"}]}"#,
            r#"{"open":"mine","known":{"city":"Берлин"},"unread":["phone"]}"#,
            r#"{"mine":{"kept":"city"}}"#,
            r#"{"mine":{"refused":"phone","why":"слишком длинно"}}"#,
            r#"{"open":"own","name":"Покупки","blocks":[{"list":["хлеб","молоко"]}]}"#,
            r#"{"open":"ring","what":"alarm","at":"8:00","text":"принять таблетки"}"#,
            r#"{"open":"ring","what":"timer","at":"14:35","text":"Чай","here":true,"missed":true}"#,
            r#"{"close":"ring"}"#,
            r#"{"look":"player","set":{"face":"wave","tone":"dark"}}"#,
            r#"{"look":"own","name":"Покупки","reset":true}"#,
            r#"{"do":"own","name":"Покупки","deeds":{"tick":"хлеб"}}"#,
            r#"{"do":"player","deeds":{"press":"Лекции","move":"right"}}"#,
            r#"{"close":"player"}"#,
            r#"{"close":"all"}"#,
        ];
        for line in good {
            assert!(read(line).is_ok(), "{line}: {:?}", read(line));
        }
        for line in ["{}", "привет", r#"{"player":"спеть"}"#, r#"{"раз":1}"#] {
            assert!(read(line).is_err(), "{line}");
        }
        let said = serde_json::to_string(&Say::None("о дожде".to_owned())).unwrap();
        assert_eq!(said, r#"{"none":"о дожде"}"#);
        assert_eq!(serde_json::to_string(&Say::Paused).unwrap(), r#""paused""#);
        assert_eq!(serde_json::to_string(&Say::Heard).unwrap(), r#""heard""#);
        let did = Say::Did {
            window: Kind::Own.named("Чай"),
            changed: true,
            missed: vec!["press старт".to_owned()],
            asks: Vec::new(),
        };
        let news = [did, Say::Front(Some(Which::Player)), Say::Front(None)];
        let said = news.map(|say| serde_json::to_string(&say).unwrap());
        assert_eq!(
            said,
            [
                r#"{"did":{"window":{"own":"Чай"},"changed":true,"missed":["press старт"],"asks":[]}}"#,
                r#"{"front":"player"}"#,
                r#"{"front":null}"#,
            ]
        );
    }

    #[test]
    fn hands_never_reach_a_private_window_and_errors_keep_the_words() {
        for kind in ["code", "mine", "ring"] {
            let line = format!(r#"{{"do":"{kind}","deeds":{{"press":"Вставить"}}}}"#);
            assert!(matches!(read(&line), Err(LineError::Private)), "{line}");
        }
        for line in [
            r#"{"do":"own","name":"Письма","deeds":"рассвет"}"#,
            r#"{"do":"own","name":["рассвет"],"deeds":{}}"#,
            r#"{"do":"own","рассвет":1,"deeds":{}}"#,
        ] {
            let why = read(line).unwrap_err();
            let said = format!("{why} {why:?}");
            assert!(!said.contains("рассвет"), "{said}");
        }
    }

    #[test]
    fn a_broken_line_with_a_code_does_not_repeat_the_code() {
        let bad = [
            r#"{"open":"code","rows":[{"from":"x","code":"918273","tail":1}]}"#,
            r#"{"open":"code","left":"918273","rows":[]}"#,
            r#"{"open":"mine","known":{"918273":"x"}}"#,
            r#"{"open":"ring","what":"alarm","text":"918273","who":1}"#,
            r#"{"mine":{"kept":"918273"}}"#,
            r#""918273""#,
            r#"{"open":"code","rows":[{"code":"918273"#,
        ];
        for line in bad {
            let why = read(line).unwrap_err();
            let said = format!("{why} {why:?}");
            assert!(!said.contains("918273"), "{said}");
        }
        let card = read(r#"{"open":"code","rows":[{"from":"x","code":"918273"}]}"#).unwrap();
        assert!(!format!("{card:?}").contains("918273"));
    }
}
