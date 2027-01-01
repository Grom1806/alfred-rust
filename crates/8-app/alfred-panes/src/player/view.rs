//! Как плеер стоит в окне: узор, название, время, кнопки, ползунки, список.

use std::path::Path;
use std::sync::Arc;

use super::pattern::{self, Made, Now};
use super::{Ask, Do, End, Player, clock};
use crate::face::Kind;
use crate::kit::{Grip, Icon, Id, Key, Rect, SliderAsk, Style, Ui, smooth};
use crate::look::{Lay, Part};
use crate::shelf::Section;

/// Уже этого окно складывается в один столбец.
const SLIM: f32 = 640.0;
/// Шаг между кнопками.
const STEP: f32 = 50.0;
/// Высота одного ползунка.
const KNOB: f32 = 44.0;

/// Что где стоит.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Plan {
    disc: Rect,
    side: Rect,
    slim: bool,
    lay: Lay,
}

impl Player {
    /// Обычный размер окна.
    pub const SIZE: [f32; 2] = [940.0, 630.0];
    /// Меньше не сжимается.
    pub const LEAST: [f32; 2] = [380.0, 420.0];

    /// Описать кадр: `body` это окно без строки с названием.
    pub fn draw(&mut self, ui: &mut Ui<'_>, body: Rect) {
        if self.dress.is_open() {
            ui.above(|ui| self.look_card(ui, body));
        }
        let plan = self.plan(body);
        self.disc(ui, plan.disc);
        if plan.lay == Lay::Only {
            self.strip(ui, plan.side);
        } else if plan.lay == Lay::Top && !plan.slim {
            self.shelves(ui, plan.side);
        } else {
            self.side(ui, plan.side, plan.slim);
        }
        self.keys(ui);
    }

    /// Знак окна: узор в три кольца, и на нём видно, сколько прошло.
    pub fn sign(&self, ui: &mut Ui<'_>, at: [f32; 2]) {
        pattern::sign(ui, at, self.part());
    }

    fn face(&self) -> Kind {
        self.look.face.unwrap_or_default()
    }

    fn plan(&self, body: Rect) -> Plan {
        const GAP: f32 = 34.0;
        let coil = self.face() == Kind::Coil;
        let lay = self.look.lay.unwrap_or_default();
        let wide = self.look.wide.unwrap_or(1.0).clamp(0.7, 1.3);
        let whole = body.bottom();
        if body.w < SLIM {
            let room = Rect::new(body.x + 16.0, body.y, body.w - 32.0, body.h - 12.0);
            let share = match (coil, lay) {
                (true, Lay::Only) => 0.56,
                (true, _) => 0.41,
                (false, Lay::Only) => 0.62,
                (false, _) => 0.33,
            };
            let high = (whole * share * wide).min(if coil { room.w } else { room.h * 0.8 });
            let (top, below) = room.cut_top(high);
            return Plan {
                disc: if coil { square(top) } else { top },
                side: Rect::new(below.x, below.y + 6.0, below.w, below.h - 6.0),
                slim: true,
                lay,
            };
        }
        let room = Rect::new(body.x + 26.0, body.y, body.w - 54.0, body.h - 22.0);
        let (disc, side) = match lay {
            Lay::Left | Lay::Right => {
                let part = if coil {
                    (room.w * 0.58 * wide).min(whole - 70.0)
                } else {
                    room.w * 0.56 * wide
                };
                let part = part.min(room.w * 0.72);
                if lay == Lay::Left {
                    let (disc, side) = room.cut_left(part);
                    let side = Rect::new(side.x + GAP, side.y, side.w - GAP, side.h);
                    (disc, side)
                } else {
                    let (side, disc) = room.cut_left(room.w - part);
                    (disc, Rect::new(side.x, side.y, side.w - GAP, side.h))
                }
            }
            Lay::Top => {
                let share = if coil {
                    (0.54 * wide).min(0.72)
                } else {
                    (0.43 * wide).min(0.66)
                };
                let (disc, side) = room.cut_top(room.h * share);
                (
                    disc,
                    Rect::new(side.x, side.y + 12.0, side.w, side.h - 12.0),
                )
            }
            Lay::Only => {
                let (disc, side) = room.cut_top(room.h - 74.0);
                let shrunk = disc.shrink(disc.h * (1.0 - wide.min(1.0)) / 2.0);
                (if coil { shrunk } else { disc }, side)
            }
        };
        Plan {
            disc: if coil { square(disc) } else { disc },
            side,
            slim: false,
            lay,
        }
    }

