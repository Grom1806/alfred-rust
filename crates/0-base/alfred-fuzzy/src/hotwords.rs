//! Горячие слова: подсказка распознавателю с нашей стороны.
//!
//! Распознаватель общего назначения не знает, что у хозяина есть «Блокнот», «Хром» и Маша из
//! контактов, и при плохой дикции пишет «блакнот», «хрон», «маща». Здесь собирается словарь
//! того, что Альфред умеет называть (программы, сайты, имена из памяти, фразы навыков), и
//! распознанная фраза подтягивается к ближайшему слову по звучанию. Исправление уверенное
//! (порог выше, чем у разбора команд) и всегда отдаёт исходный текст рядом: решает тот, кто
//! разбирает дальше.
//!
//! Глагол просьбы не исправляется никогда: «сохрани» звучит почти как «закрой», и замена
//! сделала бы обратное сказанному. У разбора команд для глаголов свои, осторожные правила.
//!
//! Память: словарь строится один раз, поиск работает на повторно используемых буферах.

use crate::{Matcher, phonetic_key};

/// Похожесть, с которой слово считается ошибкой слуха в сторону словаря. Выше, чем у разбора
/// команд (0,72): здесь мы переписываем текст, а не просто ищем команду.
pub const CORRECT_THRESHOLD: f32 = 0.82;
/// Если два разных слова словаря отличаются по оценке меньше этого, выбирать нельзя.
pub const AMBIGUITY_GAP: f32 = 0.08;
/// Наибольшее окно в словах: «чат джи пи ти».
const MAX_WINDOW: usize = 4;
/// Ключи не длиннее этого исправляются только при точном совпадении (то есть не исправляются).
const MIN_KEY: usize = 4;
/// Чтение из стольких слов узнаётся и через обычные слова: «о» в «о би эс» это буква, не предлог.
const LONG_WORDS: usize = 3;
/// То же для имён с ключом не короче этого, если они почти совпали.
const LONG_KEY: usize = 8;
const LONG_THRESHOLD: f32 = 0.9;
/// Насколько каждое слово окна важнее точности: спор короткого имени с полным.
const WHOLE_BONUS: f32 = 0.05;

/// Откуда слово в словаре. Нужно, чтобы журнал и тесты видели происхождение.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotKind {
    /// Программа (название и слова из каталога и индекса установленных).
    App,
    /// Известный сайт.
    Site,
    /// Имя или название из памяти хозяина.
    Name,
    /// Фраза выученного навыка.
    Skill,
}

#[derive(Debug)]
struct Entry {
    /// Как слово пишется (нижний регистр): им заменяется услышанное.
    surface: Box<str>,
    key: Box<[char]>,
    group: u32,
    kind: HotKind,
    /// Читается по буквам или из стольких слов, что совпасть случайно не может («о би эс»).
    long: bool,
}

/// Два слова словаря, между которыми услышанное не выбрать.
#[derive(Debug, Clone, PartialEq)]
pub struct Ambiguity {
    /// Номер первого слова окна во фразе.
    pub start: usize,
    /// Сколько слов фразы в окне.
    pub used: usize,
    /// Услышанное окно (как в тексте).
    pub heard: Box<str>,
    /// Лучший кандидат.
    pub first: Box<str>,
    /// Ближайший соперник.
    pub second: Box<str>,
    /// Происхождение лучшего кандидата.
    pub kind: HotKind,
}

/// Итог исправления фразы.
#[derive(Debug, Clone, PartialEq)]
pub struct Corrected {
    /// Фраза после исправлений (равна исходной, если ничего не менялось).
    pub text: String,
    /// Было ли что-то исправлено.
    pub changed: bool,
    /// Окно, где два кандидата почти равны (там замена не делалась).
    pub ambiguity: Option<Ambiguity>,
}

/// Одно найденное окно-кандидат.
#[derive(Debug, Clone, Copy)]
struct Cand {
    start: usize,
    used: usize,
    entry: usize,
    score: f32,
}

/// Номер слова словаря и оценка.
type Scored = (usize, f32);

/// Словарь горячих слов.
#[derive(Debug)]
pub struct Hotwords {
    entries: Vec<Entry>,
    /// Слова просьб: верны как есть и ничего собой не заменяют.
    kept: Vec<Box<str>>,
    /// Связки и обычные слова: сами верны, но бывают буквой внутри сокращения.
    plain: Vec<Box<str>>,
    next_group: u32,
    threshold: f32,
    matcher: Matcher,
    tmp: String,
    keys: Vec<char>,
    spans: Vec<(usize, usize)>,
    joined: Vec<char>,
    folded: String,
}

impl Default for Hotwords {
    fn default() -> Self {
        Self::new()
    }
}

