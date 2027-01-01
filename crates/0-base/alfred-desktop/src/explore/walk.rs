//! Обход дерева интерфейса: меню, вкладки, разделы, пределы.

use super::{
    ExploreLimits, Explored, FNV_START, HashMap, HashSet, Info, Instant, Kind, RawNode, Stop, Sub,
    Tree, UiRole, Via, danger_name, in_system_menu, leaves, lists_documents, mix, section_key,
    structural,
};

/// Глубина вложенных меню, глубже не раскрываем.
pub(super) const MENU_DEPTH: usize = 4;
/// Предел потомков одного раскрытого пункта.
pub(super) const REVEAL_CAP: usize = 400;
/// Предел потомков контейнера при сравнении вкладок.
pub(super) const TAB_CAP: usize = 800;
/// Сколько вкладок переключаем в одном разделе.
pub(super) const TABS_PER_SECTION: usize = 12;

/// Раскрывать ли пункт: годен ли по виду и состоянию, и не опасно ли имя.
pub(super) fn can_expand(i: &Info, static_pass: bool) -> bool {
    i.expandable()
        && i.enabled
        && i.kind != Kind::Password
        && !(static_pass && i.offscreen)
        && matches!(i.role, UiRole::MenuItem | UiRole::Button | UiRole::Other)
        && !danger_name(&i.name)
        && !lists_documents(&i.name)
        && !leaves(i)
}

pub(super) fn raw_node(info: &Info, parent: Option<u32>, via: Via) -> RawNode {
    let name: Box<str> = if info.kind == Kind::Content {
        Box::default()
    } else {
        info.name.clone()
    };
    RawNode {
        name,
        role: info.role,
        accelerator: info.accelerator.clone(),
        access_key: info.access_key.clone(),
        automation_id: info.automation_id.clone(),
        parent,
        value: None,
        help: info.help.clone(),
        via,
    }
}

/// Ключ узла среди детей одного родителя: так не дублируются пункты, которые программа
/// показывала и до раскрытия.
pub(super) fn node_key(parent: Option<u32>, info: &Info) -> u64 {
    let h = mix(FNV_START, &parent.unwrap_or(u32::MAX).to_le_bytes());
    let h = mix(h, info.name.as_bytes());
    let h = mix(h, &[info.role as u8]);
    mix(h, info.automation_id.as_deref().unwrap_or("").as_bytes())
}

pub(super) struct Walk<'a, T: Tree> {
    tree: &'a mut T,
    limits: ExploreLimits,
    abort: &'a dyn Fn() -> bool,
    started: Instant,
    nodes: Vec<RawNode>,
    /// Первые два номера пути каждого узла (и сколько их).
    heads: Vec<([u16; 2], u8)>,
    seen: HashSet<u64>,
    revealed: usize,
    stop: Option<Stop>,
    /// Раздел, который сейчас раскрывается или листается.
    section: Option<u32>,
}

