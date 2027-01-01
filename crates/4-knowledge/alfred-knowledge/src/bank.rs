//! Сам банк: полки в памяти, журнал на диске, поиск.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;

use crate::card::{Card, Shelf};
use crate::index::{Index, Slot};
use crate::log::{Line, Log, News, parsed};

/// Имя файла в папке данных.
const FILE: &str = "bank.jsonl";
/// Лишних строк, с которых файл переписывается начисто.
const SPARE: usize = 256;
/// Лишних байт, с которых файл переписывается начисто.
const SPARE_BYTES: u64 = 4 * 1024 * 1024;
/// Больше этого из файла прежней сборки не читается.
const MAX_OLD: u64 = 16 * 1024 * 1024;

/// Готовая запись для банка.
#[derive(Debug, Clone)]
pub struct Entry(Line);

impl Entry {
    /// Запись на полку `shelf` под ключом `key`.
    ///
    /// # Errors
    /// Значение не записать как JSON или оно пустое (`null` в журнале значит «убрано»).
    pub fn new(
        shelf: Shelf,
        key: &str,
        card: Card<'_>,
        value: &impl Serialize,
    ) -> io::Result<Self> {
        let body = serde_json::value::to_raw_value(value)?;
        if body.get() == "null" {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(Self(Line {
            app: card.app.into(),
            version: card.version.into(),
            words: card.words.into(),
            ..Line::bare(shelf.name(), key, Some(body))
        }))
    }
}

struct Item {
    shelf: Shelf,
    key: Box<str>,
    app: Box<str>,
    version: Box<str>,
    words: Box<str>,
    body: Box<RawValue>,
}

impl Item {
    /// Примерно столько места запись занимает в файле.
    fn weight(&self) -> u64 {
        (self.key.len() + self.app.len() + self.version.len() + self.words.len() + 64) as u64
            + self.body.get().len() as u64
    }

    fn line(&self) -> Line {
        Line {
            shelf: self.shelf.name().into(),
            key: self.key.clone(),
            app: self.app.clone(),
            version: self.version.clone(),
            words: self.words.clone(),
            body: Some(self.body.clone()),
        }
    }
}

#[derive(Default)]
struct Inner {
    log: Option<Log>,
    items: Vec<Option<Item>>,
    free: Vec<Slot>,
    keys: BTreeMap<(Shelf, Box<str>), Slot>,
    index: Index,
    /// Сколько раз менялась каждая полка.
    changes: BTreeMap<Shelf, u64>,
    /// Строк в файле.
    lines: usize,
    /// Примерный вес живых знаний, байт.
    weight: u64,
    /// Строки полок, которых эта сборка не знает: при перезаписи они остаются.
    foreign: BTreeMap<(Box<str>, Box<str>), Line>,
}

/// Найденное знание.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// Полка.
    pub shelf: Shelf,
    /// Ключ на полке.
    pub key: Box<str>,
    /// Программа; пусто: общее.
    pub app: Box<str>,
    /// Насколько подходит, больше лучше. Сравнимо только внутри одного поиска.
    pub score: f32,
}

/// Банк знаний. Один на папку: все части Альфреда видят изменения друг друга сразу.
#[derive(Default)]
pub struct Bank {
    /// Файл журнала; нет: банк только в памяти.
    path: Option<PathBuf>,
    inner: Mutex<Inner>,
}

