//! Как выглядят «Мои данные»: справа поля, слева силуэт, который из них складывается.

use super::field::{Field, Note};
use super::figure::{Figure, Glow};
use super::{FIELDS, Mine, ORDER};
use crate::kit::{Cursor, EditAsk, Id, Key, Rect, Side, Style, Touch, Ui, rest};

/// Высота подписи и строки, в которой пишут.
const LABEL: f32 = 18.0;
const LINE: f32 = 34.0;
/// Место под строкой и под группой.
const UNDER: f32 = 6.0;
const BETWEEN: f32 = 14.0;
/// Высота названия группы, когда оно стоит над полями.
const TITLE: f32 = 32.0;
/// Высота букв вписанного.
const SIZE: f32 = 19.0;
/// Место слева под названия групп.
const TITLES: f32 = 96.0;
/// Окно уже этого складывается в столбец.
const NARROW: f32 = 660.0;
/// Прокрутка полей.
const PAGE: Id = Id("mine-page", 0);

/// Строка полей: номер поля и какую долю ширины оно берёт.
type Row = &'static [(usize, f32)];

/// Поля группами; название с первым полем читается одной фразой.
const GROUPS: [(&str, &[Row]); 4] = [
    ("Вас зовут", &[&[(0, 1.0)], &[(1, 1.0)]]),
    (
        "Живёте",
        &[&[(2, 0.7), (3, 0.3)], &[(4, 0.32), (5, 0.68)], &[(6, 1.0)]],
    ),
    ("Связь", &[&[(7, 1.0)], &[(8, 1.0)]]),
    ("Родились", &[&[(9, 1.0)]]),
];

const ABOUT: &str = "Данные лежат в хранилище Windows и зашифрованы, но прочитать их может любая \
                     программа, запущенная от вашего имени. Claude видит только названия вроде \
                     [мой город].";
const ABOUT_STYLE: Style = Style::new(13.0).lines(0);

/// Что окно помнит между кадрами.
#[derive(Default)]
pub(super) struct View {
    /// Когда его увидели впервые.
    born: Option<f64>,
    /// Чья часть силуэта под рукой.
    near: Option<usize>,
    /// Какие поля под рукой или с курсором.
    hot: [bool; FIELDS],
    /// Сколько места заняли слова под полями.
    notes: f32,
    /// Насколько страница сейчас прокручена и сколько её видно.
    seen: [f32; 2],
    falls: [Option<Fall>; FIELDS],
}

/// Слово рассыпалось.
struct Fall {
    since: f64,
    grains: Vec<[f32; 2]>,
}

/// Высота всех полей вместе со словами под ними, пока ни у одного нет своих.
fn form_high(ui: &mut Ui<'_>, wide: f32, titles: f32) -> f32 {
    let rows = GROUPS.iter().map(|(_, rows)| rows.len()).sum::<usize>() as f32;
    let above = if titles > 0.0 { 0.0 } else { TITLE };
    let [_, about] = ui.measure(ABOUT, ABOUT_STYLE, wide);
    rows * (LABEL + LINE + UNDER) + GROUPS.len() as f32 * (above + BETWEEN) + about + 30.0
}

/// Имя поля с этим номером.
const fn id_of(n: usize) -> Id {
    Id("mine", n)
}

