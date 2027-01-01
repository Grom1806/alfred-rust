//! Типы предметной области Альфреда.
//!
//! Крейт не делает ввода-вывода и не знает ни о Windows, ни о моделях, ни о звуке.
//! Всё, что здесь лежит, — словарь, на котором говорят остальные крейты:
//! ход ([`TurnId`]), просьба о действии ([`ActionRequest`]), решение защиты
//! ([`PolicyDecision`]), итог ([`ActionOutcome`]) и события хода ([`TurnEvent`]).

mod action;
mod app;
mod browser;
mod cancel;
mod easel;
mod event;
mod ids;
mod intent_log;
mod key;
mod load;
mod origin;
mod outcome;
mod package;
mod pane;
mod player;
mod policy;
mod remind_day;
mod safety;
mod setting;
mod system_op;
mod target;
mod timers;
mod wait;
mod web;
mod window;

pub use action::{
    ActionKind, ActionRequest, AppCmd, BinSet, DRAG_POINTS, Day, EachRule, EachWork, Fingerprint,
    FolderAsk, FrontOp, Held, MouseAct, MouseDo, NewFile, PdfOp, Period, RISKY_FOUND,
    Reversibility, SheetPoint, TextEdit, ValueSpec, command_risk, deed_risk, deletes,
    found_on_site, found_risk, kept_out, site_risk, starts_word, submits,
};
pub use app::AppId;
pub use browser::is_browser;
pub use cancel::CancelToken;
pub use easel::is_easel;
pub use event::{
    BrainDownCode, CheckCode, EndedBy, JudgeCode, NotUnderstoodCause, Rung, Stage, TurnEvent,
};
pub use ids::{ActionId, IdGen, TurnId};
pub use intent_log::IntentLog;
pub use key::PlanKey;
pub use load::LoadReport;
pub use origin::{Channel, Origin};
pub use outcome::{ActionOutcome, Evidence, FailReason, Proof};
pub use package::{KEPT, PackSource, Package};
pub use pane::{Pane, PaneOp};
pub use player::{PlayerOp, PlayerTurn, Shelf};
pub use policy::{DenyReason, PolicyDecision, ProtectionLevel};
pub use remind_day::{RemindDay, WhichWeek};
pub use safety::{Guard, Safety, Stand};
pub use setting::{
    BRIGHTNESS_STEP, CURSOR_STEP, MOUSE_STEP, Seek, SettingCmd, SoundOut, TEXT_STEP, VOLUME_STEP,
};
pub use system_op::{SettingsPage, SystemOp};
pub use target::Target;
pub use timers::{ALARM, TimersOp, WatchOp};
pub use wait::{WaitOp, WaitPick, WaitPlan, WaitThen, WaitUntil};
pub use web::{
    PAGE_MARK, ResultPick, SITE_MARK, TabPlace, TabSide, TableOp, WalkOp, WebAppOp, WebBrowser,
    WebEngine, WebScroll, WebTabOp,
};
pub use window::{LaunchRef, WindowCmd, WindowRef, WindowState};
