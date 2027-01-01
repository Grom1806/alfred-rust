//! Вид звонка: время точками, о чём напомнить и «Стоп» во всю ширину.
//!
//! Удар звонка видно: от колокольчика по всем точкам окна пробегает волна. Между ударами окно стоит и
//! компьютер не занимает.

use super::{Card, Ring, What};
use crate::frame::SIGN;
use crate::kit::{Id, Rect, Style, Touch, Ui, grains};

/// Ширина окна.
pub(super) const WIDE: f32 = 400.0;

const PAD: f32 = 24.0;
/// Где под строкой названия стоит время и какой оно высоты.
const TIME: f32 = 54.0;
const SIZE: f32 = 88.0;
/// Где начинаются слова.
const WORDS: f32 = TIME + SIZE * 0.9 + 6.0;
const LINE: f32 = 25.0;
/// Столько знаков в строке помещается всегда.
const ROW: usize = 32;
/// Строка о прежнем звонке.
const WAS: f32 = 22.0;
/// Нить с ударами и воздух вокруг неё.
const THREAD: f32 = 40.0;
const BUTTON: f32 = 46.0;
const UNDER: f32 = 22.0;

/// Удар раз в столько секунд, как и сам звук в `alfred-run`.
const PERIOD: f32 = 2.0;
/// Столько волна идёт через окно, и с такой скоростью.
const AIR: f32 = 1.1;
const SPEED: f32 = 480.0;
/// Точка нити это удар: кончатся точки, и звонок замолчит.
const STRIKES: usize = 60;

/// Высота слов: строки в ней считаны с запасом, чтобы окно знало свой размер до первого кадра.
fn tall(words: &str) -> f32 {
    words.chars().count().div_ceil(ROW) as f32 * LINE
}

/// Высота окна для этого звонка.
pub(super) fn high(ring: &Ring) -> f32 {
    let before = ring.before.len() as f32 * WAS;
    WORDS + tall(ring.words()) + before + THREAD + BUTTON + UNDER
}

/// Волна от удара: как далеко от колокольчика она сейчас. `None`: волны нет.
#[derive(Clone, Copy)]
struct Wave(Option<f32>);

impl Wave {
    /// Насколько волна подняла точку в этом месте, от 0 до 1.
    fn lifts(self, [x, y]: [f32; 2]) -> f32 {
        let far = (x - SIGN[0]).hypot(y - SIGN[1]);
        self.0
            .map_or(0.0, |front| (-((far - front) / 34.0).powi(2)).exp())
    }
}

/// «Раньше в 8:00: принять таблетки».
fn was(card: &Card) -> String {
    let what = match (card.text.text(), card.what) {
        ("", What::Alarm) => "будильник",
        ("", What::Timer) => "таймер",
        (text, _) => text,
    };
    format!("Раньше в {}: {what}", card.at)
}

impl Ring {
    /// Сколько секунд назад был последний удар и сколько их всего. `None`: уже отзвенело.
    fn beat(&self, now: f64) -> Option<(f32, usize)> {
        let age = (now - self.since.unwrap_or(now)) as f32;
        (!self.card.missed).then(|| (age % PERIOD, (age / PERIOD) as usize))
    }

    /// Колокольчик. На ударе его язычок качается.
    pub(super) fn bell(&self, ui: &mut Ui<'_>, [x, y]: [f32; 2]) {
        const MAP: [&[u8; 9]; 7] = [
            b"....#....",
            b"..##.##..",
            b"..#...#..",
            b"..#...#..",
            b".##...##.",
            b"#########",
            b"....o....",
        ];
        const STEP: f32 = 2.7;
        let (ink, live) = (ui.look.ink, ui.look.live);
        let sway = match self.beat(ui.now()) {
            Some((since, _)) if ui.may_move() => (since * 15.0).sin() * (-since * 3.2).exp(),
            _ => 0.0,
        };
        for (row, line) in MAP.iter().enumerate() {
            for (col, what) in line.iter().enumerate() {
                let at = [x + (col as f32 - 4.0) * STEP, y + (row as f32 - 3.0) * STEP];
                match what {
                    b'#' => ui.dot(at, 1.1, ink),
                    b'o' => ui.dot([at[0] + sway * 5.0, at[1] + 0.6], 2.2, live),
                    _ => {}
                }
            }
        }
    }