    /// Узор: по нему ведут пальцем, в пустой середине кнопка.
    fn disc(&mut self, ui: &mut Ui<'_>, place: Rect) {
        let id = Id("disc", 0);
        let path = self.deck.now().map(|track| Arc::clone(&track.path));
        let (loud, version) = self.wave(path.as_deref().unwrap_or(Path::new("")));
        let wave = (u64::from(self.count) << 32) | u64::from(version);
        let made = Made {
            kind: self.face(),
            room: [place.w.round(), place.h.round()],
            wave,
        };
        let still = !ui.may_move();
        self.pattern.set(made, &loud, ui.now(), still);
        if self.face() == Kind::Coil {
            let core = place.w.min(place.h) * 0.21;
            self.play_button(ui, Rect::around(place.center(), core), 40.0);
        }
        let touch = ui.touch(id, place);
        let at = [touch.at[0] - place.x, touch.at[1] - place.y];
        let long = self.secs;
        let ready = self.deck.now().is_some() && long > 0.0;
        let mut sought = None;
        let mut aim = None;
        if let Some(face) = self.pattern.face() {
            let over = face.has(at);
            match touch.grip {
                Grip::Taken if over && ready => {
                    self.led = true;
                    sought = Some(face.grab(at));
                }
                Grip::Held if self.led => sought = Some(face.pull(at)),
                Grip::Dropped | Grip::Free => self.led = false,
                _ => {}
            }
            if touch.hot && over && ready && !self.led {
                aim = Some(face.time_at(at));
            }
            if (touch.hot && over) || self.led {
                ui.cursor(crate::kit::Cursor::Cross);
            }
        }
        if let Some(part) = sought {
            self.seek(part * long);
        }
        let level = ui.spring(Id("level", 0), self.level, 22.0);
        let now = Now {
            time: self.part(),
            level,
            finger: (touch.hot || self.led).then_some(touch.at),
            aim,
        };
        self.pattern.draw(ui, place, &now);
        if let Some(part) = sought.or(aim) {
            ui.label([touch.at[0], touch.at[1] - 16.0], &clock(part * long));
        }
        if self.on {
            ui.stay_awake();
        }
    }

    fn play_button(&mut self, ui: &mut Ui<'_>, place: Rect, size: f32) {
        let (icon, name) = if self.on {
            (Icon::Pause, "Пауза")
        } else {
            (Icon::Play, "Играть")
        };
        let ink = ui.look.ink;
        if ui.icon_button(Id("play", 0), place, icon, size, ink, name) {
            self.act(Do::Flip);
        }
    }

    /// Правый столбец.
    fn side(&mut self, ui: &mut Ui<'_>, place: Rect, slim: bool) {
        let lists = !self.look.hides(Part::List);
        let x = place.x;
        let mut y = place.y + if slim { 0.0 } else { 8.0 };
        let is_bare = self.deck.now().is_none();
        if (is_bare || !lists) && !slim {
            // Списка нет: остальное встаёт посередине.
            let high = if is_bare { 170.0 } else { 330.0 };
            y = place.y + ((place.h - high) / 2.0).max(8.0);
        }
        if is_bare {
            self.welcome(ui, Rect::new(x, y, place.w, place.h));
            return;
        }
        y += self.name(ui, Rect::new(x, y, place.w, 120.0), slim);
        y += if slim { 6.0 } else { 14.0 };
        y += self.time(ui, [x, y], place.w, if slim { 38.0 } else { 52.0 });
        y += self.buttons(ui, [x, y], place.w);
        let open = lists && self.list.is_wide();
        let shut = 1.0 - ui.spring(Id("list wide", 0), f32::from(open), 9.0);
        let left = place.bottom() - y - 150.0;
        let knobs = self.knobs_in(if lists { left } else { f32::INFINITY });
        // Полка открыта: ползунки уезжают, список занимает их место.
        let high = knobs.len() as f32 * KNOB * smooth(shut);
        if high > 1.0 {
            let area = Rect::new(x, y, place.w, high);
            let clip = area.inset(-8.0, 0.0);
            ui.within(clip, |ui| self.knobs(ui, area, &knobs));
        }
        y += high;
        if lists {
            let rest = Rect::new(x, y + 12.0, place.w, place.bottom() - y - 12.0);
            self.lists(ui, rest);
        }
    }

