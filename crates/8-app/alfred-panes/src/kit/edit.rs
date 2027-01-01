//! Поле, в котором пишут: нить точек вместо рамки, под буквами курсор.
//!
//! Курсор помнит только то поле, в котором пишут сейчас. Из него вышли, и вместе с курсором пропадает
//! стёртое: личное не лежит в памяти дольше, чем нужно.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::ops::Range;

use super::caret::{Caret, Rows};
use super::keys::Stroke;
use super::steps::{flat, word_at};
use super::{Grip, Id, Key, Press, Rect, Style, Touch, Ui, Walk};
use crate::deed::Way;
use crate::hidden::Hidden;

/// В такую ширину уместится любая строка: длинную поле двигает, а не обрезает.
const FAR: f32 = 1_000_000.0;
/// Место под текстом, в котором лежит нить.
const THREAD: f32 = 10.0;

/// Какое поле.
#[derive(Clone, Copy, Debug)]
pub struct EditAsk<'a> {
    /// Что написано бледным, пока пусто.
    pub hint: &'a str,
    /// Высота букв.
    pub size: f32,
    /// Строк может быть много, и Enter начинает новую. Иначе Enter значит «готово».
    pub many: bool,
}

/// Что вышло за этот кадр.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edited {
    /// Текст сменился.
    pub changed: bool,
    /// В поле из одной строки нажали Enter.
    pub entered: bool,
    /// Курсор стоит в этом поле, и клавиатура у этого окна.
    pub chosen: bool,
    /// Сколько места занял текст по высоте; там, где строк много, вместе с нитью под ним. Поле такой
    /// высоты показывает его целиком, а в поле пониже текст прокручивается.
    pub high: f32,
}

/// Поле, в котором сейчас пишут.
pub(super) struct Field {
    pub(super) id: Id,
    caret: Caret,
    /// Отпечаток текста, каким поле его оставило. Сменил его кто-то другой, и прежнее место курсора
    /// вместе с правками уже ничего не значит.
    left: u64,
    /// Насколько сдвинута длинная строка, чтобы курсор был виден.
    shift: f32,
    /// С какой секунды курсор стоит на месте: на ходу он не мигает.
    since: f64,
    /// Где взялась рука и повела ли она уже.
    grip: Option<([f32; 2], bool)>,
    /// Выделяют словами, начав с этого.
    word: Option<Range<usize>>,
}

/// Поле на своём месте: одно и то же нужно и руке, и клавишам, и рисунку.
struct Lay {
    style: Style,
    /// Ширина, в которую уложен текст.
    wide: f32,
    /// Высота строки.
    row: f32,
    /// Левый верхний угол текста без сдвига длинной строки.
    at: [f32; 2],
    /// Где его видно.
    area: Rect,
}