impl Mine {
    /// Всё под строкой с названием.
    pub(super) fn show(&mut self, ui: &mut Ui<'_>, body: Rect) {
        const MOST: f32 = 1080.0;
        let now = ui.now();
        let age = (now - *self.view.born.get_or_insert(now)) as f32;
        if body.w < NARROW {
            self.show_column(ui, body, age);
            return;
        }
        // На большом экране всё стоит посередине, а не разъезжается к краям.
        let span = Rect::new(
            body.x + (body.w - MOST).max(0.0) / 2.0,
            body.y,
            body.w.min(MOST),
            body.h,
        );
        let (left, right) = span.cut_left(span.w * 0.46);
        let high = (left.h - 24.0).min(left.w * 1.12);
        let figure = Figure::fit(Rect::new(
            left.x + 20.0,
            left.bottom() - high,
            left.w - 40.0,
            high,
        ));
        self.find_part(ui, &figure);
        let form = Rect::new(right.x + 14.0, body.y, right.w - 44.0, body.h);
        let area = Rect::new(form.x - 12.0, body.y, body.right() - form.x + 12.0, body.h);
        // Полей меньше, чем места: стоят ближе к середине. Слова под полем их при этом не двигают.
        let titles = TITLES * ui.look.text.max(1.0);
        let still = form_high(ui, form.w, titles);
        let free = (area.h - still).max(0.0) * 0.4;
        let top = form.y + free - self.page(ui, area, free + still);
        ui.within(area, |ui| {
            self.form(ui, Rect::new(form.x, top, form.w, still), titles);
        });
        let place = Rect::new(body.x, body.y, left.right() - body.x, body.h);
        figure.draw_grid(ui, place, age);
        self.draw_figure(ui, &figure, age);
    }

    /// Узкое окно: силуэт сверху, поля под ним, всё едет вместе.
    fn show_column(&mut self, ui: &mut Ui<'_>, body: Rect, age: f32) {
        const HIGH: f32 = 172.0;
        const EDGE: f32 = 26.0;
        let wide = (body.w - EDGE * 2.0).min(460.0);
        let x = body.x + (body.w - wide) / 2.0;
        let still = form_high(ui, wide, 0.0);
        let top = body.y - self.page(ui, body, HIGH + 24.0 + still);
        let figure = Figure::fit(Rect::new(body.x, top + 6.0, body.w, HIGH));
        ui.within(body, |ui| {
            self.find_part(ui, &figure);
            self.form(ui, Rect::new(x, top + HIGH + 24.0, wide, still), 0.0);
            let place = Rect::new(body.x, top, body.w, HIGH + 6.0);
            figure.draw_grid(ui, place, age);
            self.draw_figure(ui, &figure, age);
        });
    }

    /// Насколько прокручена страница; `still`: её высота без слов под полями.
    fn page(&mut self, ui: &mut Ui<'_>, area: Rect, still: f32) -> f32 {
        let gone = ui.scroll(PAGE, area, still + self.view.notes);
        self.view.seen = [gone, area.h];
        gone
    }

    /// Чья часть силуэта под рукой; нажали на неё, и курсор встаёт в поле.
    fn find_part(&mut self, ui: &mut Ui<'_>, figure: &Figure) {
        let touch = ui.touch(Id("mine-figure", 0), figure.place());
        let under = figure.part_at(touch.at);
        self.view.near = under.filter(|_| touch.hot);
        if self.view.near.is_some() {
            ui.cursor(Cursor::Hand);
        }
        if touch.clicked {
            ui.choose(under.map(id_of));
        }
    }

    fn draw_figure(&self, ui: &mut Ui<'_>, figure: &Figure, age: f32) {
        let mut glow = [Glow::default(); FIELDS];
        let fields = self.fields.iter().zip(self.view.hot);
        for (n, (glow, (field, hot))) in glow.iter_mut().zip(fields).enumerate() {
            let near = hot || self.view.near == Some(n);
            *glow = Glow {
                lit: ui.spring(Id("mine-lit", n), f32::from(field.is_lit()), 7.0),
                live: ui.spring(Id("mine-live", n), field.live(), 9.0),
                near: ui.spring(Id("mine-swell", n), f32::from(near), 12.0),
            };
        }
        figure.draw(ui, &glow, age);
    }

    /// Все поля сверху вниз и слова под ними. `titles`: место слева под названия групп, ноль, если
    /// они стоят над полями.
    fn form(&mut self, ui: &mut Ui<'_>, at: Rect, titles: f32) {
        let (ink, soft) = (ui.look.ink, ui.look.soft);
        let style = Style::new(16.0).strong();
        let notes = std::mem::take(&mut self.view.notes);
        let mut y = at.y;
        for (title, rows) in GROUPS {
            if titles > 0.0 {
                let place = Rect::new(at.x, y + LABEL + 1.0, titles, LINE);
                ui.line_in(title, style, place, ink);
            } else {
                ui.words(title, style, Rect::new(at.x, y, at.w, TITLE), ink);
                y += TITLE;
            }
            for row in rows {
                y = self.row(ui, row, Rect::new(at.x + titles, y, at.w - titles, 0.0));
            }
            y += BETWEEN;
        }
        ui.words(
            ABOUT,
            ABOUT_STYLE,
            Rect::new(at.x, y + 6.0, at.w, at.h),
            soft,
        );
        if (self.view.notes - notes).abs() > 0.1 {
            // Прокрутка узнает новую высоту только на следующем кадре.
            ui.stay_awake();
        }
    }

