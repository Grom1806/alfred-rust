use std::collections::{BTreeMap, HashMap};
use std::ops::Bound;

use alfred_desktop::{UiRole, Via, normalize};
use alfred_domain::AppId;
use alfred_fuzzy::Matcher;

use crate::model::{AppMap, MapNode};

/// Ниже этой похожести узел не считается найденным.
const THRESHOLD: f32 = 0.75;
/// Сколько лучших вернуть.
const TOP: usize = 5;
/// Сколько индексов держим: по одному на программу, лишние выбрасываем.
const KEEP_INDEXES: usize = 8;
/// Нечёткому слову разрешена такая разница в длине.
const FUZZY_LEN_GAP: usize = 2;

/// Слово карты и узлы, где оно встречается.
#[derive(Debug, Default)]
struct Posting {
    /// Все узлы по возрастанию номера: так списки разных слов пересекаются слиянием.
    all: Vec<u32>,
    /// Лучшие по порядку выдачи ([`rank`]), когда узлов больше [`TOP`]; иначе пусто и годится `all`.
    best: Vec<u32>,
}

impl Posting {
    fn best(&self) -> &[u32] {
        if self.best.is_empty() {
            &self.all
        } else {
            &self.best
        }
    }
}

/// Слова отсортированы, поэтому поиск по началу слова — это диапазон.
type Postings = BTreeMap<Box<str>, Posting>;

/// Указатель по карте: поиск идёт по словам, а не по всем узлам. Строится один раз на карту
/// (линейно по узлам) и держит нормализованные имена, порядок выдачи и списки узлов по словам.
#[derive(Debug)]
struct MapIndex {
    /// Адрес буфера узлов, число узлов и время постройки: если всё совпало, это та же карта.
    at: usize,
    built_at: u64,
    len: usize,
    names: Vec<Box<str>>,
    /// Порядок выдачи при равной оценке: меньше — лучше.
    rank: Vec<u32>,
    /// Полное имя → лучшие узлы.
    exact: HashMap<Box<str>, Vec<u32>>,
    words: Postings,
    help: Postings,
    help_text: HashMap<u32, Box<str>>,
}

/// Порядок выдачи при равной оценке: с горячей клавишей (быстрее всего действовать ею), затем
/// видимые сразу, затем те, что надо раскрывать, затем с коротким путём.
fn rank_of(n: &MapNode) -> u32 {
    (u32::from(n.shortcut.is_none()) << 24)
        | (u32::from(n.via != Via::Direct) << 16)
        | u32::try_from(n.path.len()).unwrap_or(0xFFFF).min(0xFFFF)
}

fn add_words(into: &mut Postings, text: &str, node: u32) {
    for w in text.split(' ').filter(|w| !w.is_empty()) {
        let p = match into.get_mut(w) {
            Some(p) => p,
            None => into.entry(w.into()).or_default(),
        };
        if p.all.last() != Some(&node) {
            p.all.push(node);
        }
    }
}

/// Оставить в `v` лучшие [`TOP`] по `rank`, по порядку выдачи.
fn keep_best(v: &mut Vec<u32>, rank: &[u32]) {
    let key = |i: &u32| (rank[*i as usize], *i);
    if v.len() > TOP {
        v.select_nth_unstable_by_key(TOP - 1, key);
        v.truncate(TOP);
    }
    v.sort_unstable_by_key(key);
}

fn finish(p: &mut Postings, rank: &[u32]) {
    for post in p.values_mut() {
        if post.all.len() > TOP {
            post.best = post.all.clone();
            keep_best(&mut post.best, rank);
        }
    }
}

impl MapIndex {
    fn build(map: &AppMap) -> Self {
        let rank: Vec<u32> = map.nodes.iter().map(rank_of).collect();
        let mut index = Self {
            at: map.nodes.as_ptr() as usize,
            built_at: map.built_at,
            len: map.nodes.len(),
            names: Vec::with_capacity(map.nodes.len()),
            rank,
            exact: HashMap::new(),
            words: Postings::new(),
            help: Postings::new(),
            help_text: HashMap::new(),
        };
        for (i, n) in map.nodes.iter().enumerate() {
            let Ok(id) = u32::try_from(i) else { break };
            let name = normalize(&n.name);
            add_words(&mut index.words, &name, id);
            if let Some(h) = n.help.as_deref() {
                let h = normalize(h);
                add_words(&mut index.help, &h, id);
                index.help_text.insert(id, h.into_boxed_str());
            }
            if !name.is_empty() {
                index
                    .exact
                    .entry(name.as_str().into())
                    .or_default()
                    .push(id);
            }
            index.names.push(name.into_boxed_str());
        }
        finish(&mut index.words, &index.rank);
        finish(&mut index.help, &index.rank);
        for v in index.exact.values_mut() {
            keep_best(v, &index.rank);
        }
        index
    }