    /// Узор сверху: слева название и кнопки, справа список, а без списка ползунки.
    fn shelves(&mut self, ui: &mut Ui<'_>, place: Rect) {
        const GAP: f32 = 40.0;
        let lists = !self.look.hides(Part::List);
        let (left, right) = place.cut_left((place.w - GAP) * 0.512);
        let right = Rect::new(right.x + GAP, right.y, right.w - GAP, right.h);
        if self.deck.now().is_none() {
            let x = place.x + (place.w - left.w) / 2.0;
            self.welcome(ui, Rect { x, ..left });
            return;
        }
        let mut y = left.y;
        y += self.name(ui, Rect::new(left.x, y, left.w, 90.0), true) + 6.0;
        y += self.time(ui, [left.x, y], left.w, 38.0);
        y += self.buttons(ui, [left.x, y], left.w);
        if !lists {
            let knobs = self.knobs_in(f32::INFINITY);
            self.knobs(ui, right, &knobs);
            return;
        }
        let rest = Rect::new(left.x, y, left.w, left.bottom() - y);
        // Под последней строкой есть свой воздух: он может зайти на поле окна.
        let knobs = self.knobs_in(rest.h + 14.0);
        self.knobs(ui, rest, &knobs);
        self.lists(ui, right);
    }

    /// Почти всё окно отдано узору, под ним одна строка.
    fn strip(&mut self, ui: &mut Ui<'_>, place: Rect) {
        if self.deck.now().is_none() {
            self.welcome(ui, place);
            return;
        }
        let row = self.row_wide();
        let slim = place.w < SLIM - 40.0;
        let buttons = Rect::new(place.right() - row, place.y + 14.0, row, 46.0);
        if slim {
            self.name(ui, Rect::new(place.x, place.y, place.w, 60.0), true);
            self.buttons(ui, [place.x, place.y + 64.0], place.w);
            return;
        }
        self.buttons(ui, [buttons.x, buttons.y], row);
        let text = clock(self.at);
        let wide = if self.look.hides(Part::Time) {
            0.0
        } else {
            ui.digits_wide(&text, 38.0)
        };
        self.time(
            ui,
            [buttons.x - wide - 26.0, place.y + 18.0],
            wide + 10.0,
            38.0,
        );
        if !self.look.hides(Part::Name) {
            let title = self.deck.now().map(|track| track.title.clone());
            let room = buttons.x - wide - 60.0 - place.x;
            let place = Rect::new(place.x, place.y + 14.0, room, 46.0);
            let ink = ui.look.ink;
            ui.line_in(
                &title.unwrap_or_default(),
                Style::new(20.0).strong(),
                place,
                ink,
            );
        }
    }

    /// Раздел, название, кто читает. Отвечает, сколько места заняло.
    fn name(&mut self, ui: &mut Ui<'_>, place: Rect, slim: bool) -> f32 {
        if self.look.hides(Part::Name) {
            return 0.0;
        }
        let Some(track) = self.deck.now().cloned() else {
            return 0.0;
        };
        let (ink, soft) = (ui.look.ink, ui.look.soft);
        let line = Rect { h: 20.0, ..place };
        ui.words(track.section.name(), Style::new(15.0), line, soft);
        let mut y = place.y + if slim { 22.0 } else { 25.0 };
        let title = Style {
            lead: 1.2,
            ..Style::new(if slim { 22.0 } else { 27.0 }).strong().lines(2)
        };
        let [_, high] = ui.words(&track.title, title, Rect { y, ..place }, ink);
        y += high + 4.0;
        let trouble = match self.end {
            End::Broken => Some("Этот файл не открылся"),
            End::Mute => Some("Не нашёл ни колонок, ни наушников"),
            End::Not | End::Done => None,
        };
        let (said, paint) = match trouble {
            Some(said) => (said, ui.look.accent),
            None => (&*track.author, soft),
        };
        if !said.is_empty() {
            ui.words(said, Style::new(15.0), Rect { y, ..place }, paint);
            y += 20.0;
        }
        y - place.y
    }