fn print_of(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// Имя части поля: у каждого поля своя.
const fn part(id: Id, n: usize) -> Id {
    Id(id.0, id.1 ^ n.rotate_right(8))
}

impl Field {
    fn new(id: Id, text: &str, all: bool, now: f64) -> Self {
        Self {
            id,
            caret: Caret::at_end(text, all),
            left: print_of(text),
            shift: 0.0,
            since: now,
            grip: None,
            word: None,
        }
    }
}

impl Ui<'_> {
    /// Поле на этом месте.
    pub fn edit(&mut self, id: Id, place: Rect, text: &mut String, ask: &EditAsk<'_>) -> Edited {
        let style = Style::new(ask.size).lines(u8::from(!ask.many));
        let row = ask.size * self.look.text * style.lead;
        let mut out = Edited::default();
        let mut lay = Lay {
            style,
            wide: if ask.many { place.w } else { FAR },
            row,
            at: [place.x, place.y + (place.h - row) / 2.0],
            area: place,
        };
        if ask.many {
            lay.area.h = (place.h - THREAD).max(row);
            lay.at[1] = place.y - self.rolled(id, &lay, text);
        }
        let touch = self.writable(id, place);
        let mut field = self.field_of(id, text, ask.many);
        if let Some(field) = &mut field {
            let was = (field.caret.at, field.caret.chosen());
            self.lead(field, touch, text, &lay);
            self.write_in(field, text, ask, &lay, &mut out);
            let moved = was != (field.caret.at, field.caret.chosen()) || out.changed;
            if moved {
                field.since = self.now();
            }
            if out.changed {
                // Места прежних слов уже не те: рука начнёт выделять заново.
                field.grip = None;
            }
            // Длинную строку двигает только курсор, а страницу хозяин мог и сам отмотать.
            if moved || !ask.many {
                self.keep_seen(field, text, ask.many, &lay);
            }
            field.left = print_of(text);
        }
        out.chosen = field.is_some() && self.hands.listens();
        self.draw_text(field.as_ref(), text, ask, &lay);
        let high = self.measure(text, style, lay.wide)[1].max(row);
        out.high = if ask.many { high + THREAD } else { high };
        let warm = self.spring(part(id, 1), f32::from(out.chosen), 12.0);
        let ink = self.look.rail.mix(self.look.ink, warm);
        self.dotted(place.x, place.right(), place.bottom() - 3.0, ink);
        if field.is_some() {
            self.hands.field = field;
        }
        out
    }

    /// Что помнится об этом поле, если пишут в нём.
    fn field_of(&mut self, id: Id, text: &str, many: bool) -> Option<Field> {
        let known = self.hands.field.take_if(|field| field.id == id);
        if !self.is_chosen(id) {
            return None;
        }
        let known = known.filter(|field| field.left == print_of(text));
        known.or_else(|| {
            self.set_spring(part(id, 3), 0.0);
            // Пришли клавишей Tab: выделено всё, и первая же буква заменит прежнее.
            let all = self.hands.is_walked(id) && !many;
            Some(Field::new(id, text, all, self.now()))
        })
    }

    /// Прокрутить длинную запись в поле высотой `page`; `tall`: сколько она занимает вся.
    pub fn roll_edit(&mut self, id: Id, way: Way, page: f32, tall: f32) {
        let id = part(id, 2);
        let at = self.hands.scrolls.get(&id).map_or(0.0, |scroll| scroll.at);
        self.scroll_to(id, way.from(at, page, (tall - page).max(0.0)));
    }

    /// Насколько прокручен текст, который не помещается по высоте.
    fn rolled(&mut self, id: Id, lay: &Lay, text: &str) -> f32 {
        let [_, tall] = self.measure(text, lay.style, lay.wide);
        if tall <= lay.area.h + 0.5 {
            return 0.0;
        }
        // Полоска стоит рядом с текстом, а не на нём.
        let area = Rect {
            w: lay.area.w + 12.0,
            ..lay.area
        };
        self.scroll(part(id, 2), area, tall)
    }

    /// Рука в тексте: щелчок ставит курсор, протянутое выделяется.
    fn lead(&mut self, field: &mut Field, touch: Touch, text: &str, lay: &Lay) {
        const DRAG: f32 = 3.0;
        if !touch.is_held() {
            return;
        }
        let shift = self.warmth(part(field.id, 3));
        let letters = self.spell(text, lay.style, lay.wide);
        let letters = &*letters;
        let under = |[x, y]: [f32; 2]| {
            let spot = [x - lay.at[0] + shift, (y - lay.at[1]) / lay.row];
            Rows { letters, text }.near(spot)
        };
        if let Some(press) = self.hands.pressed() {
            let to = under(touch.at);
            field.grip = Some((touch.at, false));
            field.word = None;
            field.caret.go_to(to, press == Press::Reach);
            if press == Press::Twice {
                let word = word_at(text, to.0);
                field.caret.choose(word.clone());
                field.word = Some(word);
            }
        }
        if let Some((from, led)) = field.grip {
            let to = under(touch.at);
            // Рука, которая только щёлкнула, чуть дрожит: это ещё не выделение.
            let far = (touch.at[0] - from[0]).hypot(touch.at[1] - from[1]);
            let led = led || far > DRAG;
            field.grip = Some((from, led));
            match &field.word {
                _ if !led => {}
                None => field.caret.go_to(to, true),
                Some(first) => {
                    let word = word_at(text, to.0);
                    let back = word.start < first.start;
                    let from = if back { first.end } else { first.start };
                    field.caret.go(from, false);
                    let to = if back { word.start } else { word.end };
                    field.caret.go(to, true);
                }
            }
        }
        if touch.grip == Grip::Dropped {
            field.grip = None;
        }
    }

    /// Разобрать набранное. Клавиши, которых поле не берёт, достаются остальным.
    fn write_in(
        &mut self,
        field: &mut Field,
        text: &mut String,
        ask: &EditAsk<'_>,
        lay: &Lay,
        out: &mut Edited,
    ) {
        let mut strokes = self.hands.strokes().take_all().into_iter();
        let mut rest = Vec::new();
        for stroke in strokes.by_ref() {
            let caret = &mut field.caret;
            out.changed |= match stroke {
                Stroke::Letter(letter) if letter.is_control() => false,
                Stroke::Letter(letter) => caret.put(text, letter.encode_utf8(&mut [0; 4])),
                Stroke::Paste(piece) => caret.put(text, flat(&piece, ask.many).text()),
                // Сам пробел приходит следом буквой.
                Stroke::Key(Key::Space | Key::Paste) => false,
                Stroke::Key(Key::Enter) if ask.many => caret.put(text, "\n"),
                Stroke::Key(Key::Enter) => {
                    out.entered = true;
                    break;
                }
                Stroke::Key(Key::Undo) => caret.turn_back(text, false),
                Stroke::Key(Key::Redo) => caret.turn_back(text, true),
                Stroke::Key(Key::All) => {
                    caret.choose(0..text.len());
                    false
                }
                Stroke::Key(Key::Copy) => {
                    self.copy(caret, text);
                    false
                }
                Stroke::Key(Key::Cut) => {
                    self.copy(caret, text);
                    caret.put(text, "")
                }
                Stroke::Key(Key::Erase(word)) => {
                    let to = caret.beside(text, false, word);
                    caret.erase_to(text, to)
                }
                Stroke::Key(Key::Delete(word)) => {
                    let to = caret.beside(text, true, word);
                    caret.erase_to(text, to)
                }
                Stroke::Key(key) => {
                    match key.walk().filter(|(to, _)| ask.many || !is_steep(*to)) {
                        Some((to, stretch)) => {
                            let letters = self.spell(text, lay.style, lay.wide);
                            let letters = &*letters;
                            let rows = Rows { letters, text };
                            caret.walk(&rows, to, stretch);
                        }
                        None => rest.push(stroke),
                    }
                    false
                }
            };
        }
        // Набранное после Enter пишут уже в другое поле.
        rest.extend(strokes);
        self.hands.strokes().give_back(rest);
    }

    fn copy(&mut self, caret: &Caret, text: &str) {
        let chosen = text.get(caret.chosen()).filter(|part| !part.is_empty());
        if let Some(chosen) = chosen {
            self.hands.copied = Some(Hidden::new(chosen.to_owned()));
        }
    }

    /// Курсор сдвинулся: показать то место, где он теперь.
    fn keep_seen(&mut self, field: &mut Field, text: &str, many: bool, lay: &Lay) {
        const EDGE: f32 = 6.0;
        let letters = self.spell(text, lay.style, lay.wide);
        let letters = &*letters;
        let rows = Rows { letters, text };
        let [x, row] = field.caret.place(&rows);
        if many {
            let gone = lay.area.y - lay.at[1];
            let (top, bottom) = (row * lay.row, (row + 1.0) * lay.row);
            if top < gone {
                self.scroll_to(part(field.id, 2), top);
            } else if bottom > gone + lay.area.h {
                self.scroll_to(part(field.id, 2), bottom - lay.area.h);
            }
            return;
        }
        let long = letters.last().map_or(0.0, |letter| letter.x + letter.wide);
        let far = (long + EDGE - lay.area.w).max(0.0);
        let least = x + EDGE - lay.area.w;
        field.shift = field
            .shift
            .clamp(least, (x - EDGE).max(least))
            .clamp(0.0, far);
        if field.grip.is_none() {
            // Под рукой строка едет плавно, а за буквами успевает сразу.
            self.set_spring(part(field.id, 3), field.shift);
        }
    }

    /// Буквы, выделенное и курсор.
    fn draw_text(&mut self, field: Option<&Field>, text: &str, ask: &EditAsk<'_>, lay: &Lay) {
        let (ink, soft) = (self.look.ink, self.look.soft);
        let Some(field) = field else {
            let (said, ink) = if text.is_empty() {
                (ask.hint, soft)
            } else {
                (text, ink)
            };
            let place = Rect::new(lay.at[0], lay.at[1], lay.area.w, lay.area.h);
            self.within(lay.area.inset(-2.0, 0.0), |ui| {
                ui.words(said, lay.style, place, ink);
            });
            return;
        };
        let shift = self.spring(part(field.id, 3), field.shift, 14.0);
        let [left, top] = [lay.at[0] - shift, lay.at[1]];
        let letters = self.spell(text, lay.style, lay.wide);
        let rows = Rows {
            letters: &letters,
            text,
        };
        let mint = self.look.mint;
        self.within(lay.area.inset(-4.0, 0.0), |ui| {
            for (row, [from, to]) in rows.cover(field.caret.chosen(), ask.size * 0.3) {
                let y = top + row as f32 * lay.row;
                ui.fill(Rect::new(left + from, y, to - from, lay.row), 3.0, mint);
            }
            let high = (rows.last() + 1) as f32 * lay.row;
            let place = Rect::new(left, top, lay.wide, high);
            if text.is_empty() {
                let place = Rect {
                    w: lay.area.w,
                    ..place
                };
                ui.words(ask.hint, lay.style, place, soft);
            } else {
                ui.words(text, lay.style, place, ink);
            }
            if ui.hands.listens() {
                let [x, row] = field.caret.place(&rows);
                // Пробелы в конце строки висят за краем, а курсор остаётся на виду.
                let at = [left + x.min(lay.wide), top + (row + 0.5) * lay.row];
                ui.draw_caret(at, lay.row, ui.now() - field.since);
            }
        });
    }

    /// Курсор: столбик живых точек, которые мигают вместе. `still`: сколько он стоит на месте.
    fn draw_caret(&mut self, [x, y]: [f32; 2], row: f32, still: f64) {
        const STEP: f32 = 3.6;
        const BEAT: f64 = 1.1;
        const LIT: f64 = 0.6;
        const TIRED: f64 = 12.0;
        let beat = still.rem_euclid(BEAT);
        // Про забытое поле мигать незачем: курсор просто горит, и окно спит.
        if still < TIRED {
            self.wake_in(if beat < LIT { LIT } else { BEAT } - beat);
            if beat >= LIT {
                return;
            }
        }
        let count = (row * 0.8 / STEP).round().max(2.0);
        let r = (row * 0.053).clamp(1.1, 1.5);
        for n in 0..count as usize {
            let down = (n as f32 - (count - 1.0) / 2.0) * STEP;
            self.dot([x - 0.3, y + down], r, self.look.live);
        }
    }
}

