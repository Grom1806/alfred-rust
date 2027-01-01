//! Строка с названием: за неё окно двигают, справа его кнопки из точек.

use crate::kit::{Icon, Id, Rect, Side, Style, Ui};

/// Высота строки с названием.
pub const HEAD: f32 = 46.0;

/// Середина знака окна в этой строке.
pub const SIGN: [f32; 2] = [27.0, 23.0];

/// Что хозяин попросил у самого окна.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// Сменить вид.
    Look,
    /// Свернуть.
    Low,
    /// Развернуть или вернуть размер.
    Wide,
    /// Закрыть.
    Close,
}

/// Где у окна кнопки: Windows спрашивает об этом при каждом движении мыши.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edges {
    /// Все кнопки разом: за них окно не двигают.
    pub buttons: Rect,
    /// Кнопка «развернуть».
    pub wide: Rect,
}

/// Название окна и то, есть ли у него карточка «Вид».
#[derive(Clone, Copy, Debug)]
pub struct Head<'a> {
    /// Название.
    pub name: &'a str,
    /// Окно умеет менять вид.
    pub look: bool,
    /// Тихое окно можно только закрыть: сворачивать его некуда.
    pub quiet: bool,
}

/// Нарисовать строку. Отвечает, где кнопки и что нажали.
pub fn frame(ui: &mut Ui<'_>, wide: f32, head: Head<'_>) -> (Edges, Option<Asked>) {
    const Y: f32 = 23.0;
    let mut asked = None;
    let soft = ui.look.soft;
    let mut wide_at = Rect::default();
    let buttons = [
        (Icon::Close, "Закрыть", Asked::Close),
        (Icon::Wide, "Развернуть", Asked::Wide),
        (Icon::Low, "Свернуть", Asked::Low),
    ];
    let count = if head.quiet { 1 } else { buttons.len() };
    for (n, (icon, name, what)) in buttons.into_iter().take(count).enumerate() {
        let x = wide - 27.0 - 42.0 * n as f32;
        let place = Rect::new(x - 19.0, Y - 16.0, 38.0, 32.0);
        if what == Asked::Wide {
            wide_at = place;
        }
        if ui.icon_button(Id("window", n), place, icon, 15.0, soft, name) {
            asked = Some(what);
        }
    }
    let mut left = wide - 27.0 - 42.0 * (count - 1) as f32 - 19.0;
    if head.look {
        let place = Rect::new(left - 52.0, Y - 16.0, 48.0, 32.0);
        let touch = ui.button(Id("look", 0), place);
        ui.fill(place, 10.0, ui.look.mint.faded(touch.warm));
        let style = Style::new(14.5).side(Side::Middle);
        ui.line_in("Вид", style, place, soft.mix(ui.look.ink, touch.warm));
        if touch.clicked {
            asked = Some(Asked::Look);
        }
        left = place.x;
    }
    let name = Rect::new(47.0, 0.0, (left - 55.0).max(0.0), HEAD);
    ui.line_in(head.name, Style::new(15.0).strong(), name, ui.look.ink);
    let edges = Edges {
        buttons: Rect::new(left, 0.0, wide - left, HEAD),
        wide: wide_at,
    };
    (edges, asked)
}
