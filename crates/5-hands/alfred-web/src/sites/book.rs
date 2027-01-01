//! Методы книги сайтов: обход страницы, поиск по подписям, история, хранение.

use std::path::PathBuf;
#[cfg(test)]
use std::time::Duration;
use std::time::Instant;

use crate::serp::on_site;

use super::{
    AMBIG_GAP, BUDGET_MS, Collected, DEBOUNCE, Elem, FILE_CAP, Hit, MAX_ELEMS, MAX_ORIGINS,
    MAX_PAGES, MAX_PATHS, MAX_STEPS, MAX_VISITS, MIN_SCORE, ORIGIN_CAP, Origin, Page, SAVE_EVERY,
    SiteBook, TRAIL_TTL, Trail, Visit, Want, cheap, clean_label, href_pattern, key_of, now_secs,
    origin_and_pattern, pattern, score, sel_ok, token_score, tokens, visit_url,
};

impl SiteBook {
    /// Карты только в памяти.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Карты в файле: загружает, что там есть (битые строки пропускает).
    #[must_use]
    pub fn open(file: PathBuf) -> Self {
        let mut book = Self::default();
        if let Ok(text) = std::fs::read_to_string(&file) {
            for line in text.lines() {
                let Ok(mut o) = serde_json::from_str::<Origin>(line) else {
                    continue;
                };
                o.pg.iter_mut().for_each(Page::rekey);
                if book.origins.len() < MAX_ORIGINS {
                    book.origins.insert(o.o.clone(), o);
                }
            }
        }
        if let Ok(text) = std::fs::read_to_string(file.with_extension("visits")) {
            book.visits = text
                .lines()
                .filter_map(|l| serde_json::from_str::<Visit>(l).ok())
                .take(MAX_VISITS)
                .collect();
        }
        book.file = Some(file);
        book
    }