impl<T: Tree> Walk<'_, T> {
    /// Окно пропало не от руки хозяина: дальше идти некуда.
    fn lost(&mut self) {
        if self.stop.is_none() && !self.tree.alive() && !self.tree.input_changed() {
            self.stop = Some(Stop::Gone);
        }
    }

    /// Перейти к разделу. Окно закрывается не сразу: пропажа, замеченная здесь, — вина прежнего.
    fn enter(&mut self, key: u32) {
        self.lost();
        if self.stop.is_none() {
            self.section = Some(key);
        }
    }

    /// Пора ли остановиться; причина запоминается.
    fn halted(&mut self) -> bool {
        if self.stop.is_none() {
            self.stop = if self.nodes.len() >= self.limits.max_nodes {
                Some(Stop::NodeCap)
            } else if self.started.elapsed() >= self.limits.budget {
                Some(Stop::Budget)
            } else if (self.abort)() || self.tree.input_changed() {
                Some(Stop::Aborted)
            } else {
                None
            };
        }
        self.stop.is_some()
    }

    /// Добавить потомков, найденных после раскрытия или выбора, под `parent`. Возвращает
    /// (индекс узла, элемент, сведения) для каждого добавленного.
    fn adopt<E: Clone>(
        &mut self,
        subs: &[Sub<E>],
        keep: impl Fn(usize) -> bool,
        parent: u32,
        via: Via,
    ) -> Vec<(u32, E, Info)> {
        let mut at: Vec<Option<u32>> = vec![None; subs.len()];
        let mut added = Vec::new();
        for (i, s) in subs.iter().enumerate() {
            if self.nodes.len() >= self.limits.max_nodes {
                self.stop.get_or_insert(Stop::NodeCap);
                break;
            }
            if !keep(i) || s.info.kind == Kind::Password {
                continue;
            }
            let p = match s.parent {
                None => parent,
                Some(k) => match at[k] {
                    Some(x) => x,
                    None => continue,
                },
            };
            if !self.seen.insert(node_key(Some(p), &s.info)) {
                continue;
            }
            let Ok(me) = u32::try_from(self.nodes.len()) else {
                break;
            };
            self.nodes.push(raw_node(&s.info, Some(p), via));
            self.heads.push(([0; 2], 0));
            self.revealed += 1;
            at[i] = Some(me);
            added.push((me, s.el.clone(), s.info.clone()));
        }
        added
    }

    /// Раскрыть пункт, прочитать, что под ним, и свернуть обратно.
    fn reveal_expand(&mut self, el: &T::El, me: u32, depth: usize) {
        if depth >= MENU_DEPTH || self.halted() {
            return;
        }
        if !self.tree.expand(el) {
            // Отказ бывает и оттого, что от раскрытия окно закрылось.
            self.lost();
            return;
        }
        let subs = self.tree.subtree(Some(el), REVEAL_CAP);
        let added = self.adopt(&subs, |_| true, me, Via::Expand);
        for (idx, child, info) in added {
            if can_expand(&info, false) && !self.halted() {
                self.reveal_expand(&child, idx, depth + 1);
            }
        }
        self.tree.collapse(el);
        self.lost();
    }

    /// Выбрать вкладку, прочитать, что в контейнере появилось нового, и вернуть прежнюю.
    fn reveal_tab(&mut self, group: &TabGroup<T::El>, el: &T::El, idx: u32) {
        if self.halted() {
            return;
        }
        if !self.tree.select(el) {
            self.lost();
            return;
        }
        let after = self.tree.subtree(group.container.as_ref(), TAB_CAP);
        // Новое — то, чего не было при прежней вкладке (каждое имя считается с кратностью).
        let mut left = group.base.clone();
        let fresh: Vec<bool> = after
            .iter()
            .map(|s| match left.get_mut(&base_key(&s.info)) {
                Some(n) if *n > 0 => {
                    *n -= 1;
                    false
                }
                _ => true,
            })
            .collect();
        let added = self.adopt(&after, |i| fresh[i], idx, Via::Select);
        for (child_idx, child, info) in added {
            if can_expand(&info, false) && !self.halted() {
                self.reveal_expand(&child, child_idx, 0);
            }
        }
        // Возврат обязателен, даже если обход уже оборван.
        self.tree.select(&group.original);
        self.lost();
    }
}

pub(super) fn base_key(i: &Info) -> u64 {
    let h = mix(FNV_START, i.name.as_bytes());
    let h = mix(h, &[i.role as u8]);
    mix(h, i.automation_id.as_deref().unwrap_or("").as_bytes())
}

/// Вкладки одного ряда: их контейнер, прежняя вкладка и то, что было видно до переключения.
pub(super) struct TabGroup<E> {
    original: E,
    container: Option<E>,
    base: HashMap<u64, u32>,
}

/// Видимое сразу: куда в карте попал каждый элемент подсписка, порядок, разделы с отпечатками.
pub(super) struct Seen {
    at: Vec<Option<u32>>,
    /// Индексы подсписка, вошедшие в карту.
    order: Vec<usize>,
    /// Ключ раздела, отпечаток, номер первого узла в `order`.
    sections: Vec<(u32, u64, usize)>,
}

