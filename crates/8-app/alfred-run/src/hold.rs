//! Как долго частичный текст держится без изменений: основа раннего исполнения и спекуляции.
//!
//! Устойчивый кусок слуха приходит, как только две гипотезы подряд совпали, то есть почти сразу.
//! Начинать по нему необратимое для денег и токенов нельзя: хозяин мог просто вдохнуть. Поэтому
//! кусок становится «кандидатом» и ждёт, пока вся текущая гипотеза остаётся равной ему
//! заданное время. Любое новое слово меняет гипотезу и сбрасывает отсчёт. Время передаёт
//! вызывающий: так цикл работает и на настоящих часах, и на часах замера.

use std::time::{Duration, Instant};

/// Что уже можно делать по устоявшемуся тексту.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Due {
    /// Текст, который пора исполнять рано (подтверждение раннего старта).
    pub(crate) commit: Option<String>,
    /// Гипотеза, которую пора отдавать мозгу заранее: хозяин замолчал, а она не меняется.
    pub(crate) spec: Option<String>,
}

#[derive(Debug)]
struct Candidate {
    /// Как слух сказал: с этим сравнивается гипотеза.
    raw: String,
    /// Что исполнять: тот же текст после исправления слов.
    text: String,
    commit: bool,
}

/// Слежение за гипотезой слуха и кандидатом на раннее действие.
#[derive(Debug)]
pub(crate) struct Hold {
    hyp: String,
    since: Option<Instant>,
    cand: Option<Candidate>,
    /// Какой текст этой фразы мозгу наперёд уже предлагали (один и тот же — один раз).
    specced: String,
}

impl Hold {
    pub(crate) const fn new() -> Self {
        Self {
            hyp: String::new(),
            since: None,
            cand: None,
            specced: String::new(),
        }
    }

    /// Новая гипотеза слуха целиком; отсчёт идёт заново, только если текст изменился.
    pub(crate) fn hypothesis(&mut self, text: &str, now: Instant) {
        let t = text.trim();
        if t != self.hyp {
            self.hyp.clear();
            self.hyp.push_str(t);
            self.since = Some(now);
        }
    }

    /// Устойчивый кусок: кандидат вместо прежнего. Что с ним делать — решает вызывающий.
    pub(crate) fn offer(&mut self, raw: &str, text: &str, commit: bool) {
        self.cand = commit.then(|| Candidate {
            raw: raw.trim().to_owned(),
            text: text.trim().to_owned(),
            commit,
        });
    }

    /// Ничего не отслеживается: не было ни одной гипотезы с начала фразы.
    pub(crate) const fn is_idle(&self) -> bool {
        self.since.is_none()
    }

    /// Забыть кандидата (новая фраза, финал, «стоп»).
    pub(crate) fn clear(&mut self) {
        self.cand = None;
        self.hyp.clear();
        self.since = None;
        self.specced.clear();
    }

    /// Что созрело: каждое дело отдаётся один раз.
    /// `paused` — хозяин сейчас молчит внутри фразы: только тогда гипотеза идёт мозгу. Это
    /// замыкание зовётся лишь когда гипотеза уже простояла достаточно: на каждом кадре слух
    /// не запрашивается.
    pub(crate) fn due(
        &mut self,
        now: Instant,
        commit_after: Duration,
        spec_after: Duration,
        paused: impl FnOnce() -> bool,
    ) -> Due {
        let mut out = Due::default();
        let Some(since) = self.since else {
            return out;
        };
        let held = now.saturating_duration_since(since);
        // Короткую гипотезу спекулянт не возьмёт, поэтому после новых слов предлагаем снова.
        if self.specced != self.hyp && held >= spec_after && paused() {
            self.specced.clone_from(&self.hyp);
            out.spec = Some(self.hyp.clone());
        }
        if let Some(c) = &self.cand
            && c.commit
            && c.raw == self.hyp
            && held >= commit_after
        {
            out.commit = Some(c.text.clone());
            self.cand = None;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: Duration = Duration::from_millis(150);
    const S: Duration = Duration::from_millis(250);

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    #[test]
    fn fires_once_after_the_hold_and_only_while_text_is_unchanged() {
        let t0 = Instant::now();
        let mut h = Hold::new();
        h.hypothesis("открой блокнот", t0);
        h.offer("открой блокнот", "открой блокнот", true);
        assert_eq!(h.due(at(t0, 100), C, S, || false), Due::default());
        let d = h.due(at(t0, 160), C, S, || false);
        assert_eq!(d.commit.as_deref(), Some("открой блокнот"));
        assert_eq!(h.due(at(t0, 900), C, S, || false), Due::default());
    }

    #[test]
    fn the_brain_gets_the_whole_hypothesis_only_in_a_pause_and_once() {
        let t0 = Instant::now();
        let mut h = Hold::new();
        h.hypothesis("найди погоду в берлине", t0);
        // Пока хозяин говорит, мозг не трогаем, сколько бы текст ни стоял.
        assert_eq!(h.due(at(t0, 900), C, S, || false), Due::default());
        let d = h.due(at(t0, 920), C, S, || true);
        assert_eq!(d.spec.as_deref(), Some("найди погоду в берлине"));
        assert_eq!(h.due(at(t0, 940), C, S, || true), Due::default());
        // Договорил ещё слово и снова замолчал: новый текст предлагается заново.
        h.hypothesis("найди погоду в берлине завтра", at(t0, 1000));
        assert!(h.due(at(t0, 1300), C, S, || true).spec.is_some());
    }

    #[test]
    fn a_new_word_resets_the_hold() {
        let t0 = Instant::now();
        let mut h = Hold::new();
        h.hypothesis("открой", t0);
        h.offer("открой", "открой", true);
        // Слово добавилось: гипотеза длиннее кандидата, ничего не созревает.
        h.hypothesis("открой блокнот", at(t0, 100));
        assert_eq!(h.due(at(t0, 400), C, S, || false), Due::default());
    }
}