    fn row(&mut self, ui: &mut Ui<'_>, cells: Row, at: Rect) -> f32 {
        const GAP: f32 = 18.0;
        let free = at.w - GAP * cells.len().saturating_sub(1) as f32;
        let mut x = at.x;
        for (n, share) in cells {
            let wide = free * share;
            self.cell(ui, *n, Rect::new(x, at.y, wide, LABEL + LINE));
            x += wide + GAP;
        }
        let mut y = at.y + LABEL + LINE;
        for (k, (n, _)) in cells.iter().enumerate() {
            // Узкому полю справа своих слов под собой не уместить: они прижаты к его краю.
            let side = if k > 0 { Side::Right } else { Side::Left };
            let note = self.note(ui, *n, Rect::new(at.x, y, at.w, 0.0), side);
            self.view.notes += note;
            y += note;
        }
        y + UNDER
    }

    /// Подпись, под ней поле.
    fn cell(&mut self, ui: &mut Ui<'_>, n: usize, place: Rect) {
        let (id, now) = (id_of(n), ui.now());
        let line = Rect::new(place.x, place.y + LABEL, place.w, LINE);
        let near = f32::from(self.view.near == Some(n));
        let near = ui.spring(Id("mine-near", n), near, 14.0);
        ui.fill(place.inset(-10.0, -4.0), 10.0, ui.look.mint.faded(near));
        let over = self.drop_word(ui, n, place, line);
        let (Some(part), Some(field)) = (ORDER.get(n), self.fields.get_mut(n)) else {
            return;
        };
        let chosen = ui.is_chosen(id);
        let warm = ui.spring(Id("mine-label", n), f32::from(chosen), 12.0);
        let ink = ui.look.soft.mix(ui.look.ink, warm);
        ui.words(part.label(), Style::new(13.0), place, ink);
        let ask = EditAsk {
            hint: if chosen { part.hint() } else { "" },
            size: SIZE,
            many: false,
        };
        let made = ui.edit(id, line, field.text.edit(), &ask);
        if made.changed {
            field.touched();
        }
        if made.chosen && ui.take_key(Key::Escape) && !field.restore() {
            ui.choose(None);
        }
        let hot = self.view.hot.get_mut(n);
        let was = hot.map(|hot| std::mem::replace(hot, over || made.chosen));
        let said = field.look(made.chosen && !made.entered, now);
        let kept = made.entered && !matches!(field.note(), Some(Note::Said(_)));
        self.says.extend(said);
        if kept {
            // Дальше, если дальше ещё пусто; иначе хозяин поправил одно и закончил.
            let next = self.fields.get(n + 1).filter(|next| next.text.is_empty());
            ui.choose(next.map(|_| id_of(n + 1)));
        }
        if made.chosen && was == Some(false) {
            self.reveal(ui, place);
        }
        self.draw_fall(ui, n, line);
    }

    /// Поле, в которое пришли клавишами, должно быть видно.
    fn reveal(&self, ui: &mut Ui<'_>, place: Rect) {
        const ROOM: f32 = 34.0;
        let [gone, high] = self.view.seen;
        let top = place.y - crate::frame::HEAD + gone;
        let bottom = top + place.h;
        if top - ROOM < gone {
            ui.scroll_to(PAGE, top - ROOM);
        } else if bottom + ROOM > gone + high {
            ui.scroll_to(PAGE, bottom + ROOM - high);
        }
    }