impl Bank {
    /// Банк папки `dir`; открытый раньше отдаётся тот же самый. Файла нет: банк пуст, файл
    /// появится с первым знанием.
    ///
    /// # Errors
    /// Файл есть, но не читается или записан более новой сборкой.
    pub fn at(dir: &Path) -> io::Result<Arc<Self>> {
        static OPEN: Mutex<BTreeMap<PathBuf, Weak<Bank>>> = Mutex::new(BTreeMap::new());
        let path = dir.join(FILE);
        let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(bank) = open.get(&path).and_then(Weak::upgrade) {
            return Ok(bank);
        }
        let mut inner = Inner {
            log: Some(Log::new(path.clone())),
            ..Inner::default()
        };
        if let Err(e) = inner.refresh() {
            // Испорчена первая строка: остальное цело, и терять его нельзя.
            if e.kind() != io::ErrorKind::InvalidData {
                return Err(e);
            }
            let _held = Log::lock(&path)?;
            if inner.refresh().is_err() {
                if let Some(log) = &inner.log {
                    log.salvage()?;
                }
                inner.refresh()?;
            }
        }
        if inner.stale()
            && let Ok(_held) = Log::lock(&path)
        {
            // Уборка не вышла: банк от этого не хуже.
            let _ = inner.refresh().and_then(|()| inner.tidy());
        }
        let bank = Arc::new(Self {
            path: Some(path.clone()),
            inner: Mutex::new(inner),
        });
        open.retain(|_, b| b.strong_count() > 0);
        open.insert(path, Arc::downgrade(&bank));
        Ok(bank)
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// То же с дочитанным журналом. Файл не прочитался: работаем с тем, что уже в памяти.
    fn fresh(&self) -> MutexGuard<'_, Inner> {
        let mut g = self.lock();
        let _ = g.refresh();
        g
    }

    /// Знание по ключу.
    pub fn get<T: DeserializeOwned>(&self, shelf: Shelf, key: &str) -> Option<T> {
        self.fresh().read(shelf, key)
    }

    /// Вся полка по порядку ключей; то, что не разбирается, пропускается.
    pub fn all<T: DeserializeOwned>(&self, shelf: Shelf) -> Vec<T> {
        let g = self.fresh();
        g.shelf(shelf)
            .filter_map(|i| serde_json::from_str(i.body.get()).ok())
            .collect()
    }

    /// Ключи полки по порядку.
    pub fn keys(&self, shelf: Shelf) -> Vec<Box<str>> {
        self.fresh().shelf(shelf).map(|i| i.key.clone()).collect()
    }

    /// Сколько раз менялась полка: по числу видно, пора ли перечитать своё.
    pub fn changes(&self, shelf: Shelf) -> u64 {
        self.fresh().changes.get(&shelf).copied().unwrap_or(0)
    }

    /// Знаний на полке.
    pub fn count(&self, shelf: Shelf) -> usize {
        self.fresh().shelf(shelf).count()
    }

    /// Разных слов в указателе.
    pub fn words(&self) -> usize {
        self.fresh().index.len()
    }

    /// Положить знание; прежнее под этим ключом заменяется. То же самое второй раз не пишется.
    ///
    /// # Errors
    /// Файл не записался: в банке остаётся прежнее.
    pub fn put(
        &self,
        shelf: Shelf,
        key: &str,
        card: Card<'_>,
        value: &impl Serialize,
    ) -> io::Result<()> {
        self.store(Entry::new(shelf, key, card, value)?)
    }

    /// То же готовой записью.
    ///
    /// # Errors
    /// Файл не записался: в банке остаётся прежнее.
    pub fn store(&self, entry: Entry) -> io::Result<()> {
        self.write(|_| Ok(vec![entry.0]))
    }

    /// Изменить знание, исходя из того, что в банке сейчас: другой Альфред между чтением и
    /// записью не вклинится, и счётчики двух процессов складываются, а не затирают друг друга.
    /// `change` отдаёт новую запись под тем же ключом; `None`: знание убрать.
    ///
    /// # Errors
    /// Файл не записался или `change` отказал: в банке остаётся прежнее.
    pub fn update<T: DeserializeOwned>(
        &self,
        shelf: Shelf,
        key: &str,
        change: impl FnOnce(Option<T>) -> io::Result<Option<Entry>>,
    ) -> io::Result<()> {
        self.write(|g| {
            let new = change(g.read(shelf, key))?;
            Ok(vec![new.map_or_else(
                || Line::bare(shelf.name(), key, None),
                |e| e.0,
            )])
        })
    }

    /// Убрать знание.
    ///
    /// # Errors
    /// Файл не записался.
    pub fn remove(&self, shelf: Shelf, key: &str) -> io::Result<()> {
        self.write(|_| Ok(vec![Line::bare(shelf.name(), key, None)]))
    }

