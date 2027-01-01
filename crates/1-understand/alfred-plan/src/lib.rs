//! План по строкам: мозг отвечает по одной команде в строке, каждая строка
//! исполняется, как только дописана, пока мозг пишет следующую.
//!
//! Крейт чистый: без ввода-вывода и без исполнителя. [`LineSplitter`] режет поток
//! кусков на строки, [`parse_line`] превращает строку в [`PlanLine`], [`PROTOCOL`]
//! объясняет модели формат.

mod design;
mod draw;
mod each;
mod line;
mod notation;
mod office;
mod own;
mod own_player;
mod own_window;
mod picture;
mod protocol;
mod refs;
mod several;
mod show;
mod splitter;
mod talk;
mod world;

pub use design::{DESIGN_EXAMPLE, design_system, design_user};
pub use draw::{
    DRAW_MAX_KB, draw_system, draw_user, scene_review_system, scene_review_user, scene_system,
};
pub use line::{MAX_WAIT_SECS, PlanLine, app_for, is_command, parse_line, thinks_aloud};
pub use notation::{lost_word, plain_line};
pub use office::{
    OFFICE_ANSWER_ALONE, OFFICE_ONLY_PART, OFFICE_SAVE_ALONE, carries_deck, deck_check_system,
    deck_check_user, office_covered, office_early_user, office_example, office_fresh_user,
    office_his_words, office_source, office_system, office_user, open_context,
};
pub use own::{OWN_PROTOCOL, OwnSkill};
pub use own_window::{WINDOW_DEEDS, WINDOW_PROTOCOL};
pub use picture::PICTURE_PROTOCOL;
pub use protocol::PROTOCOL;
pub use refs::{StaleRef, substitute_refs};
pub use show::{SHOW_PROTOCOL, ShowLine, ShowReader, may_explain, orders, show_system, wonders};
pub use splitter::{CUT, LineSplitter, MAX_LINE_CHARS};
pub use talk::{TALK_PROTOCOL, TALK_SYSTEM, TalkLine, TalkReader, TalkSaid};
