//! Поправка хозяина: способ снимается, а новый доказывается заново.

use super::{Learned, MAX_SKILLS, SkillBook, evict_one, joined, slotted, unfit_line};
use crate::SkillError;
use crate::phrase::template;
use crate::skill::Skill;

/// Забракованных способов одной просьбы помним; дальше уходит самый старый.
const MAX_REJECTED: usize = 8;

/// Первая удача после поправки: ждёт второй, с другими данными.
#[derive(Debug)]
pub(super) struct Trial {
    pub(super) app: Box<str>,
    pub(super) key: Box<str>,
    /// План сам открывает своё место, см. [`Skill::anywhere`].
    pub(super) anywhere: bool,
    pub(super) plan: Vec<String>,
    pub(super) values: Vec<String>,
    /// Итог перечитан в программе и содержит данные просьбы.
    pub(super) read: bool,
    /// Хозяин сказал, что вышло верно.
    pub(super) vouched: bool,
}

impl Trial {
    /// Годится ли этот план, когда впереди `app`: тот, что сам открывает своё место, годится везде.
    fn fits(&self, app: &str) -> bool {
        self.anywhere || *self.app == *app
    }
}

impl SkillBook {
    /// Хозяин поправил дело с этой просьбой: её способ больше не идёт, а новый одной удачей не
    /// запомнится. `done`: строки, которыми дело было сделано; пусто, если их хранить нельзя.
    ///
    /// # Errors
    /// Ввод-вывод: книга не прочиталась или не записалась.
    pub fn doubt(
        &mut self,
        phrase: &str,
        app: &str,
        done: &[&str],
        now: u64,
    ) -> Result<(), SkillError> {
        let t = template(phrase);
        if t.key.is_empty() {
            return Ok(());
        }
        self.change(|book| {
            book.trials
                .retain(|x| !x.fits(app) || !joined(&x.key, &t.key));
            let known = |s: &Skill| s.fits(app) && joined(&s.key, &t.key);
            // Тот же, что нашла бы книга: выученный в самой программе ближе годного везде.
            let was = book.skills.iter().filter(|s| known(s));
            let was = was.min_by_key(|s| s.anywhere);
            // Способ шёл при любом окне: и снят он при любом.
            let anywhere = book.skills.iter().any(|s| known(s) && s.anywhere);
            // Пока новый не доказан, это всё та же поправка.
            let fixes = was.map_or(1, |s| s.fixes.saturating_add(u8::from(!s.doubted)));
            let mut rejected = was.map_or_else(Vec::new, |s| s.rejected.clone());
            let mut wrong: Vec<Box<str>> = done
                .iter()
                .filter(|l| !unfit_line(l))
                .map(|l| slotted(l, &t.values).into())
                .collect();
            if done.is_empty() || wrong.len() != done.len() {
                wrong = was.map_or_else(Vec::new, |s| s.lines.clone());
            }
            if !wrong.is_empty() && !rejected.contains(&wrong) {
                if rejected.len() >= MAX_REJECTED {
                    rejected.remove(0);
                }
                rejected.push(wrong);
            }
            book.skills.retain(|s| !known(s));
            if book.skills.len() >= MAX_SKILLS {
                evict_one(&mut book.skills);
            }
            book.skills.push(Skill {
                key: t.key.into(),
                phrase: t.text.into(),
                app: app.into(),
                anywhere,
                lines: Vec::new(),
                uses: 1,
                fails: 1,
                learned_at: now,
                used_at: now,
                taught: false,
                proof: 0,
                check: None,
                doubted: true,
                fixes,
                rejected,
            });
            book.persist()
        })
    }

    /// Запись о просьбе, которую поправил хозяин. Плану, который годится при любом окне
    /// (`anywhere`), мешает поправка в любой программе.
    pub(super) fn doubted(&self, app: &str, key: &str, anywhere: bool) -> Option<usize> {
        self.skills
            .iter()
            .position(|s| s.doubted && (anywhere || s.fits(app)) && joined(&s.key, key))
    }

    /// Доказанный способ на место забракованного; сколько раз поправляли, помнится.
    pub(super) fn replace_doubted(
        &mut self,
        at: usize,
        phrase: &str,
        app: &str,
        lines: &[&str],
        anywhere: bool,
        now: u64,
    ) -> Result<Learned, SkillError> {
        let was = self.skills.remove(at);
        if let Err(why) = self.put(phrase, app, lines, anywhere, now) {
            self.skills.insert(at, was);
            return Err(why);
        }
        let key = template(phrase).key;
        let found = |s: &&mut Skill| *s.app == *app && *s.key == *key;
        if let Some(s) = self.skills.iter_mut().find(found) {
            s.fixes = was.fixes;
            s.rejected = was.rejected;
            // Забракованное доходит сюда только со словом хозяина: теперь оно верное.
            let way = s.lines.clone();
            s.rejected.retain(|r| *r != way);
        }
        self.persist()?;
        Ok(Learned::Replaced)
    }

    /// Доказан ли план после поправки: второй раз вышел с другими данными, и оба раза итог прочитан
    /// или первый подтвердил хозяин. Нет: он ждёт такого раза. Просьбу без данных так не проверить.
    pub(super) fn tried_twice(&mut self, now: Trial) -> bool {
        let same = |x: &Trial| {
            (x.app == now.app || x.anywhere && now.anywhere) && joined(&x.key, &now.key)
        };
        let at = self.trials.iter().position(same);
        let before = at.map(|i| self.trials.swap_remove(i));
        let before = before.filter(|b| b.plan == now.plan && (b.read || b.vouched));
        let Some(before) = before else {
            self.trials.push(now);
            return false;
        };
        let other = !now.values.is_empty()
            && before
                .values
                .iter()
                .zip(&now.values)
                .all(|(old, new)| old != new);
        if other && (before.vouched || now.read) {
            return true;
        }
        self.trials.push(before);
        false
    }

    /// Хозяин подтвердил дело с этой просьбой. `false`: подтверждать нечего, способ не ждёт.
    pub fn vouch(&mut self, phrase: &str, app: &str) -> bool {
        let t = template(phrase);
        let waits = |x: &&mut Trial| x.fits(app) && joined(&x.key, &t.key) && x.values == t.values;
        let found = self.trials.iter_mut().find(waits);
        found.map(|x| x.vouched = true).is_some()
    }
}