/// Прочитать видимые сразу узлы: пути, ключи разделов, отпечатки структуры.
pub(super) fn read_static<T: Tree>(w: &mut Walk<'_, T>, subs: &[Sub<T::El>]) -> Seen {
    let limits = w.limits;
    let mut at: Vec<Option<u32>> = vec![None; subs.len()];
    let mut sibling: Vec<u32> = vec![0; subs.len()];
    let mut roots = 0_u32;
    let mut sections: Vec<(u32, u64, usize)> = Vec::new();
    let mut order: Vec<usize> = Vec::new();
    for (i, s) in subs.iter().enumerate() {
        if w.nodes.len() >= limits.max_nodes || s.info.kind == Kind::Password {
            continue;
        }
        let parent_at = match s.parent {
            None => None,
            Some(p) => match at[p] {
                Some(x) => Some(x),
                None => continue,
            },
        };
        let counter = match s.parent {
            Some(p) => &mut sibling[p],
            None => &mut roots,
        };
        let Ok(num) = u16::try_from(*counter) else {
            continue;
        };
        *counter += 1;
        let mut head = parent_at.map_or(([0; 2], 0), |p: u32| w.heads[p as usize]);
        let depth = usize::from(head.1) + 1;
        if depth > limits.max_depth {
            continue;
        }
        if let Some(slot) = head.0.get_mut(usize::from(head.1)) {
            *slot = num;
        }
        head.1 += 1;
        let Ok(me) = u32::try_from(w.nodes.len()) else {
            break;
        };
        w.seen.insert(node_key(parent_at, &s.info));
        w.nodes.push(raw_node(&s.info, parent_at, Via::Direct));
        w.heads.push(head);
        at[i] = Some(me);
        order.push(i);
        let key = section_key(&head.0[..usize::from(head.1.min(2))]);
        if sections.last().is_none_or(|(k, _, _)| *k != key) {
            sections.push((key, FNV_START, order.len() - 1));
        }
        if let Some(last) = sections.last_mut()
            && structural(s.info.role)
        {
            let mut h = mix(last.1, &[s.info.role as u8]);
            if s.info.kind != Kind::Content {
                h = mix(h, s.info.name.as_bytes());
            }
            last.1 = mix(h, s.info.automation_id.as_deref().unwrap_or("").as_bytes());
        }
    }
    Seen {
        at,
        order,
        sections,
    }
}

/// Изучить окно. Видимые сразу узлы читаются всегда (один запрос), раскрытие и вкладки — только
/// в разделах, чей отпечаток не совпал с `known`. Всё раскрытое сворачивается, прежние вкладки
/// возвращаются, даже если обход оборван.
pub fn walk<T: Tree>(
    tree: &mut T,
    limits: ExploreLimits,
    known: &[(u32, u64)],
    abort: &dyn Fn() -> bool,
) -> Explored {
    let started = Instant::now();
    let subs = tree.subtree(None, limits.max_nodes);
    let mut w = Walk {
        tree,
        limits,
        abort,
        started,
        nodes: Vec::with_capacity(subs.len()),
        heads: Vec::with_capacity(subs.len()),
        seen: HashSet::new(),
        revealed: 0,
        stop: None,
        section: None,
    };
    let Seen {
        at,
        order,
        sections,
    } = read_static(&mut w, &subs);
    let static_len = w.nodes.len();
    let mut done: Vec<(u32, u64)> = Vec::new();
    let mut skipped = 0;
    // Разделы, которые ещё надо раскрыть, и разделы с вкладками, которые ещё надо пролистать.
    let mut open: Vec<(u32, u64)> = Vec::new();
    for (n, &(key, hash, first)) in sections.iter().enumerate() {
        let end = sections.get(n + 1).map_or(order.len(), |s| s.2);
        if known.contains(&(key, hash)) {
            done.push((key, hash));
            skipped += 1;
            continue;
        }
        if w.stop.is_none() {
            w.enter(key);
            reveal_menus(&mut w, &subs, &at, &order[first..end]);
        }
        if w.stop.is_none() {
            open.push((key, hash));
        }
    }
    if limits.tabs {
        let keys = heads_of(&w, &order);
        let pending: Vec<u32> = open.iter().map(|(k, _)| *k).collect();
        let unfinished = if w.stop.is_none() {
            reveal_tabs(&mut w, &subs, &at, &keys, &pending)
        } else {
            // Вкладки не листали: разделы с ними изученными не считаются.
            let with_tabs =
                |i: usize| subs[i].info.role == UiRole::Tab && subs[i].info.selectable();
            keys.iter()
                .filter(|(i, _)| with_tabs(**i))
                .map(|(_, k)| *k)
                .collect()
        };
        open.retain(|(k, _)| !unfinished.contains(k));
    }
    done.extend(open);
    // Окно могло закрыться и после последнего действия.
    w.lost();
    // Раздел, на котором программа пропала, в следующий раз пропускается вместе с изученными.
    if w.stop == Some(Stop::Gone)
        && let Some(&(key, hash, _)) = sections.iter().find(|s| Some(s.0) == w.section)
        && !done.contains(&(key, hash))
    {
        done.push((key, hash));
    }
    let revealed = w.nodes.len() - static_len;
    Explored {
        nodes: w.nodes,
        done,
        revealed,
        skipped,
        stop: w.stop,
    }
}

