//! Расписание: чистая арифметика времени. Время — секунды Unix (UTC); местное смещение
//! приходит от вызывающего функцией «момент UTC -> минуты к востоку», чтобы переход на летнее
//! время считался верно без базы часовых поясов.

use serde::{Deserialize, Serialize};

const DAY: i64 = 86_400;

/// Дни недели маской: бит 0 — понедельник, бит 6 — воскресенье.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Weekdays(u8);

impl Weekdays {
    /// Все семь дней.
    pub const ALL: Self = Self(0x7F);
    /// Понедельник-пятница.
    pub const WORKDAYS: Self = Self(0x1F);

    /// Из номеров дней (0 — понедельник); лишние номера игнорируются.
    pub fn from_days(days: &[u8]) -> Self {
        Self(days.iter().filter(|d| **d < 7).fold(0, |m, d| m | (1 << d)))
    }

    /// Из маски: бит 0 — понедельник.
    pub const fn from_mask(mask: u8) -> Self {
        Self(mask & 0x7F)
    }

    /// Маска: бит 0 — понедельник.
    pub const fn mask(self) -> u8 {
        self.0
    }

    /// Входит ли день `d` (0 — понедельник).
    pub fn contains(self, d: u8) -> bool {
        d < 7 && self.0 & (1 << d) != 0
    }

    /// Пусто ли.
    pub fn is_empty(self) -> bool {
        self.0.trailing_zeros() >= 7
    }
}

/// Когда запускать задачу.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Schedule {
    /// Один раз в момент `.0`.
    At(i64),
    /// Каждые `secs` секунд, считая от `from`.
    Every {
        /// Период, секунд (0 считается как 1).
        secs: u64,
        /// Опорный момент.
        from: i64,
    },
    /// Каждый подходящий день в `minute_of_day` по местному времени.
    Daily {
        /// Минута суток 0..1440.
        minute_of_day: u16,
        /// Дни недели.
        weekdays: Weekdays,
    },
    /// После события вида `app_closed:telegram`, `file_appeared:<dir>`, `idle`.
    After(Box<str>),
    /// После события, но не позже `until`: дальше ждать бросаем и говорим об этом.
    AfterBy {
        /// Событие, как в [`Schedule::After`].
        event: Box<str>,
        /// Крайний срок, секунды Unix.
        until: i64,
    },
}

impl Schedule {
    /// Ежедневно в `hh:mm` по выбранным дням.
    pub fn daily(hh: u16, mm: u16, weekdays: Weekdays) -> Self {
        Self::Daily {
            minute_of_day: (hh * 60 + mm).min(1439),
            weekdays,
        }
    }

    /// До какого момента ждём события, если срок назначен.
    pub const fn gives_up_at(&self) -> Option<i64> {
        match self {
            Self::AfterBy { until, .. } => Some(*until),
            _ => None,
        }
    }

    /// Повторяется ли после выполнения.
    pub fn repeats(&self) -> bool {
        matches!(self, Self::Every { .. } | Self::Daily { .. })
    }

    /// Первый срок не раньше `from`. `None` для событийного расписания и пустых дней недели.
    /// Прошедший `At` возвращается как есть: задача просрочена и запускается сразу.
    pub fn next_fire(&self, from: i64, offset: &dyn Fn(i64) -> i32) -> Option<i64> {
        match self {
            Self::At(t) => Some(*t),
            Self::Every { secs, from: start } => {
                if from <= *start {
                    return Some(*start);
                }
                let step = i64::try_from((*secs).max(1)).unwrap_or(i64::MAX);
                let n = (from - start + step - 1) / step;
                Some(start.saturating_add(n.saturating_mul(step)))
            }
            Self::Daily {
                minute_of_day,
                weekdays,
            } => daily_next(from, i64::from(*minute_of_day), *weekdays, offset),
            Self::After(_) | Self::AfterBy { .. } => None,
        }
    }
}

fn daily_next(
    from: i64,
    minute: i64,
    weekdays: Weekdays,
    offset: &dyn Fn(i64) -> i32,
) -> Option<i64> {
    if weekdays.is_empty() {
        return None;
    }
    let local = from + i64::from(offset(from)) * 60;
    let day0 = local.div_euclid(DAY);
    // 9 суток покрывают любой сдвиг на сутки из-за часовых поясов и пропущенных дней недели.
    (0..=9).find_map(|d| {
        let day = day0 + d;
        // 1970-01-01 — четверг (3 при понедельнике = 0).
        let wd = u8::try_from((day + 3).rem_euclid(7)).unwrap_or(0);
        if !weekdays.contains(wd) {
            return None;
        }
        let utc = local_to_utc(day * DAY + minute * 60, offset);
        (utc >= from).then_some(utc)
    })
}