    fn fits(&self, map: &AppMap) -> bool {
        self.at == map.nodes.as_ptr() as usize
            && self.built_at == map.built_at
            && self.len == map.nodes.len()
    }
}

/// Слова, начинающиеся с `prefix`, вместе с их узлами.
fn with_prefix<'a>(p: &'a Postings, prefix: &str) -> Vec<&'a Posting> {
    p.range::<str, _>((Bound::Included(prefix), Bound::Unbounded))
        .take_while(|(w, _)| w.starts_with(prefix))
        .map(|(_, v)| v)
        .collect()
}

/// Каждое слово запроса — начало какого-то слова подписи.
fn every_word_starts(name: &str, q: &str) -> bool {
    q.split(' ')
        .all(|w| name.split(' ').any(|x| x.starts_with(w)))
}

/// Списки узлов слова запроса: по началу слова, а если таких слов нет — по похожим (опечатка).
/// Второе значение: слово найдено нечётко.
fn lists_of<'a>(matcher: &mut Matcher, p: &'a Postings, word: &str) -> (Vec<&'a Posting>, bool) {
    let exact = with_prefix(p, word);
    if !exact.is_empty() {
        return (exact, false);
    }
    let first = word.chars().next();
    let len = word.chars().count();
    let near = p
        .iter()
        .filter(|(w, _)| {
            w.chars().next() == first && w.chars().count().abs_diff(len) <= FUZZY_LEN_GAP + len / 3
        })
        .filter(|(w, _)| matcher.similarity(word, w) >= THRESHOLD)
        .map(|(_, v)| v)
        .collect();
    (near, true)
}

/// Узлы всех списков по возрастанию номера, без повторов.
fn union(lists: &[&Posting]) -> Vec<u32> {
    let mut v: Vec<u32> = lists.iter().flat_map(|p| p.all.iter().copied()).collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// Отметки узлов из списков: проверка «есть ли узел» за одну операцию без сортировки.
fn marks(lists: &[&Posting], nodes: usize) -> Vec<u64> {
    let mut bits = vec![0_u64; nodes.div_ceil(64)];
    for p in lists {
        for &i in &p.all {
            bits[i as usize / 64] |= 1 << (i % 64);
        }
    }
    bits
}

/// Пересечение двух возрастающих списков слиянием.
fn intersect(a: &[u32], b: &[u32]) -> Vec<u32> {
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                out.push(a[i]);
                i += 1;
                j += 1;
            }
        }
    }
    out
}

/// Сколько пересечённых кандидатов оцениваем: остальное хуже по порядку выдачи.
const SCORE_AT_MOST: usize = 256;

/// Нечёткий поиск по подписям карты (русский и английский интерфейс). Хранит рабочие буферы и
/// указатели по картам, поэтому поиск не обходит узлы и не выделяет память на каждый.
#[derive(Debug, Default)]
pub struct MapFinder {
    matcher: Matcher,
    indexes: HashMap<AppId, MapIndex>,
}

impl MapFinder {
    /// Новый поисковик.
    pub fn new() -> Self {
        Self::default()
    }

