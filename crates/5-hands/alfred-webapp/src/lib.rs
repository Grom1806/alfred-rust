//! Веб-платформы и панели управления: как Альфред осваивает любой незнакомый сайт общим способом.
//!
//! В логике нет ни одного имени сайта. Платформы (`WordPress`, `Shopify`, конструкторы сайтов)
//! лежат в данных, а всё остальное берётся из устройства страницы: форма, таблица, меню,
//! уведомление. Страница читается одним скриптом ([`probe`]), по её виду ([`kinds`]) и смыслу
//! подписей ([`vocab`]) строится карта сайта ([`explore`], [`site`]), а умения (заполнить форму,
//! создать запись) пробуются на учебной площадке с оценкой по результату и записываются в общую
//! книгу мастерства. Чужие сайты читаются только по слову хозяина, меняются никогда.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::assert_is_empty))]

pub mod act;
pub mod brief;
pub mod drill;
pub mod explore;
pub mod guard;
pub mod hands;
pub mod kinds;
pub mod learn;
pub mod model;
pub mod platform;
pub mod probe;
pub mod recipe;
pub mod site;
pub mod tables;
pub mod view;
pub mod vocab;
pub mod walk;

pub use brief::brief;
pub use explore::{Budget, Refusal, Watch, explore, explore_with};
pub use guard::{Guard, Reach, host_of};
pub use hands::{Done, Hands, Miss};
pub use kinds::{Kind, kind_of, template_key};
pub use learn::{FORM_SKILL, Lesson, Report, app_name, best_way, learn_site, mastered, skill_for};
pub use model::Page;
pub use platform::{Platform, Platforms};
pub use recipe::Way;
pub use site::{Site, SiteBook};