/// Момент, когда в местный день с номером `day` (от 1970-01-01) часы покажут `minute`.
pub(crate) fn local_moment(day: i64, minute: i64, offset: &dyn Fn(i64) -> i32) -> i64 {
    local_to_utc(day * DAY + minute * 60, offset)
}

/// Местное -> UTC. При «лишнем» часе осени берётся первое вхождение, при «пропавшем» часе
/// весны срок сдвигается на час вперёд (стенные часы показывают 03:30 вместо 02:30).
fn local_to_utc(local: i64, offset: &dyn Fn(i64) -> i32) -> i64 {
    let guess = local - i64::from(offset(local)) * 60;
    let o1 = offset(guess);
    let u1 = local - i64::from(o1) * 60;
    let o2 = offset(u1);
    if o1 == o2 {
        return u1;
    }
    let u2 = local - i64::from(o2) * 60;
    if offset(u2) == o2 { u2 } else { u1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRI: i64 = 1_704_412_800; // 2024-01-05 00:00 UTC, пятница
    const H: i64 = 3600;

    fn utc(_: i64) -> i32 {
        0
    }

    #[test]
    fn at_returns_itself() {
        assert_eq!(Schedule::At(5).next_fire(100, &utc), Some(5));
    }

    #[test]
    fn every_aligns_to_grid() {
        let s = Schedule::Every {
            secs: 60,
            from: 1000,
        };
        assert_eq!(s.next_fire(500, &utc), Some(1000));
        assert_eq!(s.next_fire(1000, &utc), Some(1000));
        assert_eq!(s.next_fire(1001, &utc), Some(1060));
        assert_eq!(s.next_fire(1120, &utc), Some(1120));
    }

    #[test]
    fn daily_across_midnight() {
        let s = Schedule::daily(0, 10, Weekdays::ALL);
        // в 23:45 ближайшие 00:10 — завтра
        assert_eq!(
            s.next_fire(FRI + 23 * H + 2700, &utc),
            Some(FRI + DAY + 600)
        );
        let s = Schedule::daily(23, 30, Weekdays::ALL);
        assert_eq!(
            s.next_fire(FRI + 23 * H + 2700, &utc),
            Some(FRI + DAY + 23 * H + 1800)
        );
        assert_eq!(s.next_fire(FRI + 10 * H, &utc), Some(FRI + 23 * H + 1800));
    }

    #[test]
    fn daily_weekdays_skip_weekend() {
        let s = Schedule::daily(9, 0, Weekdays::WORKDAYS);
        // пятница 10:00 -> понедельник 09:00
        assert_eq!(s.next_fire(FRI + 10 * H, &utc), Some(FRI + 3 * DAY + 9 * H));
        let sat = Schedule::daily(9, 0, Weekdays::from_days(&[5]));
        assert_eq!(sat.next_fire(FRI, &utc), Some(FRI + DAY + 9 * H));
        assert_eq!(
            Schedule::daily(9, 0, Weekdays::from_days(&[])).next_fire(FRI, &utc),
            None
        );
    }

    #[test]
    fn daily_uses_local_offset() {
        // UTC+3: 09:00 местного = 06:00 UTC
        let plus3 = |_: i64| 180;
        let s = Schedule::daily(9, 0, Weekdays::ALL);
        assert_eq!(s.next_fire(FRI, &plus3), Some(FRI + 6 * H));
        // отрицательное смещение, срок попадает на сутки вперёд по UTC
        let minus5 = |_: i64| -300;
        let s = Schedule::daily(22, 0, Weekdays::ALL);
        assert_eq!(s.next_fire(FRI, &minus5), Some(FRI + 3 * H));
    }

    #[test]
    fn daily_survives_dst_changes() {
        // Нью-Йорк-подобно: до t_spring UTC-5, после UTC-4; до t_fall снова UTC-5 после.
        let t_spring = FRI + 10 * DAY + 7 * H;
        let t_fall = FRI + 100 * DAY + 6 * H;
        let off = move |u: i64| {
            if u >= t_spring && u < t_fall {
                -240
            } else {
                -300
            }
        };
        for (hh, mm) in [(2, 30), (1, 30), (12, 0)] {
            let s = Schedule::daily(hh, mm, Weekdays::ALL);
            let mut prev = s.next_fire(FRI, &off).unwrap();
            for _ in 0..140 {
                let next = s.next_fire(prev + 1, &off).unwrap();
                let gap = next - prev;
                assert!((23 * H..=25 * H).contains(&gap), "gap {gap} at {hh}:{mm}");
                prev = next;
            }
        }
        // обычный день после перехода: 12:00 местного = 16:00 UTC
        let s = Schedule::daily(12, 0, Weekdays::ALL);
        assert_eq!(
            s.next_fire(t_spring + DAY, &off).map(|t| t.rem_euclid(DAY)),
            Some(16 * H)
        );
    }

    #[test]
    fn after_has_no_time() {
        assert_eq!(Schedule::After("idle".into()).next_fire(0, &utc), None);
    }
}
