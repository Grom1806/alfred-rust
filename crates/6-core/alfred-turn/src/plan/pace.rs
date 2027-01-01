//! Сколько дело может идти: ответов мозга и времени.
//!
//! Настоящее дело в незнакомой программе это десять и двадцать шагов, и после каждого второго мозг
//! смотрит на экран. Пределы стоят только против дела, которое само не кончится. О последнем
//! ответе мозг узнаёт заранее: он успевает договорить, а не обрывается на полуслове.

use std::time::Duration;

/// Сколько раз за одно дело мозг может ответить.
pub const MAX_ROUNDS: u32 = 25;
/// Столько ответов у дела есть всегда, даже если программа медленная и срок вышел.
const SURE_ROUNDS: u32 = 8;
/// Сколько дело идёт по часам, не считая ожиданий, о которых попросил мозг.
const MAX_TIME: Duration = Duration::from_secs(180);
/// Сколько таких ожиданий прощается за дело.
const MAX_WAITED: Duration = Duration::from_secs(600);
/// Когда хозяин слышит, что дело ещё идёт.
const NOTICE: Duration = Duration::from_secs(60);

/// Почему дело кончается раньше, чем его закончил мозг.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Why {
    /// Вышли ответы или время.
    Long,
    /// Одни и те же шаги на одном и том же экране.
    Circle,
}

/// Счёт одного дела.
#[derive(Debug, Default)]
pub(super) struct Pace {
    /// Когда начался первый круг, по часам движка.
    began: Option<Duration>,
    waited: Duration,
    noticed: bool,
    /// Круг, который станет последним, и причина.
    closing: Option<(u32, Why)>,
}

impl Pace {
    /// Начало круга. Истина: пора сказать хозяину, что дело ещё идёт. Один раз за дело.
    pub(super) fn begin(&mut self, round: u32, now: Duration) -> bool {
        let began = *self.began.get_or_insert(now);
        let worked = now
            .saturating_sub(began)
            .saturating_sub(self.waited.min(MAX_WAITED));
        let next = round + 1;
        if next >= MAX_ROUNDS || next >= SURE_ROUNDS && worked >= MAX_TIME {
            self.close_at(next, Why::Long);
        }
        let notice = !self.noticed && worked >= NOTICE;
        self.noticed |= notice;
        notice
    }

    /// Мозг попросил подождать программу: это не работа над делом.
    pub(super) fn waits(&mut self, time: Duration) {
        self.waited = self.waited.saturating_add(time);
    }

    /// Круг `round` последний. Решённое раньше не отодвигается.
    pub(super) fn close_at(&mut self, round: u32, why: Why) {
        if self.closing.is_none_or(|(at, _)| round < at) {
            self.closing = Some((round, why));
        }
    }

    /// Последний ли это круг и почему.
    pub(super) fn closed(&self, round: u32) -> Option<Why> {
        self.closing
            .filter(|(at, _)| round >= *at)
            .map(|(_, why)| why)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn at(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    #[test]
    fn a_long_deed_is_told_about_its_last_reply_one_reply_ahead() {
        // Каждый круг минута: восемь кругов дело получает всё равно.
        let mut p = Pace::default();
        let told: Vec<bool> = (1..=7).map(|r| p.begin(r, at(u64::from(r) * 60))).collect();
        assert_eq!(told.iter().filter(|t| **t).count(), 1);
        assert_eq!((p.closed(7), p.closed(8)), (None, Some(Why::Long)));
        // Быстрое дело упирается только в число ответов.
        let mut p = Pace::default();
        for r in 1..MAX_ROUNDS {
            assert!(!p.begin(r, at(u64::from(r))));
            assert_eq!(p.closed(r), None);
        }
        assert_eq!(p.closed(MAX_ROUNDS), Some(Why::Long));
    }

    #[test]
    fn waiting_for_the_program_is_not_the_deed() {
        let mut p = Pace::default();
        for r in 1..=9 {
            p.begin(r, at(u64::from(r) * 60));
            p.waits(at(55));
        }
        assert_eq!(p.closed(10), None);
    }
}