/// Раскрыть пункты меню и выпадающие кнопки раздела.
pub(super) fn reveal_menus<T: Tree>(
    w: &mut Walk<'_, T>,
    subs: &[Sub<T::El>],
    at: &[Option<u32>],
    members: &[usize],
) {
    for &i in members {
        let s = &subs[i];
        if can_expand(&s.info, true)
            && !in_system_menu(subs, i)
            && let Some(me) = at[i]
        {
            if w.halted() {
                return;
            }
            w.reveal_expand(&s.el, me, 0);
        }
    }
}

/// Пути первых двух уровней узлов, вошедших в карту, по индексам подсписка.
pub(super) fn heads_of<T: Tree>(w: &Walk<'_, T>, order: &[usize]) -> HashMap<usize, u32> {
    order
        .iter()
        .enumerate()
        .map(|(n, &i)| {
            let (p, len) = w.heads[n];
            (i, section_key(&p[..usize::from(len.min(2))]))
        })
        .collect()
}

/// Пролистать вкладки в разделах из `pending`. Возвращает разделы, где вкладку не дочитали.
pub(super) fn reveal_tabs<T: Tree>(
    w: &mut Walk<'_, T>,
    subs: &[Sub<T::El>],
    at: &[Option<u32>],
    keys: &HashMap<usize, u32>,
    pending: &[u32],
) -> HashSet<u32> {
    let mut unfinished = HashSet::new();
    let mut parents: Vec<Option<usize>> = Vec::new();
    for (i, s) in subs.iter().enumerate() {
        let wanted = keys.get(&i).is_some_and(|k| pending.contains(k));
        if wanted
            && s.info.role == UiRole::Tab
            && s.info.selectable()
            && !parents.contains(&s.parent)
        {
            parents.push(s.parent);
        }
    }
    for parent in parents {
        // Ряд целиком: и прежняя вкладка, которую надо вернуть, лежит среди своих.
        let row: Vec<usize> = (0..subs.len())
            .filter(|&i| subs[i].info.role == UiRole::Tab && subs[i].parent == parent)
            .collect();
        let Some(original) = row
            .iter()
            .find(|&&i| subs[i].info.selected)
            .map(|&i| subs[i].el.clone())
        else {
            continue;
        };
        if w.halted() {
            return unfinished;
        }
        // Контейнер: родитель ряда вкладок, он же вмещает и страницы.
        let container = parent.and_then(|p| w.tree.parent(&subs[p].el));
        let before = w.tree.subtree(container.as_ref(), TAB_CAP);
        let mut base: HashMap<u64, u32> = HashMap::new();
        for s in &before {
            *base.entry(base_key(&s.info)).or_insert(0) += 1;
        }
        let group = TabGroup {
            original,
            container,
            base,
        };
        let mut switched = 0;
        for &i in &row {
            let info = &subs[i].info;
            let key = keys.get(&i).copied();
            let (Some(me), Some(key)) = (at[i], key) else {
                continue;
            };
            if info.selected || !pending.contains(&key) {
                continue;
            }
            // Пропуск по замыслу: раздел из-за него не считается недочитанным.
            if leaves(info) || in_system_menu(subs, i) {
                continue;
            }
            let go = info.enabled && info.selectable() && !danger_name(&info.name);
            if !go || switched >= TABS_PER_SECTION {
                // Вкладку не трогаем: раздел остаётся недочитанным, а не «изученным».
                unfinished.insert(key);
                continue;
            }
            switched += 1;
            w.enter(key);
            w.reveal_tab(&group, &subs[i].el, me);
            if w.stop.is_some() {
                unfinished.insert(key);
                return unfinished;
            }
        }
    }
    unfinished
}
