//! Книга мастерства: что освоено, каким способом и где граница. Способ это строки с подписями
//! самой программы; текста и названий документов хозяина здесь нет: учёба идёт на чистом листе.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;
use std::sync::Arc;

use alfred_knowledge::{Bank, Card, Entry, Shelf};

use serde::{Deserialize, Serialize};

use crate::cause::Cause;
use crate::concept;
use crate::file;
use crate::practice::Learned;
use crate::skill::SKILLS;

/// Сбоев подряд в настоящей работе, после которых умение учится заново.
const RELEARN_AFTER: u8 = 2;

/// Уроков, после которых граница признаётся окончательной для этой версии программы.
const LIMIT_TRIES: u8 = 2;

/// Столько умений программы может стоять впереди остальных по просьбе хозяина.
const FITS: usize = 5;

/// О каком умении какой программы запись.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Key {
    /// Программа.
    pub app: String,
    /// Умение.
    pub skill: String,
}

/// Насколько умение освоено.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Цель взята дважды.
    Mastered,
    /// Пробовал все способы, до цели не дошёл: честно сказать, а не мучить программу.
    Limit,
}

/// Запись об умении.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// Версия программы, на которой учился.
    pub version: String,
    /// Освоено или граница.
    pub level: Level,
    /// Лучший способ: строки плана через перевод строки. Пусто у границы.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub way: String,
    /// Оценка.
    pub score: f32,
    /// Цена.
    pub cost: u32,
    /// Сбоев подряд в настоящей работе.
    #[serde(default)]
    pub misses: u8,
    /// Уроков подряд без успеха.
    #[serde(default)]
    pub tries: u8,
    /// Почему не далось в последний раз. В старых книгах поля нет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<Cause>,
    /// По каким правилам проверен итог ([`CHECK`]). В старых книгах поля нет.
    #[serde(default)]
    pub check: u8,
    /// Способы, которые забраковал хозяин: урок их больше не берёт.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rejected: Vec<String>,
}

/// Номер правил проверки. Увеличить, когда точный итог умения начинает читаться строже: освоенное
/// по прежним правилам учится заново.
const CHECK: u8 = 3;

impl Record {
    /// Освоенное умение с точным итогом верно, только если итог прочитан по нынешним правилам.
    fn proven(&self, skill: &str) -> bool {
        self.level == Level::Limit
            || self.check >= CHECK
            || !(skill.starts_with("wish-")
                || SKILLS.iter().any(|s| s.id == skill && !s.expect.is_empty()))
    }
}

#[derive(Serialize, Deserialize)]
struct Line {
    #[serde(flatten)]
    key: Key,
    #[serde(flatten)]
    record: Record,
}

impl Key {
    /// Ключ на полке банка.
    fn on_shelf(&self) -> String {
        format!("{}/{}", self.app, self.skill)
    }
}

/// Слова, по которым умение находится: что это по-русски, по-английски и по-немецки, подписи
/// самого способа и те же понятия на других языках.
fn words(skill: &str, way: &str) -> String {
    let known = SKILLS.iter().find(|s| s.id == skill);
    let mut out = known.map_or(skill, |s| s.words).to_owned();
    for line in way.lines().filter(|l| counted(l) || l.starts_with("set ")) {
        let label = line.split_once(' ').map_or("", |(_, rest)| rest);
        let label = label.split_once(" = ").map_or(label, |(name, _)| name);
        for part in label.split('>').map(str::trim) {
            out.push(' ');
            out.push_str(part);
            for stem in concept::stems_of(part) {
                out.push(' ');
                out.push_str(stem);
            }
        }
    }
    out
}

/// Книга мастерства: полка умений в банке знаний.
#[derive(Debug, Default)]
pub struct Book {
    bank: Option<Arc<Bank>>,
    /// На каком изменении полки прочитана.
    read_at: u64,
    records: BTreeMap<Key, Record>,
    /// Выученное, которое не записалось: перечитывание банка его не стирает.
    unsaved: BTreeSet<Key>,
}

