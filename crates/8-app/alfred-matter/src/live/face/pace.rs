//! Когда сменить то, что стоит на экране, когда оно уходит само и сколько до этого спать.

use super::super::alarm::Said;
use super::super::cast::{hold, patience, seen_for, stays};
use super::super::line::Wish;
use super::{Face, Job};

/// Лист, которому до места осталось столько секунд, ещё ни на что не похож.
const FAR: f64 = 0.5;

impl Face<'_> {
    /// Сколько ещё подождать, прежде чем браться за просьбу. `None`: браться не за что.
    pub(super) fn waits(&self) -> Option<f64> {
        if self.is_shown() || self.layer.is_hushed() || self.is_carrying() {
            return None;
        }
        // Лист, который ещё смыкается, другой лист не рвёт: иначе при быстрой речи не дочитать ни
        // одного. Собеседника, который ещё садится, тоже не дёргают.
        if self.goes_on() && self.layer.stage.is_pouring() {
            return None;
        }
        // Хозяин убрал это сам: ждать, пока он это рассмотрит, незачем. А руки ждут точек у окна
        // меньше секунды: пока прежнее долетит до своего места, оно уедет без них.
        let is_awaited = matches!(self.wanted, Wish::Carry(_));
        if self.since.is_infinite() || self.hurries || is_awaited {
            return Some(0.0);
        }
        let asked = self.since + hold(&self.shown, &self.wanted);
        let landed = self.show.landed().unwrap_or(self.landed);
        // «Сейчас посмотрю» ещё собирается в лист, а дело уже идёт: точки сворачивают к его сцене с
        // полдороги, и слова встают под ней.
        let turns = matches!((&self.shown, &self.wanted), (Wish::Say(_), Wish::Work(_)));
        if turns && landed > self.layer.now + FAR {
            return Some(0.0);
        }
        let [seen, still] = seen_for(&self.shown, &self.wanted);
        let seen = (landed + seen).max(self.show.still() + still);
        Some(asked.max(seen) - self.layer.now)
    }

    /// Просьба исполнена: на экране то, чего Альфред хотел.
    pub(super) fn stand(&mut self) {
        self.leaves = self.layer.now + stays(&self.wanted);
        self.shown = self.wanted.clone();
        self.hurries = false;
    }

    /// Показанное уходит само, когда вышел его срок и голос стих.
    pub(super) fn leave_in_time(&mut self) {
        let now = self.layer.now;
        if self.layer.is_hushed() && now - self.since > stays(&self.wanted) {
            // Игра шла дольше, чем это было бы на экране: после неё показывать уже нечего.
            self.want(Wish::Rest);
        }
        if now < self.leaves || !self.is_shown() {
            return;
        }
        let left = patience(&self.shown) - self.inbox.quiet();
        if left > 0.0 {
            self.leaves = now + left.max(0.1);
        } else {
            self.shut(Said::No);
            self.want(Wish::Rest);
        }
    }

    pub(super) fn sleep(&mut self) {
        let busy = !matches!(self.job, Job::Nothing);
        let limit = match self.waits() {
            // Подмастерье и новая просьба позвонят сами.
            _ if busy => f64::INFINITY,
            Some(wait) => wait,
            None if self.shown == Wish::Rest => f64::INFINITY,
            None => self.leaves - self.layer.now,
        };
        let limit = limit.min(self.show.waits(self.layer.now));
        let limit = limit.min(self.next_scene_in());
        self.layer.sleep(limit, !busy);
    }
}