    /// Записать то, что `make` решит по свежему банку. Замок файла берётся до замка памяти и
    /// держится до конца: чужая строка не встанет посреди, а поиск соседнего потока не ждёт
    /// чужого процесса.
    fn write(&self, make: impl FnOnce(&Inner) -> io::Result<Vec<Line>>) -> io::Result<()> {
        let _held = self.path.as_deref().map(Log::lock).transpose()?;
        let mut g = self.lock();
        g.refresh()?;
        if g.log.as_ref().map_or(Ok(false), Log::close_tail)? {
            g.refresh()?;
        }
        let mut new = make(&g)?;
        new.retain(|l| !g.has(l));
        if new.is_empty() {
            return Ok(());
        }
        // Перезапись это уборка: не вышла сейчас, выйдет в другой раз.
        let _ = g.tidy();
        let sync = new
            .iter()
            .any(|l| Shelf::named(&l.shelf).is_some_and(Shelf::durable));
        let Some(log) = &g.log else {
            g.take(new);
            return Ok(());
        };
        log.append(&new, sync)?;
        g.refresh()
    }

    /// Лучшие знания под слова `text`, не больше `limit`. `app`: только об этой программе;
    /// `shelf`: только с этой полки.
    pub fn find(
        &self,
        text: &str,
        app: Option<&str>,
        shelf: Option<Shelf>,
        limit: usize,
    ) -> Vec<Found> {
        let g = self.fresh();
        let item = |slot: Slot| g.items.get(slot as usize).and_then(Option::as_ref);
        let scores = g.index.score(text, |slot| {
            item(slot).is_some_and(|i| {
                app.is_none_or(|a| *i.app == *a) && shelf.is_none_or(|s| i.shelf == s)
            })
        });
        let mut best: Vec<(f32, &Item)> = scores
            .into_iter()
            .filter_map(|(slot, score)| Some((score, item(slot)?)))
            .collect();
        // При равенстве порядок по ключу: один и тот же вопрос даёт один и тот же ответ.
        best.sort_by(|(a, x), (b, y)| {
            b.total_cmp(a)
                .then_with(|| (x.shelf, &x.key).cmp(&(y.shelf, &y.key)))
        });
        best.truncate(limit);
        best.into_iter()
            .map(|(score, i)| Found {
                shelf: i.shelf,
                key: i.key.clone(),
                app: i.app.clone(),
                score,
            })
            .collect()
    }

    /// Перенести полку из старого файла `path` (строка JSON на запись), один раз и целиком. То,
    /// что в банке уже есть, новее старого файла и не трогается. Сам файл остаётся на месте: к
    /// прежней сборке можно вернуться.
    ///
    /// # Errors
    /// Старый файл не читается или банк не записался.
    pub fn import<T: DeserializeOwned>(
        &self,
        shelf: Shelf,
        path: &Path,
        mut entry: impl FnMut(T) -> io::Result<Entry>,
    ) -> io::Result<()> {
        const DONE: &str = "imported";
        // Книг прежних сборок бывает несколько (программы и сайты): отметка у каждой своя.
        let mut from = path.iter().rev().take(2).map(|p| p.to_string_lossy());
        let (file, folder) = (from.next(), from.next());
        let name = format!(
            "{}:{}/{}",
            shelf.name(),
            folder.unwrap_or_default(),
            file.unwrap_or_default()
        );
        let done = (Box::from(DONE), Box::from(name));
        if self.fresh().foreign.contains_key(&done) {
            return Ok(());
        }
        let mut bytes = Vec::new();
        match File::open(path) {
            Ok(file) => file.take(MAX_OLD).read_to_end(&mut bytes)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        let old = parsed(&bytes)
            .map(|t| entry(t).map(|e| e.0))
            .collect::<io::Result<Vec<Line>>>()?;
        self.write(|g| {
            if g.foreign.contains_key(&done) {
                return Ok(Vec::new());
            }
            let mut lines = old;
            lines.retain(|l| {
                Shelf::named(&l.shelf).is_some_and(|s| !g.keys.contains_key(&(s, l.key.clone())))
            });
            let mark = serde_json::value::to_raw_value(&true)?;
            lines.push(Line::bare(DONE, &done.1, Some(mark)));
            Ok(lines)
        })
    }
}

impl Inner {
    fn read<T: DeserializeOwned>(&self, shelf: Shelf, key: &str) -> Option<T> {
        let slot = *self.keys.get(&(shelf, key.into()))?;
        let item = self.items.get(slot as usize)?.as_ref()?;
        serde_json::from_str(item.body.get()).ok()
    }

