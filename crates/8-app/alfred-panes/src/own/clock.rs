//! Часы: который час и какой день. Часового пояса здесь не знают: его говорит Windows.

use std::time::{SystemTime, UNIX_EPOCH};

use super::piece::{Caption, Desk, Piece, Tie, digits_fit, digits_high, id};
use super::time::{BEADS, THREAD, thread};
use crate::kit::{Rect, Style, Ui};

const DAY: f64 = 86_400.0;

/// Время суток и дата.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Day {
    hour: u32,
    minute: u32,
    second: f64,
    /// Понедельник это ноль.
    week: usize,
    month: usize,
    date: u32,
}

impl Day {
    /// Сейчас там, где часы впереди Гринвича на столько секунд.
    fn now(offset: f64) -> Self {
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        Self::of(since.map_or(0.0, |since| since.as_secs_f64()) + offset)
    }

    fn of(secs: f64) -> Self {
        let whole = (secs / DAY).floor();
        let rest = secs - whole * DAY;
        let days = whole as i64;
        // Счёт дней по четырёмстам годам: в них всегда одинаковое число дней, а год для удобства
        // начинается с марта, чтобы лишний день февраля был последним.
        let shifted = days + 719_468;
        let era = shifted.rem_euclid(146_097);
        let year = (era - era / 1_460 + era / 36_524 - era / 146_096) / 365;
        let in_year = era - (365 * year + year / 4 - year / 100);
        let month = (5 * in_year + 2) / 153;
        Self {
            hour: (rest / 3_600.0) as u32,
            minute: (rest / 60.0) as u32 % 60,
            second: rest % 60.0,
            week: (days + 3).rem_euclid(7) as usize,
            month: (month as usize + 2) % 12,
            date: (in_year - (153 * month + 2) / 5 + 1) as u32,
        }
    }

    /// «четверг, 24 декабря».
    fn name(&self) -> String {
        const WEEK: [&str; 7] = [
            "понедельник",
            "вторник",
            "среда",
            "четверг",
            "пятница",
            "суббота",
            "воскресенье",
        ];
        const MONTHS: [&str; 12] = [
            "января",
            "февраля",
            "марта",
            "апреля",
            "мая",
            "июня",
            "июля",
            "августа",
            "сентября",
            "октября",
            "ноября",
            "декабря",
        ];
        let week = WEEK.get(self.week).copied().unwrap_or_default();
        let month = MONTHS.get(self.month).copied().unwrap_or_default();
        format!("{week}, {} {month}", self.date)
    }
}

/// Часы. Здешнее время или время города, про который Альфред знает, насколько он впереди Гринвича.
pub(super) struct Clock {
    n: usize,
    name: Caption,
    /// Крупнее цифры не бывают.
    most: f32,
    utc: Option<f64>,
}

impl Clock {
    /// Высота строки с числом и днём недели.
    const DATE: f32 = 24.0;

    pub(super) fn new(n: usize, name: String, utc: Option<f64>) -> Self {
        Self {
            n,
            name: Caption::new(name),
            most: 0.0,
            utc,
        }
    }
}

impl Piece for Clock {
    fn high(&mut self, ui: &mut Ui<'_>, wide: f32) -> f32 {
        let size = digits_fit(ui, "00:00", wide, self.most);
        self.name.high(ui) + digits_high(size * ui.look.text) + THREAD + Self::DATE
    }

    fn asks(&self, ui: &mut Ui<'_>, wide: f32, most: f32) -> Tie {
        Tie {
            most: digits_fit(ui, "00:00", wide, most),
            named: self.utc.is_some() && !self.name.text.is_empty(),
        }
    }

    fn tie(&mut self, tie: Tie) {
        if self.utc.is_none() {
            // Рядом с часами другого города своим тоже нужно имя.
            let here = if tie.named { "Здесь" } else { "" };
            here.clone_into(&mut self.name.text);
        }
        self.name.tie(tie);
        self.most = tie.most;
    }

    fn least(&self) -> f32 {
        140.0
    }

    fn draw(&mut self, ui: &mut Ui<'_>, place: Rect, desk: &mut Desk) {
        let (ink, soft, live) = (ui.look.ink, ui.look.soft, ui.look.live);
        let day = Day::now(self.utc.map_or_else(desk.offset, |hours| hours * 3_600.0));
        let mut y = self.name.draw(ui, place).y;
        let size = digits_fit(ui, "00:00", place.w, self.most);
        let left = place.x - size * 0.06;
        let text = format!("{}:{:02}", day.hour, day.minute);
        ui.digits(id("clock", self.n, 0), [left, y], &text, size, ink);
        y += digits_high(size * ui.look.text);
        let thin = Rect::new(place.x, y, place.w, THREAD);
        let share = day.second.floor() as f32 / (BEADS - 1) as f32;
        thread(ui, id("thread", self.n, 0), thin, share, live, None);
        ui.wake_in(1.001 - day.second.fract());
        let date = Rect::new(place.x, y + THREAD, place.w, Self::DATE);
        ui.words(&day.name(), Style::new(16.0), date, soft);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_right_around_the_end_of_february_and_of_the_year() {
        let named = |secs: f64| Day::of(secs).name();
        assert_eq!(named(0.0), "четверг, 1 января");
        assert_eq!(named(1_709_164_800.0), "четверг, 29 февраля");
        assert_eq!(named(1_709_251_200.0), "пятница, 1 марта");
        assert_eq!(named(1_798_761_599.0), "четверг, 31 декабря");
        let day = Day::of(1_798_122_645.5);
        assert_eq!((day.hour, day.minute, day.second), (14, 30, 45.5));
        assert_eq!(day.name(), "четверг, 24 декабря");
    }
}