/// Слово без знаков по краям и в нижнем регистре, `ё` → `е`.
fn fold_word(w: &str, out: &mut String) {
    out.clear();
    for c in w.trim_matches(|c: char| !c.is_alphanumeric()).chars() {
        let l = c.to_lowercase().next().unwrap_or(c);
        out.push(if l == 'ё' { 'е' } else { l });
    }
}

/// Дописать ключ следующего слова. Одинаковые звуки на стыке слышны как один: «о би эс» и «абиэс».
fn join_key(key: &mut Vec<char>, next: impl Iterator<Item = char>) {
    for (i, c) in next.enumerate() {
        if i > 0 || key.last() != Some(&c) {
            key.push(c);
        }
    }
}

/// Стоят ли `words` в `text` целыми словами подряд.
fn has_words(text: &str, words: &str) -> bool {
    text.match_indices(words).any(|(at, _)| {
        (at == 0 || text[..at].ends_with(' ')) && {
            let after = &text[at + words.len()..];
            after.is_empty() || after.starts_with(' ')
        }
    })
}

impl Hotwords {
    /// Пустой словарь.
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            kept: Vec::new(),
            plain: Vec::new(),
            next_group: 0,
            threshold: CORRECT_THRESHOLD,
            matcher: Matcher::new(),
            tmp: String::new(),
            keys: Vec::new(),
            spans: Vec::new(),
            joined: Vec::new(),
            folded: String::new(),
        }
    }

    /// Меняет порог исправления (0..=1).
    #[must_use]
    pub const fn with_threshold(mut self, threshold: f32) -> Self {
        self.threshold = threshold;
        self
    }

    /// Число слов в словаре.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Пуст ли словарь.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Очистить словарь (перед пересборкой).
    pub fn clear(&mut self) {
        self.entries.clear();
        self.kept.clear();
        self.plain.clear();
        self.next_group = 0;
    }

    /// Слово просьбы («сохрани», «покажи»): верно как есть, ни на что не меняется и само
    /// другое слово не заменяет, даже если позже встретится во фразе навыка.
    pub fn keep(&mut self, word: &str) {
        let mut text = String::new();
        fold_word(word, &mut text);
        if !text.is_empty() && !self.keeps(&text) {
            self.kept.push(text.into_boxed_str());
        }
    }

    /// Связка или обычное слово («о», «ты»): как [`Self::keep`], но сокращение по буквам
    /// («о би эс») через него узнаётся, если совпало точно.
    pub fn keep_plain(&mut self, word: &str) {
        let mut text = String::new();
        fold_word(word, &mut text);
        if !text.is_empty() && !self.keeps(&text) {
            self.plain.push(text.into_boxed_str());
        }
    }

    fn keeps(&self, folded: &str) -> bool {
        let mut all = self.kept.iter().chain(&self.plain);
        all.any(|k| **k == *folded)
    }

    /// Есть ли в услышанном слово просьбы, см. [`Self::keep`]: из него имя не выучивают.
    #[must_use]
    pub fn guards(&self, surface: &str) -> bool {
        let mut folded = String::new();
        surface.split_whitespace().any(|w| {
            fold_word(w, &mut folded);
            self.keeps(&folded)
        })
    }

    /// Одно значение с несколькими написаниями: «блокнот», «notepad». Написания одной группы
    /// друг другу не соперники. Слово короче четырёх звуков и пустое не берётся.
    pub fn add(&mut self, kind: HotKind, surfaces: &[&str]) {
        self.add_spoken(kind, surfaces, &[]);
    }

    /// То же, и ещё как эти написания произносят: пары «написание, чтение» («obs», «о би эс»).
    /// Услышанное чтение меняется на написание: его знает разбор команд.
    pub fn add_spoken(&mut self, kind: HotKind, surfaces: &[&str], spoken: &[(&str, String)]) {
        let group = self.next_group;
        let mut used = false;
        for s in surfaces {
            used |= self.push(kind, s, s, group);
        }
        for (s, reading) in spoken {
            used |= self.push(kind, s, reading, group);
        }
        if used {
            self.next_group += 1;
        }
    }

    /// То же для одного написания.
    pub fn add_one(&mut self, kind: HotKind, surface: &str) {
        self.add(kind, &[surface]);
    }

    /// Одна запись: пишется `surface`, звучит как `reading`.
    fn push(&mut self, kind: HotKind, surface: &str, reading: &str, group: u32) -> bool {
        let mut text = String::new();
        let mut tmp = String::new();
        for w in surface.split_whitespace() {
            fold_word(w, &mut tmp);
            if !text.is_empty() && !tmp.is_empty() {
                text.push(' ');
            }
            text.push_str(&tmp);
        }
        let mut key: Vec<char> = Vec::new();
        let mut words = 0;
        let mut last = String::new();
        for w in reading.split_whitespace() {
            fold_word(w, &mut tmp);
            if tmp.is_empty() {
                continue;
            }
            words += 1;
            last.clear();
            phonetic_key(&tmp, &mut last);
            join_key(&mut key, last.chars());
        }
        // Начало на слух пропало («эй эй эффектс» звучит как «эффектс»): это уже не всё имя.
        if words > 1 && key.iter().copied().eq(last.chars()) {
            return false;
        }
        if text.is_empty() || words == 0 || words > MAX_WINDOW || key.len() < MIN_KEY {
            return false;
        }
        let known = |e: &Entry| *e.surface == *text && (surface == reading || *e.key == *key);
        if self.keeps(&text) || self.entries.iter().any(known) {
            return false;
        }
        self.entries.push(Entry {
            surface: text.into_boxed_str(),
            key: key.into_boxed_slice(),
            group,
            kind,
            long: words >= LONG_WORDS,
        });
        true
    }

    /// Это слово (или фраза) в словаре буквально?
    #[must_use]
    pub fn contains(&self, surface: &str) -> bool {
        let mut t = String::new();
        let mut folded = String::new();
        for w in surface.split_whitespace() {
            fold_word(w, &mut folded);
            if folded.is_empty() {
                continue;
            }
            if !t.is_empty() {
                t.push(' ');
            }
            t.push_str(&folded);
        }
        self.entries.iter().any(|e| *e.surface == *t)
    }

    /// Происхождение слова (буквального) в словаре.
    #[must_use]
    pub fn kind_of(&self, surface: &str) -> Option<HotKind> {
        let mut t = String::new();
        let mut folded = String::new();
        for w in surface.split_whitespace() {
            fold_word(w, &mut folded);
            if folded.is_empty() {
                continue;
            }
            if !t.is_empty() {
                t.push(' ');
            }
            t.push_str(&folded);
        }
        self.entries
            .iter()
            .find(|e| *e.surface == *t)
            .map(|e| e.kind)
    }

    /// Подтягивает услышанное к словам словаря. Окно 1..=3 слов берётся целиком; слово, которое
    /// уже написано как в словаре, не трогается; два почти равных кандидата дают
    /// [`Ambiguity`] вместо замены.
    pub fn correct(&mut self, text: &str) -> Corrected {
        let words: Vec<&str> = text.split_whitespace().collect();
        self.keys.clear();
        self.spans.clear();
        for w in &words {
            let from = self.keys.len();
            self.tmp.clear();
            phonetic_key(w, &mut self.tmp);
            self.keys.extend(self.tmp.chars());
            self.spans.push((from, self.keys.len()));
        }
        let mut found: Vec<Cand> = Vec::new();
        let mut ambiguity: Option<(f32, Ambiguity)> = None;
        for start in 0..words.len() {
            self.joined.clear();
            self.folded.clear();
            let mut letters_only = false;
            for used in 1..=MAX_WINDOW.min(words.len() - start) {
                let (from, to) = self.spans[start + used - 1];
                join_key(&mut self.joined, self.keys[from..to].iter().copied());
                let mut one = String::new();
                fold_word(words[start + used - 1], &mut one);
                if self.kept.iter().any(|k| **k == *one) {
                    break;
                }
                letters_only |= self.plain.iter().any(|k| **k == *one);
                if !self.folded.is_empty() {
                    self.folded.push(' ');
                }
                self.folded.push_str(&one);
                if self.joined.len() < MIN_KEY {
                    continue;
                }
                // Уже написано как в словаре: исправлять нечего.
                if self.entries.iter().any(|e| *e.surface == *self.folded) {
                    continue;
                }
                if letters_only {
                    if let Some((entry, score)) = self.through_plain() {
                        found.push(Cand {
                            start,
                            used,
                            entry,
                            score,
                        });
                    }
                    continue;
                }
                let (best, second) = self.best_two();
                let Some((bi, bs)) = best else { continue };
                if self.breaks_name(bi) {
                    continue;
                }
                if let Some((si, ss)) = second
                    && bs - ss < AMBIGUITY_GAP
                {
                    if ambiguity.as_ref().is_none_or(|(s, _)| bs > *s) {
                        let b = &self.entries[bi];
                        let heard = words[start..start + used].join(" ").into_boxed_str();
                        ambiguity = Some((
                            bs,
                            Ambiguity {
                                start,
                                used,
                                heard,
                                first: b.surface.clone(),
                                second: self.entries[si].surface.clone(),
                                kind: b.kind,
                            },
                        ));
                    }
                    continue;
                }
                found.push(Cand {
                    start,
                    used,
                    entry: bi,
                    score: bs,
                });
            }
        }
        let (text_out, taken) = self.rewrite(text, &words, found);
        let Some(text_out) = text_out else {
            return Corrected {
                text: text.to_owned(),
                changed: false,
                ambiguity: ambiguity.map(|a| a.1),
            };
        };
        // Неоднозначность, пересёкшаяся с исправленным окном, уже не актуальна.
        let ambiguity = ambiguity
            .map(|a| a.1)
            .filter(|a| taken[a.start..a.start + a.used].iter().all(|t| !*t));
        Corrected {
            text: text_out,
            changed: true,
            ambiguity,
        }
    }

    /// В окне уже есть верно сказанное имя, а замена на `entry` его потеряла бы или лишь отрезала бы
    /// соседнее слово: «блокнот и» это «блокнот» и начало следующего дела.
    fn breaks_name(&self, entry: usize) -> bool {
        let new = &*self.entries[entry].surface;
        self.entries.iter().any(|e| {
            has_words(&self.folded, &e.surface)
                && (*new == *e.surface || !has_words(new, &e.surface))
        })
    }

    /// Жадный выбор непересекающихся окон по оценке и сборка новой фразы.
    /// `None` в первом поле — менять нечего. Второе поле: какие слова заняты заменами.
    fn rewrite(
        &self,
        _text: &str,
        words: &[&str],
        mut found: Vec<Cand>,
    ) -> (Option<String>, Vec<bool>) {
        // Соседнее слово, от которого имя не стало похожее («блокно и»), в него не входит.
        let all = found.clone();
        let group = |c: &Cand| self.entries[c.entry].group;
        found.retain(|c| {
            !all.iter().any(|s| {
                s.used < c.used
                    && c.start <= s.start
                    && s.start + s.used <= c.start + c.used
                    && s.score >= c.score
                    && group(s) == group(c)
            })
        });
        // Жадно: лучшая оценка первой, окна не пересекаются. Имя целиком чуть сильнее своей части:
        // «виндоус терминал» это не «терминал».
        #[allow(clippy::cast_precision_loss)]
        let worth = |c: &Cand| c.score + WHOLE_BONUS * c.used as f32;
        found.sort_by(|a, b| {
            worth(b)
                .total_cmp(&worth(a))
                .then(b.used.cmp(&a.used))
                .then(a.start.cmp(&b.start))
        });
        let mut taken = vec![false; words.len()];
        let mut chosen: Vec<Cand> = Vec::new();
        for c in found {
            if taken[c.start..c.start + c.used].iter().any(|t| *t) {
                continue;
            }
            taken[c.start..c.start + c.used].fill(true);
            chosen.push(c);
        }
        if chosen.is_empty() {
            return (None, taken);
        }
        chosen.sort_by_key(|c| c.start);
        let mut out = String::new();
        let mut i = 0;
        let mut ci = 0;
        while i < words.len() {
            if !out.is_empty() {
                out.push(' ');
            }
            match chosen.get(ci) {
                Some(c) if c.start == i => {
                    out.push_str(&self.entries[c.entry].surface);
                    i += c.used;
                    ci += 1;
                }
                _ => {
                    out.push_str(words[i]);
                    i += 1;
                }
            }
        }
        (Some(out), taken)
    }

    /// Название, внутри которого есть обычное слово: сокращение по буквам целиком («о би эс») или
    /// длинное имя, где совпали и начало, и конец: предлог перед именем начало сдвигает.
    fn through_plain(&mut self) -> Option<Scored> {
        let heard = &self.joined;
        for (i, e) in self.entries.iter().enumerate() {
            if e.long && *e.key == **heard {
                return Some((i, 1.0));
            }
            if e.key.len() >= LONG_KEY
                && e.key.first() == heard.first()
                && e.key.last() == heard.last()
            {
                let s = self.matcher.strict(heard, &e.key, LONG_THRESHOLD);
                if s >= LONG_THRESHOLD {
                    return Some((i, s));
                }
            }
        }
        None
    }

    /// Лучшее слово словаря для окна `joined` и лучший соперник из другой группы.
    fn best_two(&mut self) -> (Option<Scored>, Option<Scored>) {
        let mut best: Option<Scored> = None;
        let mut second: Option<Scored> = None;
        for (i, e) in self.entries.iter().enumerate() {
            let s = self.matcher.strict(&self.joined, &e.key, self.threshold);
            if s < self.threshold {
                continue;
            }
            match best {
                None => best = Some((i, s)),
                Some((bi, bs)) => {
                    let same = self.entries[bi].group == e.group;
                    if s > bs {
                        if !same {
                            second = Some((bi, bs));
                        }
                        best = Some((i, s));
                    } else if !same && second.is_none_or(|(_, ss)| s > ss) {
                        second = Some((i, s));
                    }
                }
            }
        }
        // Соперник из той же группы, что и новый лучший, соперником не считается.
        if let (Some((bi, _)), Some((si, _))) = (best, second)
            && self.entries[bi].group == self.entries[si].group
        {
            second = None;
        }
        (best, second)
    }
}
