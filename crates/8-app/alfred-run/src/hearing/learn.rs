//! Обучение на поправках: поправил ли хозяин прошлую фразу, какой вариант выбрал, что запомнить.

use super::text::{diff_segments, strip_correction, words_of};
use super::{
    CORRECTION_WINDOW, Clarify, FIRST_WORDS, Hearing, Instant, LESSON_MIN_SIMILARITY, Last,
    PICK_MARGIN, PICK_THRESHOLD, REPLY_FILL, SECOND_WORDS, key_of_phrase,
};

impl Hearing {
    /// Хозяин поправляет прошлую фразу: в окне исправления, начало «нет, я сказал» либо прошлая
    /// не удалась, и отличия узкие и звучат похоже (иначе это просто другая просьба).
    pub(super) fn is_correction(&mut self, body: &str, prefixed: bool) -> bool {
        let Some(last) = &self.last else {
            return false;
        };
        if last.at.elapsed() > CORRECTION_WINDOW || (!prefixed && last.ok) {
            return false;
        }
        let diffs = diff_segments(&last.raw, body);
        !diffs.is_empty()
            && diffs.iter().all(|(a, b)| {
                self.matcher
                    .similarity(&key_of_phrase(a), &key_of_phrase(b))
                    >= LESSON_MIN_SIMILARITY
            })
    }

    /// Пара «как услышали → что имелось в виду» для выбранного варианта, если слово в словаре.
    pub(super) fn lesson(&self, heard_seg: &str, chosen: &str) -> Option<(String, String)> {
        // `heard_seg` — кусок текста основного слуха; выучиваем звучание того, что он написал.
        (self.hot.contains(chosen) && !self.hot.contains(heard_seg) && !self.hot.guards(heard_seg))
            .then(|| (key_of_phrase(heard_seg), chosen.to_owned()))
    }

    /// Какой вариант выбрал хозяин. `None`, если ответ не похож ни на один или в нём есть слова
    /// не про выбор: «открой второй результат», «закрой блокнот» это новая просьба, а не ответ.
    pub(super) fn pick(&mut self, c: &Clarify, reply: &str) -> Option<usize> {
        let words = words_of(strip_correction(reply).0);
        // «Не блокнот», «нет, не второй», «блокнот нет»: названо то, от чего хозяин отказался.
        let refused = words.iter().any(|w| w == "не") || words.last().is_some_and(|w| w == "нет");
        if words.is_empty() || words.len() > 4 || refused {
            return None;
        }
        let words: Vec<String> = words
            .into_iter()
            .filter(|w| !REPLY_FILL.contains(&w.as_str()))
            .collect();
        if let [w] = words.as_slice() {
            if FIRST_WORDS.contains(&w.as_str()) {
                return Some(0);
            }
            if SECOND_WORDS.contains(&w.as_str()) {
                return Some(1);
            }
        }
        let joined = key_of_phrase(&words.join(" "));
        let mut scores: Vec<f32> = Vec::with_capacity(c.options.len());
        for o in &c.options {
            let label = key_of_phrase(&o.label);
            let mut best = self
                .matcher
                .similarity_at_least(&joined, &label, PICK_THRESHOLD);
            for w in &words {
                let k = key_of_phrase(w);
                best = best.max(self.matcher.similarity_at_least(&k, &label, PICK_THRESHOLD));
            }
            scores.push(best);
        }
        let (bi, bs) = scores
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, s)| (i, *s))?;
        let second = scores
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != bi)
            .map(|(_, s)| *s)
            .fold(0.0_f32, f32::max);
        if bs < PICK_THRESHOLD || bs - second < PICK_MARGIN {
            return None;
        }
        // Остальные слова ответа обязаны быть из самой предложенной фразы: «открой блокнот».
        let chosen = &c.options[bi];
        let offered = words_of(&chosen.text);
        let parts: Vec<String> = words_of(&chosen.label)
            .iter()
            .map(|p| key_of_phrase(p))
            .collect();
        words
            .iter()
            .all(|w| {
                let k = key_of_phrase(w);
                offered.contains(w)
                    || parts
                        .iter()
                        .any(|p| self.matcher.similarity(&k, p) >= PICK_THRESHOLD)
            })
            .then_some(bi)
    }

    /// Пары для запоминания, если фраза похожа на исправление предыдущей.
    pub(super) fn lessons_for(&mut self, body: &str, prefixed: bool) -> Vec<(String, String)> {
        let Some(last) = self.last.take() else {
            return Vec::new();
        };
        if last.at.elapsed() > CORRECTION_WINDOW || (!prefixed && last.ok) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (heard, intended) in diff_segments(&last.raw, body) {
            let (kh, ki) = (key_of_phrase(&heard), key_of_phrase(&intended));
            if kh.is_empty()
                || kh == ki
                || self.hot.contains(&heard)
                || self.hot.guards(&heard)
                || !self.hot.contains(&intended)
                || self.matcher.similarity(&kh, &ki) < LESSON_MIN_SIMILARITY
            {
                continue;
            }
            out.push((kh, intended));
        }
        out
    }

    /// Запомнить итог хода: следующая фраза может оказаться его исправлением.
    pub(crate) fn after_turn(&mut self, raw: &str, ok: bool) {
        self.last = Some(Last {
            raw: raw.to_owned(),
            ok,
            at: Instant::now(),
        });
    }

    /// Записать выученное после удачного хода. Возвращает, сколько пар новых.
    pub(crate) fn commit(&mut self, lessons: &[(String, String)]) -> usize {
        let mut fresh = 0;
        for (k, t) in lessons {
            if self.learned.insert(k, t) {
                fresh += 1;
            }
            if let Some(s) = self.store.as_mut() {
                // Диск не должен ронять цикл: сбой записи оставляет исправление только в памяти.
                let _ = s.record(k, t);
            }
        }
        fresh
    }
}
