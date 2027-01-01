//! Окно двигают и растягивают словами. Делает это то же, что рука, но клавиатура остаётся там, где
//! хозяин сейчас пишет.

use std::mem::size_of;

use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, HWND_NOTOPMOST, HWND_TOPMOST,
    MONITORINFOF_PRIMARY, SW_MAXIMIZE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SetForegroundWindow, SetWindowPos, ShowWindow, WS_EX_TOPMOST,
};
use windows::core::BOOL;

use super::answer;
use super::window::{Window, Work};
use crate::body::Manner;
use crate::deed::{Did, Size, Spot};
use crate::spot::{Place, across, around, aside};

/// Во сколько раз окно больше или меньше после одной просьбы.
const STEP: f32 = 1.25;

impl Work {
    fn room(&self) -> Place {
        let ([x, y], [wide, high]) = (self.at, self.size);
        [x, y, wide, high]
    }
}

impl Window {
    /// Хозяин сейчас в этом окне.
    pub(crate) fn is_front(&self) -> bool {
        // SAFETY: только спрашивает; окна впереди может и не быть.
        unsafe { GetForegroundWindow() == self.handle() }
    }

    /// Держится поверх остальных.
    pub(crate) fn is_pinned(&self) -> bool {
        // SAFETY: окно своё и живо.
        let style = unsafe { GetWindowLongPtrW(self.handle(), GWL_EXSTYLE) };
        style as u32 & WS_EX_TOPMOST.0 != 0
    }

    /// Держать поверх остальных или отпустить.
    pub(crate) fn pin(&self, on: bool) -> Did {
        if self.is_pinned() == on {
            return Did::Same;
        }
        if on && self.is_low() {
            // Свёрнутого окна поверх остальных никто не увидит.
            self.lift();
        }
        let level = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
        let still = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        // SAFETY: окно своё и живо.
        let _ = unsafe { SetWindowPos(self.handle(), Some(level), 0, 0, 0, 0, still) };
        Did::Done
    }

    /// Сменить размер. Окно растёт и сжимается вокруг своей середины, у края экрана от этого края.
    pub(crate) fn resize(&self, size: Size, manner: &Manner) -> Did {
        let is_wide = self.is_wide();
        match size {
            // Больше всего экрана не бывает.
            Size::Full | Size::More if is_wide => return Did::Same,
            Size::Full => {
                self.spread();
                return Did::Done;
            }
            // Меньше развёрнутого это размер, который был до того.
            Size::Less if is_wide => {
                self.show();
                return Did::Done;
            }
            Size::Usual if is_wide => self.show(),
            _ => {}
        }
        let (own, work) = (self.place(), Work::of(self.screen()));
        let points = |size: [f32; 2]| size.map(|side| (side * work.scale).round() as i32);
        let by = |more: f32| [own[2], own[3]].map(|side| (side as f32 * more).round() as i32);
        let to = match size {
            Size::More => by(STEP),
            Size::Less => by(1.0 / STEP),
            Size::Full | Size::Usual => points(manner.size),
        };
        let least = points(manner.least);
        let to = [0, 1].map(|n| to[n].max(least[n]));
        let to = around(own, to, work.room(), work.gap());
        if to == own && !is_wide {
            return Did::Same;
        }
        self.stand(to);
        Did::Done
    }

    /// Подвинуть к краю, в угол, в центр или на другой экран.
    pub(crate) fn shift(&self, to: Spot) -> Did {
        let Spot::Edge(to) = to else {
            return self.hop(to);
        };
        // У развёрнутого окна нет места, которое можно сменить.
        let is_wide = self.is_wide();
        if is_wide {
            self.show();
        }
        let (own, work) = (self.place(), Work::of(self.screen()));
        let [x, y] = aside(own, to, work.room(), work.gap());
        let to = [x, y, own[2], own[3]];
        if to == own && !is_wide {
            return Did::Same;
        }
        self.stand(to);
        Did::Done
    }

    /// Перейти на другой экран, на то же место.
    fn hop(&self, to: Spot) -> Did {
        let (all, here) = (screens(), self.screen());
        if all.len() < 2 {
            return Did::No;
        }
        let at = all.iter().position(|(screen, _)| *screen == here);
        let is_main = at.and_then(|at| all.get(at)).is_some_and(|(_, main)| *main);
        let next = match to {
            Spot::Main => all.iter().find(|(_, main)| *main),
            Spot::Second if !is_main => return Did::Same,
            Spot::Second => all.iter().find(|(_, main)| !main),
            _ => all.get((at.unwrap_or(0) + 1) % all.len()),
        };
        let Some((there, _)) = next else {
            return Did::No;
        };
        if *there == here {
            return Did::Same;
        }
        let is_wide = self.is_wide();
        if is_wide {
            self.show();
        }
        let (from, work) = (Work::of(here), Work::of(*there));
        let zoom = work.scale / from.scale;
        let to = across(self.place(), from.room(), work.room(), zoom);
        self.stand(to);
        // На экране с другим масштабом Windows растягивает окно сама, поэтому размер ставится снова.
        self.stand(to);
        if is_wide {
            self.spread();
        }
        Did::Done
    }

    /// Развернуть. Если Windows всё же отдала окну клавиатуру, она возвращается туда, где была.
    fn spread(&self) {
        // SAFETY: окна впереди может и не быть.
        let was = unsafe { GetForegroundWindow() };
        answer::quietly(|| {
            // SAFETY: окно своё и живо.
            let _ = unsafe { ShowWindow(self.handle(), SW_MAXIMIZE) };
        });
        if was != self.handle() && self.is_front() {
            // SAFETY: прежнее окно могло и закрыться, тогда Windows просто откажет.
            let _ = unsafe { SetForegroundWindow(was) };
        }
        self.lift();
    }

    fn stand(&self, [x, y, wide, high]: Place) {
        let still = SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: окно своё и живо.
        let _ = unsafe { SetWindowPos(self.handle(), None, x, y, wide, high, still) };
    }

    fn screen(&self) -> HMONITOR {
        // SAFETY: окно своё и живо.
        unsafe { MonitorFromWindow(self.handle(), MONITOR_DEFAULTTONEAREST) }
    }
}

/// Все экраны; `true` у главного.
fn screens() -> Vec<(HMONITOR, bool)> {
    let mut all: Vec<HMONITOR> = Vec::new();
    let list = LPARAM((&raw mut all).expose_provenance() as isize);
    // SAFETY: список живёт до конца перебора, и пишет в него только `note` из этого же вызова.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(note), list) };
    let is_main = |screen: HMONITOR| {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..MONITORINFO::default()
        };
        // SAFETY: описание нужного размера живёт до конца вызова.
        let known = unsafe { GetMonitorInfoW(screen, &raw mut info) }.as_bool();
        known && info.dwFlags & MONITORINFOF_PRIMARY != 0
    };
    all.into_iter().map(|one| (one, is_main(one))).collect()
}

/// Записать экран в список и перебирать дальше.
unsafe extern "system" fn note(screen: HMONITOR, _: HDC, _: *mut RECT, all: LPARAM) -> BOOL {
    let all: *mut Vec<HMONITOR> = std::ptr::with_exposed_provenance_mut(all.0 as usize);
    // SAFETY: это адрес списка из `screens`: он жив до конца перебора и больше никем не занят.
    unsafe { (*all).push(screen) };
    BOOL(1)
}
