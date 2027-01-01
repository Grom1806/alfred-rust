//! Поиск по индексу: оценка имени, фильтры, порядок и неоднозначность.

use super::clock::{Clock, time_ok};
use super::{
    AMBIGUITY_MARGIN, Ambiguity, FileQuery, Found, Hit, Sort, TimeFilter, WORD_THRESHOLD, is_stop,
};
use crate::folder::when_came;
use crate::index::{Entry, FileIndex, name_key, stem};
use crate::kind::Kind;
use crate::pathutil::{clean, starts_with};
use crate::tidy::{DOCS, unfinished};
use alfred_fuzzy::{Matcher, begins_with_name, telling_words};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

/// Столько слов бывает в имени папки, названной вслух.
const FOLDER_WORDS: usize = 6;
/// С такой похожести слово годится в «похожие»: их только называют, но не берут.
const NEAR_WORD: f32 = 0.66;
/// Папка файла и папка над ней: выше место его именем уже не зовут.
const PLACES: usize = 2;

/// Имя папки для сравнения: без регистра, «ё», знаков и лишних пробелов.
fn folder_key(name: &str) -> String {
    let words = name.split(|c: char| !c.is_alphanumeric());
    let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    words.join(" ").to_lowercase().replace('ё', "е")
}

fn named_so(dir: &Path, key: &str) -> bool {
    dir.components()
        .any(|c| folder_key(&c.as_os_str().to_string_lossy()) == key)
}

fn query_keys(name: &str) -> Vec<Box<str>> {
    name.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .filter(|w| !is_stop(&w.to_lowercase()))
        .map(name_key)
        .filter(|k| !k.is_empty())
        .collect()
}

/// Расширение в конце просьбы: «заметка.txt», но не «план v2.0» и не «см. выше». Точка или кавычка
/// после него кончает фразу.
pub(super) fn split_ext(name: &str) -> Option<(&str, &str)> {
    let name = name.trim_end_matches(|c: char| !c.is_alphanumeric());
    let (stem, ext) = name.rsplit_once('.')?;
    let usable = (1..=5).contains(&ext.len())
        && ext.bytes().all(|b| b.is_ascii_alphanumeric())
        && ext.bytes().any(|b| b.is_ascii_alphabetic());
    (usable && !stem.trim().is_empty()).then_some((stem, ext))
}

/// Имя целиком без расширения, как его слышат.
fn named_key(name: &str) -> Box<str> {
    name_key(split_ext(name).map_or(name, |(stem, _)| stem))
}