    /// Лучшие узлы под запрос, сначала самые похожие; при равенстве — с горячей клавишей
    /// (быстрее всего действовать ею), затем видимые сразу, затем те, что надо раскрывать.
    /// Пустой запрос ничего не находит.
    pub fn find<'a>(&mut self, map: &'a AppMap, query: &str) -> Vec<&'a MapNode> {
        self.find_at(map, query)
            .into_iter()
            .map(|(_, i)| &map.nodes[i])
            .collect()
    }

    /// То же, но с номерами узлов в карте и оценками: так берётся путь ([`AppMap::trail`]).
    pub fn find_at(&mut self, map: &AppMap, query: &str) -> Vec<(f32, usize)> {
        let q = normalize(query);
        if q.is_empty() {
            return Vec::new();
        }
        let Self { matcher, indexes } = self;
        if !indexes.get(&map.app).is_some_and(|i| i.fits(map)) {
            if indexes.len() >= KEEP_INDEXES {
                indexes.clear();
            }
            indexes.insert(map.app.clone(), MapIndex::build(map));
        }
        let Some(index) = indexes.get(&map.app) else {
            return Vec::new();
        };
        let mut out: Vec<(f32, u32)> = Vec::new();
        for &i in index.exact.get(q.as_str()).map_or(&[][..], Vec::as_slice) {
            out.push((1.0, i));
        }
        by_words(matcher, index, &index.words, &q, false, &mut out);
        // Подсказка элемента: ниже имени и только если имён не хватило.
        if out.len() < TOP {
            by_words(matcher, index, &index.help, &q, true, &mut out);
        }
        out.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then_with(|| index.rank[a.1 as usize].cmp(&index.rank[b.1 as usize]))
                .then_with(|| a.1.cmp(&b.1))
        });
        out.dedup_by_key(|x| x.1);
        out.truncate(TOP);
        out.into_iter().map(|(s, i)| (s, i as usize)).collect()
    }

    /// `AutomationId` узла, который называется ровно `name` (после нормализации) и годен по виду:
    /// по нему элемент берётся напрямую. Нужен единственный ответ: если одинаковое имя у узлов
    /// с разными идентификаторами или у одного из них идентификатора нет, возвращается `None`.
    pub fn direct_id<'a>(
        &mut self,
        map: &'a AppMap,
        name: &str,
        roles: &[UiRole],
    ) -> Option<&'a str> {
        let want = normalize(name);
        let mut id: Option<&str> = None;
        let mut any = false;
        for n in self.find(map, name) {
            if !roles.contains(&n.role) || normalize(&n.name) != want {
                continue;
            }
            any = true;
            let this = n.auto_id.as_deref()?;
            match id {
                Some(prev) if prev != this => return None,
                _ => id = Some(this),
            }
        }
        any.then_some(id).flatten()
    }
}

/// Узлы под запрос по словам одного указателя (имена или подсказки), оценки дописываются в `out`.
/// Имя: запрос внутри 0,9; все слова — целые слова 0,85; начала слов 0,8; опечатка — по
/// похожести. Подсказка: 0,78.
fn by_words(
    matcher: &mut Matcher,
    index: &MapIndex,
    postings: &Postings,
    q: &str,
    help: bool,
    out: &mut Vec<(f32, u32)>,
) {
    let mut per_word: Vec<(Vec<&Posting>, bool)> = Vec::new();
    for w in q.split(' ') {
        let (lists, fuzzy) = lists_of(matcher, postings, w);
        if lists.is_empty() {
            return;
        }
        per_word.push((lists, fuzzy));
    }
    let fuzzy = per_word.iter().any(|(_, f)| *f);
    let mut cands: Vec<u32> = if let [(lists, _)] = per_word.as_slice() {
        // Одно слово: хватает лучших каждого списка, остальные хуже по порядку выдачи.
        lists
            .iter()
            .flat_map(|p| p.best().iter().copied())
            .collect()
    } else {
        per_word.sort_by_key(|(l, _)| l.iter().map(|p| p.all.len()).sum::<usize>());
        let mut words = per_word.iter().map(|(l, _)| l.as_slice());
        let mut acc = match words.next() {
            Some([one]) => one.all.clone(),
            Some(many) => union(many),
            None => Vec::new(),
        };
        for lists in words {
            if acc.is_empty() {
                break;
            }
            match lists {
                [one] => acc = intersect(&acc, &one.all),
                many => {
                    let bits = marks(many, index.names.len());
                    acc.retain(|&i| bits[i as usize / 64] >> (i % 64) & 1 == 1);
                }
            }
        }
        if acc.len() > SCORE_AT_MOST {
            keep_best_n(&mut acc, &index.rank, SCORE_AT_MOST);
        }
        acc
    };
    cands.sort_unstable();
    cands.dedup();
    for i in cands {
        let name = &index.names[i as usize];
        let score = if help {
            let ok = index
                .help_text
                .get(&i)
                .is_some_and(|h| every_word_starts(h, q));
            if !ok {
                continue;
            }
            0.78
        } else if fuzzy {
            matcher.similarity(q, name)
        } else if name.contains(q) {
            0.9
        } else if q.split(' ').all(|w| name.split(' ').any(|x| x == w)) {
            0.85
        } else if every_word_starts(name, q) {
            0.8
        } else {
            continue;
        };
        if score >= THRESHOLD {
            out.push((score, i));
        }
    }
}

fn keep_best_n(v: &mut Vec<u32>, rank: &[u32], n: usize) {
    v.select_nth_unstable_by_key(n - 1, |i| (rank[*i as usize], *i));
    v.truncate(n);
}