    /// Сколько прошло, цифрами из точек.
    fn time(&mut self, ui: &mut Ui<'_>, at: [f32; 2], wide: f32, size: f32) -> f32 {
        if self.look.hides(Part::Time) {
            return 0.0;
        }
        let now = clock(self.at);
        let all = format!("из {}", clock(self.secs));
        let style = Style::new(15.0);
        let [tail, _] = ui.measure(&all, style, 200.0);
        // У часовой лекции цифр больше: они становятся мельче, но остаются в одной строке.
        let room = wide - tail - 16.0;
        let full = ui.digits_wide(&now, size);
        let fits = (room / full.max(1.0)).clamp(0.45, 1.0);
        let shown = if room > 60.0 { size * fits } else { size };
        let ink = ui.look.ink;
        let [w, h] = ui.digits(Id("time", 0), at, &now, shown, ink);
        if self.secs > 0.0 && room > 60.0 {
            let place = Rect::new(at[0] + w + 12.0, at[1] + h - 26.0, tail + 4.0, 20.0);
            let soft = ui.look.soft;
            ui.words(&all, style, place, soft);
        }
        size * ui.look.text * 1.02
    }

    /// Сколько места в ряд занимают кнопки.
    fn row_wide(&self) -> f32 {
        let hops = if self.look.hides(Part::Hops) { 0 } else { 2 };
        let star = usize::from(!self.look.hides(Part::Star));
        let play = usize::from(self.face() != Kind::Coil);
        (2 + hops + star + play) as f32 * STEP
    }

    fn buttons(&mut self, ui: &mut Ui<'_>, at: [f32; 2], _wide: f32) -> f32 {
        const HIGH: f32 = 54.0;
        let ink = ui.look.ink;
        let mut x = at[0] - 9.0;
        let y = at[1] + 4.0;
        let mut place = || {
            let made = Rect::new(x, y, 46.0, 46.0);
            x += STEP;
            made
        };
        if ui.icon_button(Id("back", 0), place(), Icon::Back, 20.0, ink, "Предыдущая") {
            self.act(Do::Back);
        }
        let hops = !self.look.hides(Part::Hops);
        if hops && ui.hop_button(Id("hop", 0), place(), -15, "Назад на 15 секунд") {
            self.act(Do::By(-15.0));
        }
        if self.face() != Kind::Coil {
            let place = place();
            self.play_button(ui, place, 30.0);
        }
        if hops && ui.hop_button(Id("hop", 1), place(), 15, "Вперёд на 15 секунд") {
            self.act(Do::By(15.0));
        }
        if ui.icon_button(Id("next", 0), place(), Icon::Next, 20.0, ink, "Следующая") {
            self.act(Do::Next);
        }
        if !self.look.hides(Part::Star) {
            let on = self.deck.now().is_some_and(|track| track.star);
            let paint = if on { ui.look.live } else { ui.look.pale };
            let name = if on {
                "Убрать из избранного"
            } else {
                "В избранное"
            };
            if ui.icon_button(Id("star", 0), place(), Icon::Star, 25.0, paint, name) {
                self.act(Do::Star(!on));
            }
        }
        HIGH
    }

    /// Ползунки, которым хватает этой высоты. Тесно, и первым уходит таймер сна, а громкость остаётся
    /// последней.
    fn knobs_in(&self, high: f32) -> Vec<Part> {
        let mut shown = vec![Part::Speed, Part::Volume, Part::Sleep];
        shown.retain(|part| !self.look.hides(*part));
        for last in [Part::Sleep, Part::Speed, Part::Volume] {
            if shown.len() as f32 * KNOB > high {
                shown.retain(|part| *part != last);
            }
        }
        shown
    }

