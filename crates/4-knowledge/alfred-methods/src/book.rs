//! Книга приёмов: найти подходящий, учесть удачу и сбой.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::method::{Method, Refuse, Roles, learn};
use crate::phrase::words;
use crate::table::Table;

/// Больше приёмов не держим: уходит давно не нужный.
const MAX_METHODS: usize = 500;
/// Больше приёмов в коротком вопросе не показываем.
const MAX_ASKED: usize = 40;

/// Просьба узнать приём. Ответ в одну строку, поэтому обращение короткое.
pub const CHOOSE_SYSTEM: &str = "\
A voice assistant has learned some methods for spreadsheets. The user's request may ask for one of \
them in other words. Each method is named by the words it was learned with, and by its formula if it \
writes one; <...> are the parts that change. Answer with one line and nothing else: the method \
number, then one value for each different <...> in the order they first appear in its words, \
separated by ` | `, for example `3 | Price | 10`. Write a column exactly as in the list of \
columns; write a number or a name exactly as in the request.\n\
Choose a method only if doing it, with these values, is the whole request: the same action, the same \
direction, place, colour and kind, nothing missing and nothing extra. If the request also has a \
condition, an exception, a second action, a refusal, or a detail that the method does not name, or a \
value is not said in the request, or you are not sure, answer `none`. A wrong choice changes the \
user's document; `none` costs nothing.";

/// Что дало новое удачное дело.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Learned {
    /// Новый приём, пока вышел на одной таблице.
    New,
    /// Тот же приём вышел ещё раз.
    Again,
    /// Просьба та же, а сделано иначе: приём заменён и снова ждёт подтверждения.
    Replaced,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Entry {
    method: Method,
    /// На скольких разных таблицах вышел.
    wins: u32,
    /// Отпечаток последней таблицы: та же самая вторым подтверждением не считается.
    seen: u64,
    /// Порядок последнего обращения.
    used: u64,
    /// Сколько раз хозяин поправил эту просьбу. Тогда приём снова годится только после двух разных
    /// таблиц, а после второй поправки только после урока.
    #[serde(default, skip_serializing_if = "is_zero")]
    fixes: u8,
    /// Приёмы, которые он забраковал: ровно такой возвращает только урок или слово хозяина.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rejected: Vec<Method>,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_zero(n: &u8) -> bool {
    *n == 0
}

impl Entry {
    /// Можно ли повторять без мозга.
    const fn live(&self) -> bool {
        self.fixes == 0 || self.wins >= 2
    }
}

/// Приём, который мозг узнал в просьбе другими словами.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    /// Просьба словами приёма: для [`Book::reword`] после сверки.
    pub known: String,
    /// Операции, как от мозга.
    pub ops: String,
}

/// Приёмы одной программы. Хранение на стороне вызывающего: книга сериализуется целиком.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Book {
    entries: Vec<Entry>,
    clock: u64,
}