impl Book {
    /// Книга из банка папки, где лежит `path`. Сам `path` это книга прежних сборок: её записи
    /// один раз переезжают в банк.
    ///
    /// # Errors
    /// Банк или прежняя книга есть, но не читаются.
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::open_in(file::dir_of(path), path)
    }

    /// То же, но банк лежит в папке `dir`, а прежняя книга `path` где угодно: программы и сайты
    /// учатся в один банк.
    ///
    /// # Errors
    /// Банк или прежняя книга есть, но не читаются.
    pub fn open_in(dir: &Path, path: &Path) -> io::Result<Self> {
        let bank = Bank::at(dir)?;
        bank.import(Shelf::Skills, path, |l: Line| entry(&l))?;
        let mut book = Self {
            bank: Some(bank),
            ..Self::default()
        };
        book.reload();
        Ok(book)
    }

    /// Есть ли у книги банк. Без него выученное пропадёт вместе с ней.
    #[must_use]
    pub const fn kept(&self) -> bool {
        self.bank.is_some()
    }

    /// Взять записи других уроков и работы, если они появились.
    pub fn refresh(&mut self) {
        if self
            .bank
            .as_ref()
            .is_some_and(|b| b.changes(Shelf::Skills) != self.read_at)
        {
            self.reload();
        }
    }

    fn reload(&mut self) {
        let Some(bank) = &self.bank else {
            return;
        };
        // Счёт берётся до чтения: запись между ними перечитается лишний раз, но не потеряется.
        self.read_at = bank.changes(Shelf::Skills);
        let mut old = std::mem::take(&mut self.records);
        self.records = bank
            .all::<Line>(Shelf::Skills)
            .into_iter()
            .map(|l| (l.key, l.record))
            .collect();
        let own = self.unsaved.iter().filter_map(|k| old.remove_entry(k));
        self.records.extend(own);
    }

    /// Запись, если она о той же версии программы и проверена по нынешним правилам.
    #[must_use]
    pub fn get(&self, key: &Key, version: &str) -> Option<&Record> {
        self.records
            .get(key)
            .filter(|r| r.version == version && r.proven(&key.skill))
    }

    /// Способы умения, которые забраковал хозяин, на любой версии программы.
    #[must_use]
    pub fn rejected(&self, key: &Key) -> &[String] {
        self.records.get(key).map_or(&[], |r| &r.rejected)
    }

    /// Освоено ли умение на этой версии.
    #[must_use]
    pub fn mastered(&self, key: &Key, version: &str) -> bool {
        self.get(key, version)
            .is_some_and(|r| r.level == Level::Mastered)
    }

    /// Стоит ли браться за умение без просьбы: его ещё не учили или граница найдена лишь раз.
    /// Способы придумывает мозг, и второй раз он может придумать другие.
    #[must_use]
    pub fn open_question(&self, key: &Key, version: &str) -> bool {
        self.get(key, version)
            .is_none_or(|r| r.level == Level::Limit && r.tries < LIMIT_TRIES)
    }

    /// Освоенное в программе для мозга: `умение: шаг; шаг`, не длиннее `max` знаков. Пусто:
    /// ничего не освоено. Подходящие к просьбе `wish` идут первыми, пустая просьба порядка не
    /// меняет. Умения идут целиком: обрезанный способ сбил бы с толку.
    #[must_use]
    pub fn know_how(&self, app: &str, version: &str, wish: &str, max: usize) -> String {
        let fits: Vec<Box<str>> = self
            .bank
            .as_ref()
            .filter(|_| !wish.is_empty())
            .map_or_default(|b| b.find(wish, Some(app), Some(Shelf::Skills), FITS))
            .into_iter()
            .map(|f| f.key)
            .collect();
        let place = |key: &Key| {
            let on_shelf = key.on_shelf();
            fits.iter()
                .position(|f| **f == *on_shelf)
                .unwrap_or(fits.len())
        };
        let mut own: Vec<(&Key, &Record)> =
            self.records.iter().filter(|(k, _)| k.app == app).collect();
        own.sort_by_cached_key(|(k, _)| place(k));
        let mut out = String::new();
        for (key, r) in own {
            let trusted = r.version == version && r.proven(&key.skill);
            if !trusted || r.level != Level::Mastered || r.way.is_empty() {
                continue;
            }
            let line = format!("{}: {}\n", key.skill, shown(&r.way));
            if out.chars().count() + line.chars().count() <= max {
                out.push_str(&line);
            }
        }
        out
    }

    /// Способы, освоенные в других программах: лучшие по оценке первыми. Подписи в них чужие,
    /// годятся только после сверки с картой этой программы (`kin::transfer_round`).
    #[must_use]
    pub fn elsewhere(&self, skill: &str, app: &str) -> Vec<&str> {
        let mut found = self.elsewhere_scored(skill, app);
        found.sort_by(|a, b| b.2.total_cmp(&a.2));
        found.into_iter().map(|(_, way, _)| way).collect()
    }

    /// То же с программой и оценкой каждого способа: для переноса по родству программ.
    #[must_use]
    pub fn elsewhere_scored(&self, skill: &str, app: &str) -> Vec<(&str, &str, f32)> {
        self.records
            .iter()
            .filter(|(k, r)| {
                k.skill == skill && k.app != app && r.level == Level::Mastered && !r.way.is_empty()
            })
            .map(|(k, r)| (k.app.as_str(), r.way.as_str(), r.score))
            .collect()
    }

    /// Записать итог тренировки, где `ways` это испытанные способы. Прерванная тренировка ничего не меняет.
    ///
    /// # Errors
    /// Файл не записался; в памяти запись остаётся.
    pub fn learn(
        &mut self,
        key: Key,
        version: &str,
        ways: &[String],
        learned: Learned,
    ) -> io::Result<()> {
        self.refresh();
        let rejected = self.rejected(&key).to_vec();
        let (level, way, trial) = match learned {
            // Оценка урока слова хозяина не отменяет.
            Learned::Best { way, .. } if ways.get(way).is_some_and(|w| rejected.contains(w)) => {
                (Level::Limit, None, None)
            }
            Learned::Best { way, trial } => (Level::Mastered, ways.get(way).cloned(), Some(trial)),
            Learned::Limit(best) => (Level::Limit, None, best.map(|b| b.1)),
            Learned::Stopped => return Ok(()),
        };
        let before = self.get(&key, version).map_or(0, |r| r.tries);
        let tries = if level == Level::Limit {
            before.saturating_add(1)
        } else {
            0
        };
        let place = key.clone();
        self.records.insert(
            key,
            Record {
                version: version.to_owned(),
                level,
                way: way.unwrap_or_default(),
                score: trial.map_or(0.0, |t| t.score),
                cost: trial.map_or(0, |t| t.cost),
                misses: 0,
                tries,
                cause: None,
                check: CHECK,
                rejected,
            },
        );
        self.save(&place)
    }

    /// Дописать к границе умения код причины.
    ///
    /// # Errors
    /// Файл не записался.
    pub fn blame(&mut self, key: &Key, cause: Cause) -> io::Result<()> {
        self.refresh();
        match self.records.get_mut(key) {
            Some(r) if r.level == Level::Limit => {
                r.cause = Some(cause);
                self.save(key)
            }
            _ => Ok(()),
        }
    }

    /// Итог умения в настоящей работе. После двух сбоев подряд запись снимается: программа
    /// изменилась или способ был случайной удачей, учиться заново.
    ///
    /// # Errors
    /// Файл не записался.
    pub fn used(&mut self, key: &Key, ok: bool) -> io::Result<()> {
        let Some(r) = self.records.get(key) else {
            return Ok(());
        };
        if ok && r.misses == 0 {
            return Ok(());
        }
        let Some(bank) = self.bank.clone() else {
            if let Some(r) = after_use(r.clone(), ok) {
                self.records.insert(key.clone(), r);
            } else {
                self.records.remove(key);
            }
            return Ok(());
        };
        // Считается от того, что в банке сейчас: урок рядом мог уже выучить способ лучше, и
        // сбой прежнего способа его не касается.
        bank.update(Shelf::Skills, &key.on_shelf(), |now: Option<Line>| {
            let Some(Line { key, record }) = now else {
                return Ok(None);
            };
            let record = if record.way == r.way && record.version == r.version {
                after_use(record, ok)
            } else {
                Some(record)
            };
            record
                .map(|record| entry(&Line { key, record }))
                .transpose()
        })?;
        self.refresh();
        Ok(())
    }

    /// Снять умение и его копии: то же умение с тем же способом в других программах.
    pub(crate) fn unlearn(&mut self, app: &str, skill: &str) -> io::Result<usize> {
        self.refresh();
        let key = Key {
            app: app.to_owned(),
            skill: skill.to_owned(),
        };
        let Some(way) = self.records.get(&key).map(|r| r.way.clone()) else {
            return Ok(0);
        };
        let same = |k: &Key, r: &Record| k.skill == skill && r.way == way && !way.is_empty();
        let hit = self.records.iter().filter(|(k, r)| same(k, r));
        let hit: Vec<Key> = hit.map(|(k, _)| k.clone()).collect();
        for key in &hit {
            if let Some(bank) = &self.bank {
                bank.update(Shelf::Skills, &key.on_shelf(), |now: Option<Line>| {
                    now.map(|Line { key, record }| {
                        let same = record.way == way;
                        let record = if same { refused(record) } else { record };
                        entry(&Line { key, record })
                    })
                    .transpose()
                })?;
            }
            if let Some(r) = self.records.remove(key) {
                self.records.insert(key.clone(), refused(r));
            }
            self.unsaved.remove(key);
        }
        self.refresh();
        Ok(hit.len())
    }

    /// Итог команды `step` («press Кисти») в настоящей работе для освоенных умений программы, в
    /// чей способ она входит. Сорвавшийся шаг срывает умение, а удаётся оно с последним своим
    /// шагом: иначе вечно работающее начало прятало бы сломанный конец.
    ///
    /// # Errors
    /// Файл не записался.
    pub fn stepped(&mut self, app: &str, step: &str, ok: bool) -> io::Result<()> {
        self.refresh();
        let hit: Vec<Key> = self
            .records
            .iter()
            .filter(|(k, r)| k.app == app && r.level == Level::Mastered)
            .filter(|(_, r)| {
                let mut own = r.way.lines().filter(|l| counted(l));
                if ok {
                    own.next_back().is_some_and(|l| same_step(l, step))
                } else {
                    own.any(|l| same_step(l, step))
                }
            })
            .map(|(k, _)| k.clone())
            .collect();
        for key in hit {
            self.used(&key, ok)?;
        }
        Ok(())
    }

    /// Записать в банк умение и всё, что не записалось раньше.
    fn save(&mut self, key: &Key) -> io::Result<()> {
        let Some(bank) = &self.bank else {
            return Ok(());
        };
        self.unsaved.insert(key.clone());
        while let Some(key) = self.unsaved.first() {
            if let Some(record) = self.records.get(key) {
                bank.store(entry(&Line {
                    key: key.clone(),
                    record: record.clone(),
                })?)?;
            }
            self.unsaved.pop_first();
        }
        Ok(())
    }
}