    fn shelf(&self, shelf: Shelf) -> impl Iterator<Item = &Item> {
        self.keys
            .range((shelf, Box::default())..)
            .take_while(move |((s, _), _)| *s == shelf)
            .filter_map(|(_, slot)| self.items.get(*slot as usize)?.as_ref())
    }

    /// Уже ли в банке ровно это.
    fn has(&self, l: &Line) -> bool {
        let Some(shelf) = Shelf::named(&l.shelf) else {
            return self.foreign.contains_key(&(l.shelf.clone(), l.key.clone()));
        };
        let slot = self.keys.get(&(shelf, l.key.clone()));
        let there = slot.and_then(|s| self.items.get(*s as usize)?.as_ref());
        match (there, &l.body) {
            (None, None) => true,
            (Some(i), Some(body)) => {
                i.body.get() == body.get()
                    && (&i.app, &i.version, &i.words) == (&l.app, &l.version, &l.words)
            }
            _ => false,
        }
    }

    fn refresh(&mut self) -> io::Result<()> {
        let Some(log) = &mut self.log else {
            return Ok(());
        };
        match log.news()? {
            News::Same => {}
            News::More(lines) => self.take(lines),
            News::Fresh(lines) => {
                // Полки сменились целиком: счёт изменений обязан вырасти и у опустевших.
                let changes = std::mem::take(&mut self.changes);
                *self = Self {
                    log: self.log.take(),
                    changes: Shelf::ALL
                        .into_iter()
                        .map(|s| (s, changes.get(&s).copied().unwrap_or(0) + 1))
                        .collect(),
                    ..Self::default()
                };
                self.take(lines);
            }
        }
        Ok(())
    }

    fn take(&mut self, lines: Vec<Line>) {
        self.lines += lines.len();
        for line in lines {
            self.apply(line);
        }
    }

    fn apply(&mut self, line: Line) {
        let Some(own) = Shelf::named(&line.shelf) else {
            self.foreign
                .insert((line.shelf.clone(), line.key.clone()), line);
            return;
        };
        *self.changes.entry(own).or_default() += 1;
        let key = (own, line.key);
        if let Some(slot) = self.keys.remove(&key)
            && let Some(old) = self.items.get_mut(slot as usize).and_then(Option::take)
        {
            self.weight = self.weight.saturating_sub(old.weight());
            self.index.remove(slot, &old.words);
            self.free.push(slot);
        }
        let Some(body) = line.body else {
            return;
        };
        let slot = self.free.pop().unwrap_or_else(|| {
            self.items.push(None);
            Slot::try_from(self.items.len() - 1).unwrap_or(Slot::MAX)
        });
        let Some(place) = self.items.get_mut(slot as usize) else {
            return;
        };
        self.index.add(slot, &line.words);
        let item = Item {
            shelf: own,
            key: key.1.clone(),
            app: line.app,
            version: line.version,
            words: line.words,
            body,
        };
        self.weight += item.weight();
        *place = Some(item);
        self.keys.insert(key, slot);
    }

    /// Устаревшего в файле больше, чем живого.
    fn stale(&self) -> bool {
        let live = self.keys.len() + self.foreign.len();
        let size = self.log.as_ref().map_or(0, Log::size);
        self.lines > live * 2 + SPARE || size > self.weight * 3 + SPARE_BYTES
    }

    /// Переписать файл начисто, если пора. Звать под замком и с дочитанным журналом.
    fn tidy(&mut self) -> io::Result<()> {
        if !self.stale() {
            return Ok(());
        }
        if let Some(log) = &self.log {
            let live = self.keys.values();
            let live = live.filter_map(|s| self.items.get(*s as usize)?.as_ref());
            log.rewrite(live.map(Item::line).chain(self.foreign.values().cloned()))?;
        }
        self.refresh()
    }
}

impl std::fmt::Debug for Bank {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let g = self.lock();
        f.debug_struct("Bank")
            .field("file", &g.log.as_ref().map(Log::path))
            .field("items", &g.keys.len())
            .finish()
    }
}

#[cfg(test)]
mod tests;
