//! Единственный исполнитель действий.
//!
//! Всё, что Альфред делает по-настоящему, проходит здесь: намерение записывается в журнал
//! до действия, повтор узнаётся по отпечатку, результат проверяется наблюдением, отмену
//! можно подать в любой момент. Исполнитель доверяет, что защита уже решила «можно».

mod after_press;
mod aim;
mod app_cmd;
mod browse;
mod canvas;
mod clock;
mod close_app;
mod config;
mod cursor;
mod draft;
mod drag;
mod executor;
mod explore_app;
mod fakes;
mod found;
mod free_mouse;
mod front;
mod full;
mod hands;
mod hindered;
mod input_home;
mod journal;
mod key;
mod leaving;
mod look_press;
mod map_cache;
mod mastery;
mod numbered;
mod open_app;
mod own_player;
mod own_window;
mod packages;
mod phrase;
mod picture_act;
mod proof;
mod question;
mod ready;
mod resolve;
mod route;
mod route_memory;
mod screen;
mod services;
mod settings;
mod sight_press;
mod still;
mod stood_back;
mod system_hands;
mod tab_close;
mod tab_many;
mod text_edit;
mod twin;
mod ui_ops;
mod video;
mod watch;
mod way_back;
mod window_cmd;
mod world;

pub use after_press::COVERED;
pub use aim::owner_reason;
pub use alfred_domain::RISKY_FOUND;
pub use alfred_domain::{CancelToken, IntentLog};
pub use alfred_health::{Crash, CrashLog, RunError as CrashLogError};
pub use alfred_system::SHORTER;
pub use browse::page_stayed;
pub use canvas::{controls, may_show, objects, see, written};
pub use clock::{Clock, ManualClock, SystemClock, local_line, local_stamp, weekday_name};
pub use config::ExecConfig;
pub use draft::{AS_SAID, DraftOf, names_file};
pub use executor::Executor;
pub use explore_app::ExploreStart;
pub use fakes::{FakeFiles, FakeMemory, FakeTasks, FakeWeb};
pub use front::{HALF_BESIDE, ONLY_ONE};
pub use full::{Alarm, FullAsked, Sign};
pub use hands::{GAME, SENT_BEFORE};
pub use hindered::another_way;
pub use journal::MemoryIntentLog;
pub use leaving::{leave, unfinished};
pub use look_press::{LookPoint, Looker, Pointed};
pub use mastery::MASTERY_FILE;
pub use numbered::Numbered;
pub use open_app::ASKS_FIRST;
pub use own_player::{FakePlayer, NoSound, OwnPlayer, Played};
pub use own_window::{Built, InWindow, OpenWindow, OwnName, OwnWindows, Shown, Unclear};
pub use packages::{FakePackages, OWNER_REMOVES, Offered, PackageFound, PackageHands};
pub use phrase::Phrase;
pub use picture_act::Shot;
pub use proof::{Need, Proven};
pub use screen::asked_file::OnDisk;
pub use screen::chats::ChatsUnread;
pub use screen::document::edits_unnamed;
pub use screen::draft::{DraftPlace, Drafted};
pub use screen::error::FrontError;
pub use screen::letter_press::OpensLetter;
pub use screen::material::ROWS;
pub use screen::page::{
    FormDone, FormEnd, FrontAddress, FrontPage, Halt, KeptUrl, Landed, LongPage, MailCode,
    PageNote, PageRefusal, SignedIn, makes_of_it, names_passwords, points_here, private_site,
    wants_words,
};
pub use screen::paper::{paper_block, paper_cut};
pub use screen::props::read_selected;
pub use screen::sight::OnShot;
pub use screen::stood::{Stood, StoodTold};
pub use screen::{
    SCREEN_CHARS, ScreenBuilt, StaleScreen, WhereNow, from_hand, from_window, one_line,
};
pub use services::{
    ANSWER_CHARS, ActiveTab, Answer, Before, Coming, ComingKind, Detail, DiaryLine, DrawHands,
    Drew, Due, EachDone, EachTold, EachVerb, Fact, FileDone, FileFound, FileHands, FileSeen,
    FilesNear, FilesSorted, FolderNamed, FolderTold, Forgotten, HandsError, MemoryHands, NamedDay,
    Opened, PageAt, PageView, PaperText, PaperUnit, Past, PastDeed, PdfDone, PdfMade, Planned,
    Reminded, ReminderOff, Reread, STILL_LOOKING, SavedAs, Seen, SortCount, Stored, TabList,
    TabsReport, TaskHands, TimersReport, UndoFn, WaitNote, WaitReport, WebHands, Wrote,
    known_by_first_word, named_by_source, named_in, weight,
};
pub use settings::{FakeSettings, SystemSettings, UNDO_DEPTH};
pub use sight_press::FEW_CONTROLS;
pub use system_hands::{FakeSystem, SystemHands};
pub use tab_many::TABS_BESIDE;
pub use text_edit::NO_END;
pub use ui_ops::{list_elements, open_context_menu};
pub use world::{NICKNAME, NO_SOURCE, NOT_PLAIN, NOT_WORDS, Observer, SAVES_NOTHING, STALE};

/// Чужой текст страницы (из `alfred-web`): `Debug` и `Serialize` его не раскрывают.
pub use alfred_web::{ForeignText, is_root, readable_address};