/// Запись после ещё одного применения; `None`: сбоев подряд слишком много, учиться заново.
fn after_use(mut r: Record, ok: bool) -> Option<Record> {
    r.misses = if ok { 0 } else { r.misses.saturating_add(1) };
    if r.misses < RELEARN_AFTER {
        Some(r)
    } else {
        // Забракованное хозяином помнится и без самого умения.
        (!r.rejected.is_empty()).then(|| to_learn(r))
    }
}

/// Умения больше нет, учиться заново.
fn to_learn(r: Record) -> Record {
    Record {
        level: Level::Limit,
        way: String::new(),
        score: 0.0,
        cost: 0,
        misses: 0,
        tries: 0,
        cause: None,
        ..r
    }
}

/// То же после слов хозяина: способ забракован.
fn refused(mut r: Record) -> Record {
    let way = std::mem::take(&mut r.way);
    r.rejected.push(way);
    to_learn(r)
}

fn entry(line: &Line) -> io::Result<Entry> {
    let words = words(&line.key.skill, &line.record.way);
    let card = Card {
        app: &line.key.app,
        version: &line.record.version,
        words: &words,
    };
    Entry::new(Shelf::Skills, &line.key.on_shelf(), card, line)
}

/// Шаги, итог которых в работе узнаётся по подписи.
fn counted(line: &str) -> bool {
    ["press ", "toggle ", "expand "]
        .iter()
        .any(|v| line.starts_with(v))
}

/// Та же команда: регистр и положение переключателя не в счёт.
fn same_step(line: &str, step: &str) -> bool {
    let plain = |s: &str| {
        let s = s.to_lowercase();
        s.split_once(" = ")
            .map_or(s.clone(), |(name, _)| name.to_owned())
    };
    plain(line) == plain(step)
}

/// Способ для мозга: пробные слова и значения придумал мозг на уроке, в новом деле они свои.
fn shown(way: &str) -> String {
    let step = |line: &str| match line.split_once(' ') {
        Some(("type", _)) => "type …".to_owned(),
        Some(("drag", _)) => "drag …".to_owned(),
        Some(("set", rest)) => {
            let field = rest.split_once(" = ").map_or(rest, |(f, _)| f);
            format!("set {field} = …")
        }
        _ => line.to_owned(),
    };
    way.lines().map(step).collect::<Vec<_>>().join("; ")
}

#[cfg(test)]
mod tests;