    /// «Забыть» у края заполненного поля. Отвечает, рядом ли рука.
    fn drop_word(&mut self, ui: &mut Ui<'_>, n: usize, place: Rect, line: Rect) -> bool {
        const WIDE: f32 = 64.0;
        let known = self.fields.get(n).is_some_and(Field::is_known);
        let spot = Rect::new(place.right() - WIDE + 8.0, place.y - 16.0, WIDE, 36.0);
        let touch = if known {
            ui.touch(Id("mine-forget", n), spot)
        } else {
            Touch::default()
        };
        if touch.hot {
            ui.cursor(Cursor::Hand);
        }
        let over = ui.is_over(place.inset(-9.0, -3.0)) || touch.hot || touch.is_held();
        let shown = f32::from(known && over);
        let shown = ui.spring(Id("mine-drop", n), shown, 16.0);
        if shown > 0.02 {
            let ink = ui.look.soft.mix(ui.look.accent, touch.warm).faded(shown);
            let place = Rect::new(place.right() - WIDE, place.y, WIDE, LABEL);
            ui.words("забыть", Style::new(13.0).side(Side::Right), place, ink);
        }
        if touch.clicked
            && let Some(field) = self.fields.get_mut(n)
        {
            let style = Style::new(SIZE);
            let mut grains = ui.grains(field.text.text(), style, 1.7);
            grains.retain(|[x, _]| *x < line.w);
            let since = ui.now();
            if let Some(fall) = self.view.falls.get_mut(n) {
                *fall = ui.may_move().then_some(Fall { since, grains });
            }
            self.says.push(field.forget(since));
        }
        over
    }

    /// Забытое слово осыпается вниз.
    fn draw_fall(&mut self, ui: &mut Ui<'_>, n: usize, line: Rect) {
        const LAST: f32 = 0.46;
        let Some(fall) = self.view.falls.get_mut(n) else {
            return;
        };
        let Some(Fall { since, grains }) = fall else {
            return;
        };
        let age = (ui.now() - *since) as f32;
        let ink = ui.look.ink;
        let [_, high] = ui.measure("я", Style::new(SIZE), line.w);
        let top = line.y + (line.h - high) / 2.0;
        for (k, [x, y]) in grains.iter().enumerate() {
            let own = |salt: usize| rest(k * 3 + salt);
            let t = (age - own(0) * 0.1 - x / line.w * 0.1).max(0.0);
            let at = [
                line.x + x + (own(1) - 0.5) * 80.0 * t,
                top + y - own(2) * 50.0 * t + 520.0 * t * t,
            ];
            ui.dot(at, 0.95 * (1.0 - t / LAST).max(0.0), ink);
        }
        if age > LAST + 0.2 {
            *fall = None;
        } else {
            ui.stay_awake();
        }
    }

    /// Слова под полем: место для них раздвигается само. Отвечает, сколько они заняли.
    fn note(&mut self, ui: &mut Ui<'_>, n: usize, at: Rect, side: Side) -> f32 {
        const AGAIN: &str = "Ещё раз";
        let style = Style::new(13.0).lines(2).side(side);
        let note = self.fields.get(n).and_then(Field::note);
        let high = match note {
            Some(Note::Said(text)) => ui.measure(text, style, at.w)[1] + 5.0,
            Some(Note::Again(_)) => 27.0,
            None => 0.0,
        };
        let room = ui.spring(Id("mine-note", n), high, 16.0);
        let ink = ui.look.accent.faded(room / high.max(1.0));
        let place = Rect::new(at.x, at.y + 2.0, at.w, 40.0);
        let again = match note {
            Some(Note::Said(text)) => {
                ui.words(text, style, place, ink);
                false
            }
            Some(Note::Again(text)) => {
                let style = Style::new(13.0);
                let long = ui.measure(text, style, at.w)[0] + 8.0;
                let x = match side {
                    Side::Right => at.right() - long - ui.measure(AGAIN, style, at.w)[0],
                    _ => at.x,
                };
                ui.words(text, style, Rect { x, ..place }, ink);
                ui.link(Id("mine-again", n), [x + long, place.y], AGAIN, 13.0)
                    .0
            }
            None => false,
        };
        if again {
            let now = ui.now();
            let said = self.fields.get_mut(n).and_then(|field| field.again(now));
            self.says.extend(said);
        }
        room
    }
}