/// Кончается ли имя этим расширением; регистр не важен.
fn ends_with_ext(name: &str, ext: &str) -> bool {
    let tail = name.rsplit_once('.').map(|(_, e)| e);
    tail.is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// «Уход» и «ухожу»: начало общее, а целиком слова непохожи.
fn same_start(a: &str, b: &str) -> bool {
    let start = |w: &str| w.char_indices().nth(2).map(|(at, c)| at + c.len_utf8());
    start(a).is_some_and(|end| a.get(..end) == start(b).and_then(|end| b.get(..end)))
}

/// Похожесть слова просьбы и слова имени. В коротком другая буква это другое слово, меняется только
/// конец: «июня» и «июля» не одно, а «кота» и «коты» одно.
fn alike(m: &mut Matcher, q: &str, t: &str) -> f32 {
    if *q == *t {
        return 1.0;
    }
    match q.chars().count().min(t.chars().count()) {
        0..=3 => 0.0,
        4 if !q.chars().take(3).eq(t.chars().take(3)) => 0.0,
        _ => m.similarity(q, t),
    }
}

/// Лучшее совпадение слова запроса с именем записи.
fn score_word(m: &mut Matcher, q: &str, entry: &Entry) -> f32 {
    let words = entry.key.split(' ');
    words.map(|t| alike(m, q, t)).fold(0.0, f32::max)
}

/// Сколько в имени лишних слов, если сказанное стоит в нём подряд: «маленький принц» в «Экзюпери,
/// Маленький принц». Короткие связки не мешают: «план неделю» и «План на неделю».
fn in_a_row(m: &mut Matcher, said: &[Box<str>], entry: &Entry) -> Option<usize> {
    let words: Vec<&str> = entry.key.split(' ').collect();
    let short = |w: &str| w.chars().count() <= 3;
    let mut same = |q: &str, t: &str| alike(m, q, t) >= WORD_THRESHOLD;
    let (first, rest) = said.split_first()?;
    let row = |from: usize| {
        let mut left = words[from + 1..].iter();
        same(first, words[from])
            && rest.iter().all(|q| {
                let next = left.find(|t| same(q, t) || !short(t));
                next.is_some_and(|t| same(q, t))
            })
    };
    (0..words.len())
        .any(row)
        .then(|| words.len().saturating_sub(said.len()))
}

/// Оценка имени записи: все слова запроса обязаны найтись, итог - среднее лучших совпадений.
fn score_name(m: &mut Matcher, qkeys: &[Box<str>], entry: &Entry) -> Option<f32> {
    if qkeys.is_empty() {
        return Some(1.0);
    }
    let mut total = 0.0;
    for q in qkeys {
        let best = score_word(m, q, entry);
        if best < WORD_THRESHOLD {
            return None;
        }
        total += best;
    }
    #[allow(clippy::cast_precision_loss)]
    Some(total / qkeys.len() as f32)
}

/// Сколько найденных спорят за первое место. Названный целиком ближе того, в чьём имени есть и другие
/// слова: «Викторина» и «Викторина для родителей» (проба 25.12). Одна папка с таким именем файлам дороги
/// не перебегает: «открой отчёт» скорее о файле. Зовут так и файл, и папку: который, решит хозяин.
fn namesakes(hits: &mut [(Hit, u64)], q: &FileQuery, name: &str) -> Ambiguity {
    let key = name_key(name);
    let is_folder = |h: &Hit| h.kind == Kind::Folder;
    let whole = |h: &Hit| {
        let own = h.path.file_name().and_then(|n| n.to_str());
        own.is_some_and(|n| name_key(stem(n, h.kind)) == key)
    };
    let folders_too = hits.iter().all(|(h, _)| is_folder(h))
        || hits.iter().any(|(h, _)| !is_folder(h) && whole(h));
    // «План на месяц»: срок бывает и частью имени, и тогда «план» это не всё, что он сказал.
    let is_all = q.time == TimeFilter::Any;
    let called = |h: &Hit| is_all && (folders_too || !is_folder(h)) && whole(h);
    // Порядок среди прочих остаётся прежним.
    hits.sort_by_key(|(h, _)| !called(h));
    let close = match hits.iter().take_while(|(h, _)| called(h)).count() {
        0 => {
            let top = hits.first().map_or(0.0, |(h, _)| h.score);
            let near = |(h, _): &&(Hit, u64)| top - h.score < AMBIGUITY_MARGIN;
            hits.iter().take_while(near).count()
        }
        whole => whole,
    };
    if close > 1 {
        Ambiguity::Several(close)
    } else {
        Ambiguity::Clear
    }
}

/// Который из файлов, стоящих по времени правки, появился последним. Кто правлен раньше, чем он
/// появился, появился ещё раньше: таких не спрашиваем.
fn last_came(hits: &[(Hit, u64)], came: impl Fn(&Path) -> Option<u64>) -> Option<usize> {
    let mut last: Option<(usize, u64)> = None;
    for (i, (hit, changed)) in hits.iter().enumerate() {
        if last.is_some_and(|(_, at)| at >= *changed) {
            break;
        }
        let at = came(&hit.path).unwrap_or(*changed);
        if last.is_none_or(|(_, best)| at > best) {
            last = Some((i, at));
        }
    }
    last.map(|(i, _)| i)
}

impl FileIndex {
    /// Ищет по запросу: сперва по имени, а не нашлось, то и по имени папки, в которой файл лежит.
    #[must_use]
    pub fn find(&self, q: &FileQuery, clock: Clock) -> Found {
        let found = self.by_words(q, clock);
        if found.hits.is_empty() {
            return self.by_place(q);
        }
        found
    }

    /// Слово о виде, сроке, размере или месте бывает и частью имени: «фото на документы», «Маленький
    /// принц», «план на неделю». Файл, который зовут сказанными словами, важнее догадки по их смыслу, а
    /// не нашлось по смыслу ничего, все они ищутся как имя.
    fn by_words(&self, q: &FileQuery, clock: Clock) -> Found {
        let count = |words: &str| words.split_whitespace().count();
        let split = count(&q.said) > count(&q.name);
        let nameless = q.name.is_empty() && q.time == TimeFilter::Any && q.sort == Sort::Relevance;
        let whole = FileQuery {
            name: q.said.clone(),
            kind: q.kind.filter(|_| q.only_kind),
            any_paper: false,
            time: TimeFilter::Any,
            sort: Sort::Relevance,
            ..q.clone()
        };
        if !q.whole.is_empty() {
            let placed = FileQuery {
                name: q.whole.clone(),
                folder: None,
                ..whole.clone()
            };
            let key = named_key(&placed.name);
            let found = self.called(&placed, |_, e| (e.key == key).then_some(0));
            if !found.hits.is_empty() {
                return found;
            }
        }
        let by_name = || self.find_kind(&whole, whole.kind.as_slice(), clock);
        if q.only_kind && q.kind == Some(Kind::Folder) {
            // «Папка архив»: что это папка, известно и так, значит «архив» её имя. Имени нет вовсе:
            // первая попавшаяся папка это не она.
            let found = if split { by_name() } else { Found::none() };
            if nameless || !found.hits.is_empty() {
                return found;
            }
        } else if split && nameless && !q.only_kind && !q.any_paper {
            // Вид у файла другой, чем называет само слово: «фото.txt» среди картинок. Папка не в счёт:
            // «открой видео» это не папка «Видео».
            let key = named_key(&whole.name);
            let other = |e: &Entry| e.kind != Kind::Folder && Some(e.kind) != q.kind;
            let found = self.called(&whole, |_, e| (other(e) && e.key == key).then_some(0));
            if !found.hits.is_empty() {
                return found;
            }
        }
        let found = self.by_sense(q, clock);
        if split && found.hits.is_empty() {
            return by_name();
        }
        if split && !q.name.is_empty() {
            let (keys, mut matcher) = (query_keys(&whole.name), Matcher::new());
            let named = self.called(&whole, |_, e| in_a_row(&mut matcher, &keys, e));
            // Тёзок различает смысл: вид, срок и размер он сказал не зря.
            let among = |hit: &Hit| named.hits.iter().any(|n| n.path == hit.path);
            if !named.hits.is_empty() && !found.hits.first().is_some_and(among) {
                return named;
            }
        }
        found
    }

    /// Одни слова просьбы в имени файла, другие в имени его папки: «афиша танцев» это
    /// «Танцы\афиша.txt» (25.12). Найтись обязаны все, и хоть одно в самом имени.
    fn by_place(&self, q: &FileQuery) -> Found {
        let name = if q.said.is_empty() { &q.name } else { &q.said };
        let said = query_keys(split_ext(name).map_or(name, |(stem, _)| stem));
        if said.len() < 2 || q.time != TimeFilter::Any || q.sort != Sort::Relevance {
            return Found::none();
        }
        let mut matcher = Matcher::new();
        let mut named = |e: &Entry| -> Vec<bool> {
            said.iter()
                .map(|q| score_word(&mut matcher, q, e) >= WORD_THRESHOLD)
                .collect()
        };
        let mut places: HashMap<PathBuf, Vec<bool>> = HashMap::new();
        for (dir, entries) in self.folders() {
            for e in entries.iter().filter(|e| e.kind == Kind::Folder) {
                let words = named(e);
                if words.contains(&true) {
                    places.insert(dir.join(&*e.name), words);
                }
            }
        }
        let whole = FileQuery {
            name: name.clone(),
            kind: q.kind.filter(|_| q.only_kind),
            ..q.clone()
        };
        self.called(&whole, |dir, e| {
            let above: Vec<_> = (dir.ancestors().take(PLACES))
                .filter_map(|d| places.get(d))
                .collect();
            if above.is_empty() {
                return None;
            }
            let own = named(e);
            let here = own.iter().filter(|w| **w).count();
            let all = (own.iter().enumerate()).all(|(i, w)| *w || above.iter().any(|p| p[i]));
            (all && here > 0).then(|| e.key.split(' ').count().saturating_sub(here))
        })
    }

    /// Те, кого зовут сказанными словами. `extra`: сколько в имени лишних слов, `None`: зовут иначе.
    /// Чем меньше лишних, тем ближе.
    fn called(
        &self,
        q: &FileQuery,
        mut extra: impl FnMut(&Path, &Entry) -> Option<usize>,
    ) -> Found {
        let ext = split_ext(&q.name).map(|(_, ext)| ext);
        let folder = q.folder.as_deref().map(clean);
        let within = q.within.as_deref().map(folder_key);
        let mut hits = Vec::new();
        for (dir, entries) in self.folders() {
            if folder.as_ref().is_some_and(|f| !starts_with(dir, f))
                || within.as_ref().is_some_and(|key| !named_so(dir, key))
            {
                continue;
            }
            for e in entries {
                if unfinished(&e.name)
                    || q.kind.is_some_and(|kind| kind != e.kind)
                    || ext.is_some_and(|x| !ends_with_ext(&e.name, x))
                {
                    continue;
                }
                let Some(extra) = extra(dir, e) else {
                    continue;
                };
                hits.push((
                    extra,
                    Hit {
                        path: dir.join(&*e.name),
                        size: e.size,
                        modified: UNIX_EPOCH + Duration::from_millis(e.mtime),
                        kind: e.kind,
                        score: 1.0,
                    },
                ));
            }
        }
        hits.sort_by(|(a_extra, a), (b_extra, b)| {
            a_extra
                .cmp(b_extra)
                .then_with(|| b.modified.cmp(&a.modified))
                .then_with(|| a.path.cmp(&b.path))
        });
        let closest = hits.first().map(|(extra, _)| *extra);
        hits.retain(|(extra, _)| Some(*extra) == closest);
        let ambiguity = if hits.len() > 1 {
            Ambiguity::Several(hits.len())
        } else {
            Ambiguity::Clear
        };
        hits.truncate(q.limit.max(1));
        let hits = hits.into_iter().map(|(_, hit)| hit).collect();
        Found { hits, ambiguity }
    }

    /// По смыслу слов: вид, срок и место отдельно, остальное имя.
    fn by_sense(&self, q: &FileQuery, clock: Clock) -> Found {
        let any_paper = q.any_paper && q.kind == Some(Kind::Doc);
        if !any_paper || !q.name.is_empty() {
            let found = self.find_kind(q, q.kind.as_slice(), clock);
            if !any_paper || !found.hits.is_empty() {
                return found;
            }
        }
        self.find_kind(q, DOCS, clock)
    }

    /// Среди файлов этих классов, пусто: любых. Названное расширение обязано совпасть; такого файла нет:
    /// имя ищется целиком, вдруг точка в нём ничего не значила.
    fn find_kind(&self, q: &FileQuery, kinds: &[Kind], clock: Clock) -> Found {
        if let Some((stem, ext)) = split_ext(&q.name) {
            let found = self.find_named(q, (stem, Some(ext)), kinds, clock);
            if !found.hits.is_empty() {
                return found;
            }
        }
        self.find_named(q, (&q.name, None), kinds, clock)
    }

    /// Похожие на `name`, когда поиск не нашёл ничего: совпала хотя бы половина слов, где угодно на
    /// диске. Лучшие `limit`: чем больше слов совпало, тем выше.
    #[must_use]
    pub fn near(&self, name: &str, only_folders: bool, limit: usize) -> Vec<Hit> {
        let name = split_ext(name).map_or(name, |(stem, _)| stem);
        let qkeys = query_keys(name);
        let mut matcher = Matcher::new();
        let mut near: Vec<(usize, f32, PathBuf, &Entry)> = Vec::new();
        for (dir, entries) in self.folders() {
            for e in entries {
                if only_folders && e.kind != Kind::Folder || unfinished(&e.name) {
                    continue;
                }
                let (mut words, mut score, mut telling) = (0, 0.0, false);
                for q in &qkeys {
                    let mut one = score_word(&mut matcher, q, e);
                    if one < NEAR_WORD && e.key.split(' ').any(|t| same_start(q, t)) {
                        one = NEAR_WORD;
                    }
                    if one >= NEAR_WORD {
                        words += 1;
                        score += one;
                        // Одно «за» или «12» двух файлов не роднит.
                        telling |= q.chars().count() > 3;
                    }
                }
                if telling && words * 2 >= qkeys.len() {
                    near.push((words, score, dir.join(&*e.name), e));
                }
            }
        }
        let most = near.iter().map(|n| n.0).max().unwrap_or(0);
        near.retain(|n| n.0 == most);
        near.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then(b.3.mtime.cmp(&a.3.mtime))
                .then_with(|| a.2.cmp(&b.2))
        });
        near.truncate(limit);
        let hits = near.into_iter().map(|(_, score, path, e)| Hit {
            path,
            size: e.size,
            modified: UNIX_EPOCH + Duration::from_millis(e.mtime),
            kind: e.kind,
            score,
        });
        hits.collect()
    }

    /// Сколько первых слов называют папку, которая есть на диске: в «проба таблицу ремонт» одно.
    /// Берётся самое длинное имя; ноль: такой папки нет.
    #[must_use]
    pub fn folder_words(&self, words: &[&str]) -> usize {
        let up_to = 1..=words.len().min(FOLDER_WORDS);
        let keys: Vec<String> = up_to.map(|n| folder_key(&words[..n].join(" "))).collect();
        let named = |dir: &Path| {
            let own = folder_key(&dir.file_name()?.to_string_lossy());
            let at = keys.iter().rposition(|k| *k == own && !own.is_empty())?;
            Some(at + 1)
        };
        let found = self.folders().filter_map(|(dir, _)| named(dir));
        found.max().unwrap_or(0)
    }

    /// Файлы, чьим именем начинается `said`: «договор аренды какая там сумма», а с `folders` папки.
    /// Недокачанного здесь нет.
    #[must_use]
    pub fn named_by(&self, said: &str, folders: bool) -> Vec<PathBuf> {
        // Сверка слов дорогая, а имён на диске сотни тысяч: сначала две первые буквы слова на слух.
        let start = |key: &str| {
            let mut letters = key.chars();
            (letters.next(), letters.next())
        };
        let wanted = telling_words(said)
            .first()
            .map(|word| start(&name_key(word)));
        let named = |e: &&Entry| {
            (e.kind == Kind::Folder) == folders
                && e.key.split(' ').any(|word| Some(start(word)) == wanted)
                && !unfinished(&e.name)
                && begins_with_name(said, stem(&e.name, e.kind)).is_some()
        };
        self.folders()
            .flat_map(|(dir, all)| all.iter().filter(named).map(|e| dir.join(&*e.name)))
            .collect()
    }

    fn find_named(
        &self,
        q: &FileQuery,
        (name, ext): (&str, Option<&str>),
        kinds: &[Kind],
        clock: Clock,
    ) -> Found {
        let qkeys = query_keys(name);
        let folder = q.folder.as_deref().map(clean);
        let within = q.within.as_deref().map(folder_key);
        let mut matcher = Matcher::new();
        // Выбор по времени или размеру без имени хозяина: недокачанное и пустое место под него
        // (Firefox кладёт его заранее) за готовый файл не выдаём.
        let by_sight = q.time != TimeFilter::Any || q.sort != Sort::Relevance;
        let coming = |e: &&Entry| by_sight && e.kind != Kind::Folder && unfinished(&e.name);
        // Папка новее своих файлов после любой правки внутри неё, а «последний» это файл.
        let last = q.time == TimeFilter::Latest;
        let fits = |kind| match kinds {
            [] => !(last && kind == Kind::Folder),
            kinds => kinds.contains(&kind),
        };
        let mut hits: Vec<(Hit, u64)> = Vec::new();
        for (dir, entries) in self.folders() {
            let inside = folder.as_ref().is_none_or(|f| starts_with(dir, f));
            // Сама названная папка записана у своего родителя.
            let holds = |f: &PathBuf| f.parent().is_some_and(|p| starts_with(dir, p));
            if !inside && !folder.as_ref().is_some_and(holds)
                || within.as_ref().is_some_and(|key| !named_so(dir, key))
            {
                continue;
            }
            // Место под недокачанное лежит рядом с ним и зовётся так же без последнего расширения.
            let mut not_ready: Vec<&str> = Vec::new();
            for e in entries.iter().filter(coming) {
                not_ready.push(&e.name);
                not_ready.extend(e.name.rsplit_once('.').map(|(whole, _)| whole));
            }
            for e in entries {
                if !fits(e.kind)
                    || !time_ok(q.time, e.mtime, clock)
                    || not_ready.contains(&&*e.name)
                    || ext.is_some_and(|x| !ends_with_ext(&e.name, x))
                {
                    continue;
                }
                let Some(score) = score_name(&mut matcher, &qkeys, e) else {
                    continue;
                };
                let path = dir.join(&*e.name);
                let named = |f: &PathBuf| !last && starts_with(&path, f);
                if !inside && !folder.as_ref().is_some_and(named) {
                    continue;
                }
                hits.push((
                    Hit {
                        path,
                        size: e.size,
                        modified: UNIX_EPOCH + Duration::from_millis(e.mtime),
                        kind: e.kind,
                        score,
                    },
                    e.mtime,
                ));
            }
        }
        let sort = if last && q.sort != Sort::Came {
            Sort::Newest
        } else {
            q.sort
        };
        hits.sort_by(|(a, am), (b, bm)| {
            match sort {
                Sort::Relevance => b.score.total_cmp(&a.score).then(bm.cmp(am)),
                Sort::Newest | Sort::Came => bm.cmp(am),
                Sort::Largest => b.size.cmp(&a.size),
                Sort::Smallest => a.size.cmp(&b.size),
            }
            .then_with(|| a.path.cmp(&b.path))
        });
        if sort == Sort::Came
            && let Some(i) = last_came(&hits, when_came)
        {
            hits.swap(0, i);
        }
        let limit = if last { 1 } else { q.limit.max(1) };
        let ambiguity = if sort == Sort::Relevance && !qkeys.is_empty() {
            namesakes(&mut hits, q, name)
        } else {
            Ambiguity::Clear
        };
        hits.truncate(limit);
        Found {
            hits: hits.into_iter().map(|(h, _)| h).collect(),
            ambiguity,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Договор скачали давно, а правили сегодня: последним скачан не он.
    #[test]
    fn an_edited_file_is_not_the_last_downloaded() {
        let hit = |name: &str| Hit {
            path: name.into(),
            size: 0,
            modified: UNIX_EPOCH,
            kind: Kind::Other,
            score: 1.0,
        };
        let hits = [(hit("договор"), 100), (hit("билет"), 90), (hit("чек"), 50)];
        let came = |path: &Path| match path.to_str() {
            Some("договор") => Some(10),
            Some("билет") => Some(89),
            _ => panic!("чек правлен раньше, чем появился билет"),
        };
        assert_eq!(last_came(&hits, came), Some(1));
        assert_eq!(last_came(&hits, |_| None), Some(0));
    }
}