/// Отпечаток устройства таблицы: место, размер и шапка.
fn print(table: &Table) -> u64 {
    // FNV: отпечаток лежит в файле, поэтому не должен зависеть от сборки.
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    let mut eat = |bytes: &[u8]| {
        for b in bytes {
            h = (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    for n in [table.head, table.first, table.last] {
        eat(&n.to_le_bytes());
    }
    for c in &table.columns {
        eat(&c.index.to_le_bytes());
        eat(c.name.as_bytes());
        eat(b"\n");
    }
    h
}

impl Book {
    /// Сколько приёмов.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Пуста ли книга.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Запомнить дело, сверенное и сделанное без поправок.
    ///
    /// # Errors
    /// [`Refuse`]: дело не обобщается.
    pub fn learn(&mut self, request: &str, table: &Table, reply: &str) -> Result<Learned, Refuse> {
        let method = learn(request, table, reply)?;
        self.clock += 1;
        let (now, seen) = (self.clock, print(table));
        if let Some(e) = self
            .entries
            .iter_mut()
            .find(|e| e.method.spots == method.spots)
        {
            e.used = now;
            if e.rejected.contains(&method) {
                return Err(Refuse::Rejected);
            }
            if e.method == method {
                e.wins += u32::from(e.seen != seen);
                e.seen = seen;
                return Ok(Learned::Again);
            }
            *e = Entry {
                method,
                wins: 1,
                seen,
                used: now,
                fixes: e.fixes,
                rejected: std::mem::take(&mut e.rejected),
            };
            return Ok(Learned::Replaced);
        }
        self.add(method, seen);
        Ok(Learned::New)
    }

    /// Добрать из другой книги доказанное на двух таблицах. Свои приёмы не трогаются и не
    /// вытесняются. Возвращает, сколько добавлено.
    pub fn import(&mut self, other: &Self) -> usize {
        let mut added = 0;
        for e in &other.entries {
            let known = |own: &Entry| own.method.spots == e.method.spots;
            if e.wins < 2
                || !e.method.replayable()
                || self.entries.len() >= MAX_METHODS
                || self.entries.iter().any(known)
            {
                continue;
            }
            self.clock += 1;
            self.entries.push(Entry {
                used: self.clock,
                // Первый повтор на новом месте ещё сверяется с просьбой.
                wins: 1,
                ..e.clone()
            });
            added += 1;
        }
        added
    }

    /// Есть ли приём на эту просьбу; таблица ещё не читалась.
    #[must_use]
    pub fn asks(&self, request: &str) -> bool {
        self.live().any(|e| e.method.asks(request))
    }

    /// Операции для просьбы и таблицы без мозга. Приёмы дали разное: ничего, решает мозг.
    #[must_use]
    pub fn recall(&self, request: &str, table: &Table) -> Option<String> {
        let mut made: Option<String> = None;
        for e in self.live() {
            if let Ok(ops) = e.method.bind(request, table) {
                if made.as_ref().is_some_and(|m| *m != ops) {
                    return None;
                }
                made = Some(ops);
            }
        }
        made
    }

    /// Вышел ли приём на двух разных таблицах.
    #[must_use]
    pub fn mastered(&self, request: &str, table: &Table) -> bool {
        self.live()
            .any(|e| e.wins >= 2 && e.method.bind(request, table).is_ok())
    }

    /// Повтор сверен: ещё одна таблица в пользу приёма.
    pub fn worked(&mut self, request: &str, table: &Table) {
        self.clock += 1;
        let (now, seen) = (self.clock, print(table));
        for e in &mut self.entries {
            if !e.rejected.contains(&e.method) && e.method.bind(request, table).is_ok() {
                e.used = now;
                e.wins += u32::from(e.seen != seen);
                e.seen = seen;
            }
        }
    }

    /// Повтор не сошёлся со сверкой: приём забыт, дальше решает мозг. Возвращает, сколько забыто.
    pub fn failed(&mut self, request: &str, table: &Table) -> usize {
        let mut hit = 0;
        self.entries.retain_mut(|e| {
            if e.method.bind(request, table).is_err() {
                return true;
            }
            hit += 1;
            // Что его поправлял хозяин, помнится и дальше.
            e.wins = 0;
            e.fixes > 0
        });
        hit
    }

    /// Хозяин поправил дело с этой просьбой, сделанное операциями `reply`. Приём снимается сразу,
    /// даже если он ещё не был выучен.
    pub fn corrected(&mut self, request: &str, table: &Table, reply: &str) {
        let done = learn(request, table, reply).ok();
        if let Some(done) = &done
            && !self.entries.iter().any(|e| e.method.spots == done.spots)
        {
            self.clock += 1;
            self.add(done.clone(), print(table));
        }
        for e in &mut self.entries {
            let wrong = match &done {
                Some(done) if e.method.spots == done.spots => done,
                _ if e.method.bind(request, table).is_ok() => &e.method,
                _ => continue,
            };
            let wrong = wrong.clone();
            // Пока новый не доказан, это всё та же поправка.
            e.fixes = e.fixes.saturating_add(u8::from(e.live()));
            e.wins = 0;
            if !e.rejected.contains(&wrong) {
                e.rejected.push(wrong);
            }
        }
    }

    /// Хозяин сказал, что дело операциями `reply` сделано верно. `false`: способ не ждал его слова
    /// или поправлен дважды, и вернёт его только урок.
    pub fn approved(&mut self, request: &str, table: &Table, reply: &str) -> bool {
        let Ok(done) = learn(request, table, reply) else {
            return false;
        };
        let waits = |e: &&mut Entry| e.method.spots == done.spots && !e.live() && e.fixes < 2;
        let Some(e) = self.entries.iter_mut().find(waits) else {
            return false;
        };
        e.rejected.retain(|r| *r != done);
        e.method = done;
        e.wins = 1;
        e.seen = print(table);
        true
    }

    /// Урок доказал приём: прежняя поправка его больше не держит.
    pub fn pardon(&mut self, request: &str, table: &Table, reply: &str) {
        if let Ok(done) = learn(request, table, reply) {
            for e in &mut self.entries {
                e.rejected.retain(|r| *r != done);
            }
        }
    }

    /// Поправлен дважды: удачи в обычных делах его больше не возвращают, только урок.
    #[must_use]
    pub fn needs_lesson(&self, request: &str) -> bool {
        let mut barred = self.entries.iter().filter(|e| e.fixes > 1 && !e.live());
        barred.any(|e| e.method.asks(request))
    }

    fn live(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| e.live())
    }

    /// Приёмы для короткого вопроса: сначала похожие словами, потом свежие, каждый один раз.
    fn shortlist(&self, request: &str) -> Vec<&Method> {
        let said = words(request);
        let mut all: Vec<&Entry> = self.live().collect();
        all.sort_by_key(|e| std::cmp::Reverse((e.method.common(&said), e.used)));
        let mut out: Vec<&Method> = Vec::new();
        for e in all {
            // Те же операции под другими словами это тот же приём.
            if !out.iter().any(|m| m.twin(&e.method)) {
                out.push(&e.method);
            }
        }
        out.truncate(MAX_ASKED);
        out
    }

    /// Короткий вопрос мозгу вместо полного: просят ли один из этих приёмов. Идёт вместе с
    /// [`CHOOSE_SYSTEM`], когда [`Self::recall`] ничего не дал. `None`: спрашивать не о чем.
    #[must_use]
    pub fn question(&self, request: &str, table: &Table) -> Option<String> {
        self.listing(request, table)
    }

    /// Столбцы, приёмы и просьба для короткого вопроса.
    pub(crate) fn listing(&self, request: &str, table: &Table) -> Option<String> {
        let list = self.shortlist(request);
        if list.is_empty() || words(request).is_empty() {
            return None;
        }
        let heads: Vec<&str> = table.columns.iter().map(|c| &*c.name).collect();
        let mut out = format!("columns: {}\nmethods:\n", heads.join(" | "));
        for (n, m) in list.iter().enumerate() {
            let _ = writeln!(out, "{}. {}", n + 1, m.title());
        }
        // Просьба одной строкой: новой строки списка в ней не появится.
        let request: Vec<&str> = request.split_whitespace().collect();
        let _ = write!(out, "request: {}", request.join(" "));
        Some(out)
    }

    /// Ответ на [`Self::question`]. `None`: ни один приём не подошёл или есть хоть какое-то
    /// сомнение; дело идёт обычным путём. Книга между вопросом и ответом меняться не должна.
    #[must_use]
    pub fn answered(&self, request: &str, reply: &str, table: &Table) -> Option<Chosen> {
        let reply = reply.trim().trim_matches('`').trim();
        if reply.lines().count() != 1 {
            return None;
        }
        self.chosen(request, request, reply, table, None)
    }

    /// Строка ответа о части `part` просьбы `request`. `it`: столбец прошлого дела, его часть
    /// может не называть.
    pub(crate) fn chosen(
        &self,
        request: &str,
        part: &str,
        line: &str,
        table: &Table,
        it: Option<&str>,
    ) -> Option<Chosen> {
        let (method, known) = self.pointed(request, line)?;
        let ops = method.retold(part, &known, table, it)?;
        Some(Chosen { known, ops })
    }

    /// Приём из строки ответа и просьба его словами.
    fn pointed(&self, request: &str, line: &str) -> Option<(Method, String)> {
        let mut parts = line.split('|').map(str::trim);
        let n: usize = parts.next()?.trim_end_matches('.').parse().ok()?;
        let method = self.shortlist(request).get(n.checked_sub(1)?)?.roomy();
        let known = method.worded(&parts.collect::<Vec<_>>())?;
        Some((method, known))
    }

    pub(crate) fn worded(&self, request: &str, line: &str) -> Option<String> {
        self.pointed(request, line).map(|p| p.1)
    }

    /// Чем заполнены роли просьбы словами приёма; `None`: приёма нет или их понимают по-разному.
    pub(crate) fn roles(&self, known: &str, table: &Table) -> Option<Roles> {
        let mut found = self
            .entries
            .iter()
            .filter(|e| e.live())
            .filter_map(|e| e.method.roles(known, table));
        let one = found.next()?;
        found.all(|f| f == one).then_some(one)
    }

    /// Единственный столбец, о котором просьба, узнанная приёмом.
    pub(crate) fn subject(&self, request: &str, table: &Table) -> Option<String> {
        let all = self.live();
        let mut found = all.filter_map(|e| e.method.subject(request, table));
        let one = found.next()?;
        found.all(|f| f == one).then_some(one)
    }

    /// Просьба другими словами: `known` это она же словами одного из приёмов. Звать после того,
    /// как сделанное по `known` прошло сверку. Дальше и эти слова узнаются без мозга.
    pub fn reword(&mut self, request: &str, known: &str, table: &Table) -> bool {
        let mut made = self
            .live()
            .filter_map(|e| e.method.roomy().reworded(request, known, table));
        let (first, other) = (made.next(), made.next());
        drop(made);
        let (Some(method), None) = (first, other) else {
            return false;
        };
        if self.entries.iter().any(|e| e.method.spots == method.spots) {
            return false;
        }
        self.clock += 1;
        self.add(method, print(table));
        true
    }

    fn add(&mut self, method: Method, seen: u64) {
        if self.entries.len() >= MAX_METHODS
            && let Some(old) = (0..self.entries.len()).min_by_key(|i| self.entries[*i].used)
        {
            self.entries.swap_remove(old);
        }
        self.entries.push(Entry {
            method,
            wins: 1,
            seen,
            fixes: 0,
            rejected: Vec::new(),
            used: self.clock,
        });
    }
}

#[cfg(test)]
mod tests;
