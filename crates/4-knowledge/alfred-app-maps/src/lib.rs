//! Карты программ: Альфред учит интерфейс программы в фоне и потом действует быстрее, чем
//! по взгляду на экран: горячей клавишей или по известному пути, без обхода дерева.
//!
//! Правила:
//! - только подписи интерфейса; значений полей и содержимого документов в карте нет
//!   по построению (в [`MapNode`] для них нет места);
//! - пассивное обучение только читает окно; меню раскрывает и вкладки листает отдельное
//!   изучение ([`explore_app`]) и только когда хозяин не работает; пункты меню, замеченные в
//!   работе, дописываются тоже ([`observe_merge`]);
//! - фон не крутит таймеров: [`MapScheduler::tick`] зовёт вызывающий, когда решит.

mod error;
mod explore;
mod find;
mod intake;
mod learn;
mod model;
mod passport;
mod scheduler;
mod school;
mod store;
mod study;

pub use alfred_app_commands::PackBook;
pub use error::MapError;
pub use explore::{
    EXPLORE_BUDGET, ExploreReport, ExploreTurn, MIN_IDLE_SECS, explore_app, explore_in_turn,
    may_explore, tabs_allowed,
};
pub use find::MapFinder;
pub use intake::{FileCommand, FileCommands};
pub use learn::{has_documents, learn, merge_explored, observe_merge};
pub use model::{AppMap, MAX_DEPTH, MAX_NODES, MapNode, SNAPSHOT_NODES};
pub use passport::{Ability, AbilityKind, Checked, Passport, Source, harmless, help_files};
pub use scheduler::{AfterExplore, ExploreTick, Foreground, MapScheduler, Tick};
pub use school::{
    DAILY_APPS, DIGEST_MAX_BYTES, Lesson, Personal, School, SchoolReport, build_pack,
    command_labels, command_path, deletes, digest, enter_sends, essentials, exam_path,
    f5_shows_slides, host_privacy, key_closed, lesson_labels, may_capture, may_name, messages_path,
    own_keys_fit, page_privacy, path_privacy, pay_path, private_about, private_app,
    private_app_word, private_host, private_path, private_tab, private_title, secret_app,
    secret_guard, sure_guards, surely_private, teachable, title_guards, turns_document, workplace,
};
pub use store::{MAX_MAP_BYTES, MapStore};

#[cfg(test)]
mod tests;