/// Вверх или вниз: там, где строка одна, идти некуда.
const fn is_steep(to: Walk) -> bool {
    matches!(to, Walk::Up | Walk::Down)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::{Hands, Letters, Scene};
    use crate::look::Look;

    /// Все буквы шириной в десять.
    struct Even;

    impl Letters for Even {
        fn measure(&mut self, text: &str, style: &Style, _wide: f32) -> [f32; 2] {
            [
                text.chars().count() as f32 * 10.0,
                style.size * style.lead * (1.0 + text.matches('\n').count() as f32),
            ]
        }
    }

    /// Два поля одно под другим и рука над ними.
    #[derive(Default)]
    struct Form {
        hands: Hands,
        scene: Scene,
        texts: [String; 2],
        now: f64,
        many: bool,
        /// Буфер Windows.
        clip: Hidden,
    }

    impl Form {
        fn frame(&mut self) -> [Edited; 2] {
            let look = Look::default().palette();
            let mut letters = Even;
            let ask = EditAsk {
                hint: "",
                size: 10.0,
                many: self.many,
            };
            loop {
                self.now += 0.016;
                self.hands.begin(self.now);
                if self.hands.wants_clip() {
                    self.hands.paste(&self.clip);
                }
                let mut ui = Ui::new(&mut self.scene, &mut self.hands, &look, &mut letters);
                let mut n = 0;
                let made = self.texts.each_mut().map(|text| {
                    n += 1;
                    let place = Rect::new(0.0, n as f32 * 40.0, 100.0, 30.0);
                    ui.edit(Id("поле", n), place, text, &ask)
                });
                self.clip = self.hands.take_copied().unwrap_or(self.clip.clone());
                // Набранное после Tab или щелчка ждёт следующего кадра.
                if self.hands.end() != Some(0.0) || made.iter().any(|m| m.entered) {
                    return made;
                }
            }
        }

        fn tap(&mut self, at: [f32; 2], how: Press) {
            self.hands.point(Some(at));
            self.hands.press_as(how);
            self.hands.release();
            self.frame();
        }

        fn write(&mut self, text: &str) {
            for letter in text.chars() {
                self.hands.write(letter);
            }
        }

        fn keys(&mut self, keys: &[Key]) {
            for key in keys {
                self.hands.key(*key);
            }
        }
    }

    #[test]
    fn letters_and_keys_stay_in_order_and_tab_changes_the_field() {
        let mut form = Form::default();
        form.tap([5.0, 50.0], Press::Once);
        form.write("дом");
        form.keys(&[Key::Left, Key::Left]);
        form.write("н");
        form.keys(&[Key::Tab(false)]);
        form.write("сад");
        form.frame();
        assert_eq!(form.texts, ["дном", "сад"]);
        // Пришли клавишей: прежнее выделено, и новое его заменяет.
        form.keys(&[Key::Tab(true)]);
        form.write("ели");
        let [first, second] = form.frame();
        assert_eq!(form.texts, ["ели", "сад"]);
        assert!(first.chosen && !second.chosen);
    }

    #[test]
    fn what_the_field_does_not_need_is_left_for_others() {
        let mut form = Form::default();
        form.keys(&[Key::Space]);
        assert!(!form.frame().iter().any(|made| made.changed));
        form.tap([5.0, 50.0], Press::Once);
        form.keys(&[Key::Space, Key::Up, Key::Escape]);
        form.write(" ");
        let (look, mut letters) = (Look::default().palette(), Even);
        form.hands.begin(form.now);
        let mut ui = Ui::new(&mut form.scene, &mut form.hands, &look, &mut letters);
        let ask = EditAsk {
            hint: "",
            size: 10.0,
            many: false,
        };
        let place = Rect::new(0.0, 40.0, 100.0, 30.0);
        let made = ui.edit(Id("поле", 1), place, &mut form.texts[0], &ask);
        assert!(made.changed && !ui.take_key(Key::Space));
        assert!(ui.take_key(Key::Up) && ui.take_key(Key::Escape));
        assert_eq!(ui.take_typed(), "");
        assert_eq!(form.texts[0], " ");
    }

    #[test]
    fn a_long_line_follows_the_caret_and_a_hand_reads_it_right() {
        let mut form = Form::default();
        form.tap([5.0, 50.0], Press::Once);
        form.write("абвгдежзиклмнопр");
        form.frame();
        // Видны последние буквы; щелчок у левого края попадает в них, а не в начало текста.
        form.tap([1.0, 50.0], Press::Once);
        form.write("-");
        form.frame();
        assert_eq!(form.texts[0], "абвгдеж-зиклмнопр");
        form.tap([50.0, 50.0], Press::Twice);
        form.keys(&[Key::Cut]);
        form.frame();
        assert_eq!(form.texts[0], "абвгдеж-");
        assert_eq!(form.clip.text(), "зиклмнопр");
        form.keys(&[Key::Undo]);
        form.frame();
        assert_eq!(form.texts[0], "абвгдеж-зиклмнопр");
    }

    #[test]
    fn a_paste_fits_the_field() {
        let mut form = Form::default();
        form.tap([5.0, 50.0], Press::Once);
        let page = "\u{202A}улица\r\nдом\t5\u{202C}\r\n";
        form.clip = Hidden::new(page.to_owned());
        form.keys(&[Key::Paste]);
        form.frame();
        assert_eq!(form.texts[0], "улица дом 5");
        form.many = true;
        form.clip = Hidden::new(page.to_owned());
        // Скопированное сразу же и вставляется, а не то, что лежало в буфере до него.
        form.keys(&[
            Key::All,
            Key::Paste,
            Key::All,
            Key::Cut,
            Key::Paste,
            Key::Enter,
        ]);
        let [made, _] = form.frame();
        assert_eq!(form.texts[0], "улица\nдом 5\n\n");
        assert!((made.high - (4.0 * 13.5 + THREAD)).abs() < 0.01 && !made.entered);
    }

    #[test]
    fn a_text_changed_by_someone_else_is_not_mixed_with_the_old_one() {
        let mut form = Form::default();
        form.tap([5.0, 50.0], Press::Once);
        form.write("берлин");
        form.frame();
        form.texts[0] = "я".to_owned();
        form.keys(&[Key::Undo]);
        form.write("!");
        form.frame();
        assert_eq!(form.texts[0], "я!");
    }
}