    fn knobs(&mut self, ui: &mut Ui<'_>, place: Rect, shown: &[Part]) {
        let mut y = place.y;
        let speed = SliderAsk {
            name: "Скорость",
            low: 0.5,
            high: 2.0,
            at: self.speed,
            usual: Some(1.0),
        };
        let volume = SliderAsk {
            name: "Громкость",
            low: 0.0,
            high: 1.0,
            at: self.volume,
            usual: None,
        };
        for (n, (part, ask)) in [(Part::Speed, speed), (Part::Volume, volume)]
            .into_iter()
            .enumerate()
        {
            if !shown.contains(&part) {
                continue;
            }
            let row = Rect::new(place.x, y, place.w, KNOB);
            y += KNOB;
            let (ink, soft) = (ui.look.ink, ui.look.soft);
            let name = 95.0 * ui.look.text;
            ui.line_in(ask.name, Style::new(15.0), Rect { w: name, ..row }, soft);
            let track = Rect::new(row.x + name, row.y, (row.w - name - 63.0).max(60.0), row.h);
            if let Some(to) = ui.slider(Id("knob", n), track, &ask) {
                self.act(match part {
                    // У единицы ползунок чуть липнет: обычную скорость не надо ловить.
                    Part::Speed if (to - 1.0).abs() < 0.06 => Do::Speed(1.0),
                    Part::Speed => Do::Speed((to * 20.0).round() / 20.0),
                    _ => Do::Volume(to),
                });
            }
            let value = if part == Part::Speed {
                let short = format!("{:.2}", self.speed);
                let short = short.trim_end_matches('0').trim_end_matches('.');
                format!("{}×", short.replace('.', ","))
            } else {
                format!("{:.0}", self.volume * 100.0)
            };
            let style = Style::new(14.5).strong().side(crate::kit::Side::Right);
            let right = Rect::new(row.right() - 60.0, row.y, 60.0, row.h);
            ui.line_in(&value, style, right, ink);
        }
        if shown.contains(&Part::Sleep) {
            let name = self.sleep.name();
            let (clicked, _) = ui.link(Id("sleep", 0), [place.x + 2.0, y + 12.0], &name, 15.0);
            if clicked {
                self.act(Do::Sleep(self.sleep.next()));
            }
        }
    }

    /// Записей ещё нет: сказать, куда их положить.
    fn welcome(&mut self, ui: &mut Ui<'_>, place: Rect) {
        let (ink, soft) = (ui.look.ink, ui.look.soft);
        let title = Style {
            lead: 1.2,
            ..Style::new(27.0).strong().lines(2)
        };
        let [_, high] = ui.words("Пока пусто", title, place, ink);
        let mut y = place.y + high + 12.0;
        let home = self.shelf.folder(Section::Nasheeds);
        let home = home.as_deref().and_then(Path::parent);
        let home = home.map(|home| home.display().to_string());
        let said = format!(
            "Бросьте файлы прямо в это окно или положите их в папки «Нашиды», «Коран» и «Лекции». \
             Папки лежат здесь:\n{}",
            home.unwrap_or_default()
        );
        let [_, high] = ui.words(&said, Style::new(15.0).lines(0), Rect { y, ..place }, soft);
        y += high + 16.0;
        let (clicked, _) = ui.link(Id("pick", 0), [place.x, y], "Выбрать файлы", 16.0);
        if clicked {
            self.asks.push(Ask::Pick);
        }
    }

    /// Клавиши, которые никто не забрал раньше.
    fn keys(&mut self, ui: &mut Ui<'_>) {
        for (key, what) in [
            (Key::Space, Do::Flip),
            (Key::Left, Do::By(-5.0)),
            (Key::Right, Do::By(5.0)),
            (Key::Up, Do::Volume(self.volume + 0.05)),
            (Key::Down, Do::Volume(self.volume - 0.05)),
        ] {
            while ui.take_key(key) {
                self.act(what);
            }
        }
        if ui.take_key(Key::Escape) {
            self.dress.shut();
        }
        // Начал печатать, значит, ищет запись.
        let typed = ui.take_typed();
        if !typed.trim().is_empty() && !self.look.hides(Part::List) {
            self.list.type_in(&typed);
        }
    }
}

/// Самый большой квадрат посередине места.
fn square(place: Rect) -> Rect {
    Rect::around(place.center(), place.w.min(place.h))
}
