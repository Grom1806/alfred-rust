//! Мастерство: как Альфред учится любой программе.
//!
//! Программа по имени нигде не упоминается. Из карты её окна видно, что она умеет ([`traits`]),
//! отсюда набор умений для учёбы ([`skill`]). Каждое умение он пробует несколькими способами на
//! своём чистом листе, итог читает и оценивает числом ([`practice`]), а лучший способ и границы
//! («здесь не выходит») запоминает по программе и её версии ([`book`]).
//!
//! В настоящей программе способы придумывает мозг по подписям карты, а годность решает проба
//! ([`lesson`]).
//!
//! Кроме уроков есть опыт настоящей работы ([`trail`]) и правила учёбы без хозяина ([`solo`]).
//!
//! Крейт чистый: ни окон, ни мыши, ни мозга. Пробу проводит вызывающий через [`Drill`] или
//! [`Sheet`].

mod ask;
pub mod book;
pub mod brief;
mod cause;
pub mod channel;
pub mod concept;
mod file;
pub mod kin;
pub mod lesson;
pub mod obstacle;
pub mod practice;
pub mod sheet;
pub mod skill;
pub mod solo;
pub mod tasks;
pub mod trail;
mod wait;
pub mod zero;

pub use ask::may_know;
pub use book::{Book, Key, Level, Record};
pub use cause::{Cause, summary};
pub use concept::{Concept, Lexicon, find};
pub use lesson::{Lesson, Miss, Noise, Picture, Sheet, Steps, WAYS_SYSTEM, parse_ways, ways_user};
pub use practice::{Budget, Drill, Learned, Trial, practice, twice};
pub use sheet::{
    BACK_TRIES, Back, NOT_BACK, Passed, SheetName, document_tabs, names_file, only_ok, only_typed,
    probe_part, way_back, whole_document,
};
pub use skill::{
    Expect, SKILLS, Skill, Trait, curriculum, has_sheet, same_number, teaches, traits,
};
pub use solo::{Diary, Machine, SOLO_IDLE, SoloEnd, may_continue, may_practise};
pub use trail::Trails;
pub use wait::{POLL, steady};
pub use zero::{remember, zero_round, zero_round_with};
