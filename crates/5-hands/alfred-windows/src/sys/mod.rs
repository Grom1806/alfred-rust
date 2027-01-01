//! Тонкий слой над Win32. Единственное место в проекте с `unsafe`.

#![allow(unsafe_code)]

mod bg_guard;
mod bound;
mod call_key;
pub(crate) mod capture;
mod coming;
pub(crate) mod console;
pub(crate) mod cred;
mod dpi;
pub(crate) mod draw_io;
pub(crate) mod drive;
mod facts;
mod field_text;
mod focus;
mod glide;
mod hand;
pub(crate) mod how_to_open;
mod load;
mod machine;
mod monitors;
pub(crate) mod office;
pub(crate) mod office_own;
mod other_desktops;
pub(crate) mod pointer;
pub(crate) mod probe_window;
mod process;
pub(crate) mod program_facts;
pub(crate) mod responsive;
mod shell_open;
mod shell_windows;
mod signals;
mod store;
mod system_ops;
pub(crate) mod typelib;
mod uia;
pub(crate) mod wasapi;
mod wgc;
mod windows;

pub(crate) use bound::{bound_memory, die_with_me, die_with_me_alone, give_back_memory};
pub(crate) use call_key::listen as listen_call_key;
pub(crate) use capture::normal_desktop;
pub(crate) use coming::Coming;
pub(crate) use dpi::make_process_dpi_aware;
pub(crate) use facts::line as machine_line;
pub(crate) use focus::watch_foreground;
pub(crate) use hand::{guard, owner_hand, unguard, untouched, watch_hand};
pub(crate) use load::{line as load_line, spent as cpu_spent};
pub(crate) use machine::{
    ac_power, cursor_at, display_required, idle_secs, last_input_tick, lower_thread_priority,
    tick_now,
};
pub(crate) use monitors::{
    aside, has_second, on_second, resize, snap, stand_back, standing, to_named, to_other,
};
pub(crate) use other_desktops::on_other_desktop;
pub(crate) use process::{close_background, descends, is_alive, left_behind, passed_to, pids_of};
pub(crate) use shell_open::{open_url, open_url_in_front, open_url_in_window, open_url_with};
pub(crate) use shell_windows::{explorer_folders, explorer_front, explorer_selected};
pub(crate) use signals::{Listening, installed, listen};
pub(crate) use store::store_programs;
pub(crate) use system_ops::{call_off as call_off_power, run as run_system_op};
pub(crate) use uia::{
    FIND_BUDGET, Uia, UiaFail, drawn_root, draws_itself, explore_window, guarded as tree_guarded,
    live_enabled, set_turn_events, snapshot_stats, truncated,
};

pub(crate) use windows::{
    LaunchFail, Show, bring_to_front, cloaked_windows, command_line, dialogs_of, exe_app,
    exe_description, exe_file, exe_path, exe_version_hint, file_description, foreground_root,
    frame_child_pid, front_dialog, front_window, is_elevated, is_fullscreen, is_iconic, is_private,
    is_shut, is_visible, is_window, is_zoomed, launch, launch_with, post_close, private_at,
    private_in_front, process_aumid, process_memory, send_chord, show, stands_alone,
    system_dialogs, top_level_windows, type_text, window_class, window_title, windows_over,
};