    /// Нарисовать окно. `true`: хозяин его нажал. Нажать можно где угодно: спросонья в кнопку не
    /// попадают.
    pub(super) fn show(&self, ui: &mut Ui<'_>, body: Rect) -> bool {
        let beat = self.beat(ui.now());
        let mut wave = Wave(None);
        if let Some((since, _)) = beat {
            if since < AIR && ui.may_move() {
                wave = Wave(Some(since * SPEED));
                ui.stay_awake();
            } else {
                ui.wake_in(f64::from(PERIOD - since));
            }
        }
        let wide = body.w - PAD * 2.0;
        let touch = ui.button(Id("ring stop", 0), body.inset(PAD - 8.0, 8.0));
        self.time(ui, touch, wave);
        let mut y = WORDS;
        let ink = ui.look.ink;
        let words = Rect::new(PAD, y, wide, tall(self.words()));
        ui.words(self.words(), Style::new(18.0).strong().lines(4), words, ink);
        y = words.bottom();
        let quiet = ui.look.soft.mix(ink, 0.25);
        for card in &self.before {
            let place = Rect::new(PAD, y, wide, WAS);
            ui.words(&was(card), Style::new(14.5), place, quiet);
            y += WAS;
        }
        let thin = Rect::new(PAD, body.bottom() - UNDER - BUTTON - THREAD, wide, THREAD);
        let name = if let Some((_, strikes)) = beat {
            thread(ui, thin, strikes, wave);
            "Стоп"
        } else {
            let said = "Звенел две минуты, никто не отозвался";
            ui.line_in(said, Style::new(14.5), thin, quiet);
            "Понятно"
        };
        let place = Rect::new(PAD, thin.bottom(), wide, BUTTON);
        ui.grainy(Id("ring push", 0), place, name, touch, |at| wave.lifts(at));
        touch.clicked
    }

    /// Который был час, а у звенящего таймера ноль: его время вышло.
    fn time(&self, ui: &mut Ui<'_>, touch: Touch, wave: Wave) {
        let is_zero = self.card.what == What::Timer && !self.card.missed;
        let text = if is_zero { "0:00" } else { &*self.card.at };
        let Some((dots, _)) = grains(text, SIZE) else {
            return;
        };
        let (ink, live) = (ui.look.ink, ui.look.live);
        for [x, y, r] in dots {
            let at = ui.parted([PAD - 5.0 + x, TIME + y], SIZE * 0.5, touch);
            let lift = wave.lifts(at);
            ui.dot(at, r * (1.0 + 0.35 * lift), ink.mix(live, lift));
        }
    }
}

/// Нить: прошедшие удары бледные, впереди тёмные.
fn thread(ui: &mut Ui<'_>, place: Rect, strikes: usize, wave: Wave) {
    let (ink, pale, live) = (ui.look.ink, ui.look.rail, ui.look.live);
    let step = place.w / STRIKES as f32;
    for n in 0..STRIKES {
        let at = [place.x + (n as f32 + 0.5) * step, place.center()[1]];
        let lift = wave.lifts(at);
        let (r, paint) = if n < strikes {
            (1.05, pale)
        } else {
            (1.75, ink)
        };
        ui.dot(at, r + lift * 1.3, paint.mix(live, lift));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hidden::Hidden;

    #[test]
    fn an_earlier_ring_is_named_by_its_time_and_words() {
        let card = |what, text: &str| Card {
            what,
            at: "8:00".to_owned(),
            text: Hidden::new(text.to_owned()),
            missed: true,
            here: false,
        };
        let pills = card(What::Alarm, "Принять таблетки");
        assert_eq!(was(&pills), "Раньше в 8:00: Принять таблетки");
        assert_eq!(was(&card(What::Timer, "")), "Раньше в 8:00: таймер");
    }

    #[test]
    fn every_hour_has_its_dots() {
        for at in ["0:00", "8:05", "23:59"] {
            let (_, wide) = grains(at, SIZE).unwrap();
            assert!(wide < WIDE - PAD * 2.0, "{at}: {wide}");
        }
    }
}