    /// Запомнить посещённую страницу (адрес без параметров, заголовок короткий).
    pub(crate) fn visit(&mut self, url: &str, title: &str) {
        let Some(u) = visit_url(url) else { return };
        let now = now_secs();
        let t = clean_label(title);
        if let Some(v) = self.visits.iter_mut().find(|v| *v.u == *u) {
            v.n = v.n.saturating_add(1);
            v.s = now;
            if !t.is_empty() {
                v.t = t.into();
            }
        } else {
            if self.visits.len() >= MAX_VISITS
                && let Some(i) = self
                    .visits
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, v)| (v.n.min(3), v.s))
                    .map(|(i, _)| i)
            {
                self.visits.swap_remove(i);
            }
            self.visits.push(Visit {
                u: u.into(),
                t: t.into(),
                n: 1,
                s: now,
            });
        }
        self.dirty = true;
        self.maybe_save();
    }

    /// Посещённый адрес по словам: слово с точкой (`habr.com`) обязано быть в хосте, остальные
    /// слова звучат как слова заголовка, пути или хоста; подходить должны все. Среди подходящих
    /// выигрывает чаще и позже посещённый.
    pub(crate) fn find_visit(&mut self, words: &str) -> Option<String> {
        let toks = tokens(words);
        let (hosts, rest): (Vec<&String>, Vec<&String>) =
            toks.iter().partition(|t| t.contains('.'));
        if toks.is_empty() {
            return None;
        }
        let Self {
            visits, matcher, ..
        } = self;
        let mut best: Option<(u32, u32, u64, &str)> = None;
        for v in visits.iter() {
            let Some((_, tail)) = v.u.split_once("://") else {
                continue;
            };
            let (host, path) = tail.split_once('/').unwrap_or((tail, ""));
            let host = host.to_lowercase();
            if !hosts.iter().all(|h| on_site(&host, h)) {
                continue;
            }
            let text = format!("{} {path}", v.t).to_lowercase();
            let mut score = 0;
            let mut all = true;
            for t in &rest {
                let s = token_score(matcher, t, &host, &text);
                all &= s > 0;
                score += s;
            }
            if !all {
                continue;
            }
            let cand = (score, v.n, v.s, &*v.u);
            if best.is_none_or(|b| (cand.0, cand.1, cand.2) > (b.0, b.1, b.2)) {
                best = Some(cand);
            }
        }
        best.map(|b| b.3.to_owned())
    }

    /// Нужно ли обходить страницу: давно не обходили, источник не тяжёлый.
    pub(crate) fn should_collect(&mut self, url: &str) -> bool {
        let Some((origin, pat)) = origin_and_pattern(url) else {
            return false;
        };
        if self
            .origins
            .get(origin.as_str())
            .is_some_and(|o| o.slow >= 2)
        {
            return false;
        }
        let key: Box<str> = format!("{origin}{pat}").into();
        let wait = self.debounce.unwrap_or(DEBOUNCE);
        if self.seen.get(&key).is_some_and(|t| t.elapsed() < wait) {
            return false;
        }
        if self.seen.len() > 256 {
            self.seen.clear();
        }
        self.seen.insert(key, Instant::now());
        true
    }

    /// Принять ответ скрипта обхода. Мусор и чужой источник игнорируются.
    pub(crate) fn learn(&mut self, raw: &str) {
        let Ok(c) = serde_json::from_str::<Collected>(raw) else {
            return;
        };
        let Some((origin, _)) = origin_and_pattern(&c.o) else {
            return;
        };
        let pat = pattern(&c.p);
        let mut elems: Vec<Elem> = Vec::with_capacity(c.e.len().min(MAX_ELEMS));
        for (role, name, sel, href, grp, vis) in c.e.into_iter().take(MAX_ELEMS) {
            if role.is_empty() || role.len() > 12 || !role.bytes().all(|b| b.is_ascii_lowercase()) {
                continue;
            }
            // Пароли и платёжные поля: только роль, ни имени, ни селектора.
            let secret = role == "secret";
            let sel = if secret || !sel_ok(&sel) {
                String::new()
            } else {
                sel
            };
            let name = if secret {
                String::new()
            } else {
                clean_label(&name)
            };
            if !secret && name.is_empty() {
                continue;
            }
            let href = if secret {
                String::new()
            } else {
                href_pattern(&origin, &href)
            };
            let grp: String = grp
                .chars()
                .filter(char::is_ascii_lowercase)
                .take(5)
                .collect();
            let e = Elem(
                role.into(),
                name.into(),
                sel.into(),
                href.into(),
                grp.into(),
                u8::from(vis != 0),
            );
            if !elems.contains(&e) {
                elems.push(e);
            }
        }
        let now = now_secs();
        let slow = c.ms > f64::from(BUDGET_MS);
        let entry = self
            .origins
            .entry(origin.as_str().into())
            .or_insert_with(|| Origin {
                o: origin.as_str().into(),
                t: now,
                pg: Vec::new(),
                lp: Vec::new(),
                slow: 0,
            });
        entry.t = now;
        entry.slow = if slow {
            entry.slow.saturating_add(1)
        } else {
            0
        };
        let mut page = Page {
            p: pat.as_str().into(),
            t: now,
            e: elems,
            keys: Vec::new(),
        };
        page.rekey();
        match entry.pg.iter_mut().find(|p| p.p == page.p) {
            Some(old) => *old = page,
            None => entry.pg.push(page),
        }
        if entry.pg.len() > MAX_PAGES {
            entry.pg.sort_by_key(|p| std::cmp::Reverse(p.t));
            entry.pg.truncate(MAX_PAGES);
        }
        self.evict();
        self.dirty = true;
        self.maybe_save();
    }

    fn page_of(&self, url: &str) -> Option<(&Origin, &Page)> {
        let (origin, pat) = origin_and_pattern(url)?;
        let o = self.origins.get(origin.as_str())?;
        let p = o.pg.iter().find(|p| *p.p == *pat)?;
        Some((o, p))
    }

    /// Найти по карте элемент для слов хозяина. `None`: карты нет, слова не похожи или кандидатов
    /// несколько (угадывать нельзя): тогда работает живой поиск.
    pub(crate) fn lookup(&mut self, url: &str, said: &str, want: Want) -> Option<Hit> {
        let wk = key_of(said);
        let Self {
            origins, matcher, ..
        } = self;
        let (origin, pat) = origin_and_pattern(url)?;
        let known = origins.get_mut(origin.as_str())?;
        let page = known.pg.iter().find(|pg| *pg.p == *pat)?;
        // Сначала только дешёвые оценки; фонетическое расстояние считаем, лишь если их нет:
        // так подпись находится за микросекунды даже среди сотни похожих.
        let mut best: Option<(f32, usize)> = None;
        let mut second = 0.0_f32;
        for fuzzy in [false, true] {
            for (at, e) in page.e.iter().enumerate() {
                if !e.visible() || e.sel().is_empty() || (e.is_field() != (want == Want::Field)) {
                    continue;
                }
                if want == Want::Click && matches!(e.role(), "secret" | "file") {
                    continue;
                }
                let sc = if fuzzy {
                    score(matcher, &wk, &page.keys[at])
                } else {
                    cheap(&wk, &page.keys[at])
                };
                if sc < MIN_SCORE {
                    continue;
                }
                // Два элемента с одной подписью и разными селекторами: это неоднозначность.
                match best {
                    Some((b, _)) if sc <= b => second = second.max(sc),
                    Some((b, _)) => {
                        second = b;
                        best = Some((sc, at));
                    }
                    None => best = Some((sc, at)),
                }
            }
            if best.is_some() {
                break;
            }
        }
        let (top, at) = best?;
        if second > 0.0 && top - second < AMBIG_GAP {
            return None;
        }
        let found = &page.e[at];
        let hit = Hit {
            sel: found.2.clone(),
            name: found.1.clone(),
            link: found.role() == "link",
        };
        known.t = now_secs();
        Some(hit)
    }

    /// Карта не подтвердилась на странице: забыть этот селектор.
    pub(crate) fn forget(&mut self, url: &str, sel: &str) {
        let Some((origin, pat)) = origin_and_pattern(url) else {
            return;
        };
        let page = self
            .origins
            .get_mut(origin.as_str())
            .and_then(|known| known.pg.iter_mut().find(|pg| *pg.p == *pat));
        if let Some((page, at)) =
            page.and_then(|pg| pg.e.iter().position(|e| e.sel() == sel).map(|at| (pg, at)))
        {
            page.e.remove(at);
            page.keys.remove(at);
            self.dirty = true;
        }
    }

    /// Самые полезные подписи страницы для мозга: меню и навигация впереди, затем кнопки и поля.
    /// Укладывается в `budget` символов.
    pub(crate) fn labels(&self, url: &str, budget: usize) -> String {
        let Some((_, p)) = self.page_of(url) else {
            return String::new();
        };
        let rank = |e: &Elem| match (e.group(), e.role()) {
            ("menu" | "nav", _) => 0,
            (_, "button") => 1,
            (_, "input" | "select" | "searchbox" | "textbox") => 2,
            _ => 3,
        };
        let mut order: Vec<&Elem> =
            p.e.iter()
                .filter(|e| e.visible() && e.role() != "secret" && e.name().chars().count() >= 2)
                .collect();
        order.sort_by_key(|e| rank(e));
        let mut out = String::new();
        let mut seen: Vec<&str> = Vec::new();
        for e in order {
            if seen.contains(&e.name()) {
                continue;
            }
            let add = e.name().chars().count() + 3;
            if out.chars().count() + add > budget {
                break;
            }
            if !out.is_empty() {
                out.push_str(" | ");
            }
            out.push_str(e.name());
            seen.push(e.name());
        }
        out
    }

    // ---- выученные пути между страницами ----

    /// Хозяин просил нажать то, чего нет на странице: начинаем следить за его шагами.
    pub(crate) fn note_miss(&mut self, url: &str, said: &str) {
        let Some((origin, _)) = origin_and_pattern(url) else {
            return;
        };
        self.trail = Some(Trail {
            origin: origin.into(),
            want: key_of(said),
            steps: Vec::new(),
            at: Instant::now(),
        });
    }

    /// Нажатие удалось. Если искали путь и нажатое и есть искомое, путь выучен; иначе это шаг.
    pub(crate) fn note_click(&mut self, url: &str, said: &str) {
        let Some(t) = self.trail.take() else { return };
        let same = origin_and_pattern(url).is_some_and(|(o, _)| *o == *t.origin);
        if !same || t.at.elapsed() > TRAIL_TTL {
            return;
        }
        let k = key_of(said);
        if score(&mut self.matcher, &t.want, &k) >= MIN_SCORE
            || score(&mut self.matcher, &k, &t.want) >= MIN_SCORE
        {
            if !t.steps.is_empty() {
                self.record_path(&t.origin, said, &t.steps);
            }
            return;
        }
        if t.steps.len() < MAX_STEPS {
            let mut t = t;
            t.steps.push(clean_label(said).into());
            self.trail = Some(t);
        }
    }

    /// Навигация или иной сброс: незаконченный поиск пути не нужен.
    pub(crate) fn drop_trail(&mut self) {
        self.trail = None;
    }

    fn record_path(&mut self, origin: &str, said: &str, steps: &[Box<str>]) {
        let o = self.origins.entry(origin.into()).or_insert_with(|| Origin {
            o: origin.into(),
            t: now_secs(),
            pg: Vec::new(),
            lp: Vec::new(),
            slow: 0,
        });
        let want: Box<str> = clean_label(said).into();
        let mut row = vec![want];
        row.extend(steps.iter().cloned());
        o.lp.retain(|r| r.first() != row.first());
        o.lp.push(row);
        if o.lp.len() > MAX_PATHS {
            o.lp.remove(0);
        }
        o.t = now_secs();
        self.dirty = true;
        self.maybe_save();
    }

    /// Выученный путь к тому, что просит хозяин: шаги, которые надо нажать перед ним.
    pub(crate) fn path_to(&mut self, url: &str, said: &str) -> Vec<Box<str>> {
        let Some((origin, _)) = origin_and_pattern(url) else {
            return Vec::new();
        };
        let wk = key_of(said);
        let Self {
            origins, matcher, ..
        } = self;
        let Some(o) = origins.get(origin.as_str()) else {
            return Vec::new();
        };
        o.lp.iter()
            .find(|r| {
                r.first()
                    .is_some_and(|w| score(matcher, &wk, &key_of(w)) >= MIN_SCORE)
            })
            .map_or_else(Vec::new, |r| r[1..].to_vec())
    }

    // ---- хранение ----

    /// Вытеснить самые давно не использованные источники, если их слишком много.
    fn evict(&mut self) {
        while self.origins.len() > MAX_ORIGINS {
            let Some(old) = self
                .origins
                .values()
                .min_by_key(|o| o.t)
                .map(|o| o.o.clone())
            else {
                break;
            };
            self.origins.remove(&old);
        }
    }

    fn maybe_save(&mut self) {
        if self.dirty && self.saved.is_none_or(|t| t.elapsed() >= SAVE_EVERY) {
            self.save();
        }
    }

    /// Записать файл целиком (временный файл и переименование): общий предел размера, самые
    /// давние источники отбрасываются.
    pub fn save(&mut self) {
        self.saved = Some(Instant::now());
        let Some(file) = self.file.clone() else {
            return;
        };
        let mut all: Vec<&Origin> = self.origins.values().collect();
        all.sort_by_key(|o| std::cmp::Reverse(o.t));
        let mut text = String::new();
        for o in all {
            let Ok(mut line) = serde_json::to_string(o) else {
                continue;
            };
            if line.len() > ORIGIN_CAP || text.len() + line.len() + 1 > FILE_CAP {
                continue;
            }
            line.push('\n');
            text.push_str(&line);
        }
        let tmp = file.with_extension("tmp");
        let mut ok = std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, &file).is_ok();
        if !self.visits.is_empty() {
            let lines: String = self
                .visits
                .iter()
                .filter_map(|v| serde_json::to_string(v).ok())
                .map(|l| l + "\n")
                .collect();
            let vfile = file.with_extension("visits");
            ok &= std::fs::write(&tmp, lines).is_ok() && std::fs::rename(&tmp, &vfile).is_ok();
        }
        if ok {
            self.dirty = false;
        }
    }

    /// Debounce для проверок: 0 отключает паузу между обходами одной страницы.
    #[cfg(test)]
    pub(crate) fn set_debounce(&mut self, d: Duration) {
        self.debounce = Some(d);
    }

    #[cfg(test)]
    pub(crate) fn pages(&self, origin: &str) -> usize {
        self.origins.get(origin).map_or(0, |o| o.pg.len())
    }
}

impl Drop for SiteBook {
    fn drop(&mut self) {
        if self.dirty {
            self.save();
        }
    }
}
