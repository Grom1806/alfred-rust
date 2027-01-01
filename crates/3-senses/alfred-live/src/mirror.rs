//! Зеркало дерева окна и перечитывание только изменённого.

use std::collections::{HashMap, HashSet};

use crate::{Drained, NodeKey};

/// Что известно об одном узле. Поля скромные: то, что нужно поиску и сравнению.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeData {
    /// Имя, как отдала программа.
    pub name: Box<str>,
    /// Вид элемента (число из UI Automation).
    pub role: u16,
    /// Рамка: левый, верхний, правый, нижний край.
    pub rect: [i32; 4],
    /// Включён ли элемент.
    pub enabled: bool,
    /// Процесс-владелец узла (0 — неизвестен).
    pub pid: u32,
}

/// Узел в итоге обновления: достаточно, чтобы отличить свой диалог от чужого.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeInfo {
    /// Адрес узла.
    pub key: NodeKey,
    /// Вид элемента (число из UI Automation).
    pub role: u16,
    /// Подпись.
    pub name: Box<str>,
    /// Узел из того же процесса, что корень окна.
    pub same_process: bool,
}

/// Узел в плоском списке обхода «в глубину»: родитель раньше потомков.
#[derive(Debug, Clone)]
pub struct FragNode {
    /// Адрес узла.
    pub key: NodeKey,
    /// Индекс родителя в этом же списке; у первого узла `None`.
    pub parent: Option<usize>,
    /// Данные узла.
    pub data: NodeData,
}

/// Прочитанный кусок дерева: первый узел и, если читали глубоко, всё под ним.
#[derive(Debug, Clone)]
pub struct Fragment {
    /// Родитель первого узла вне куска (нужен, чтобы приживить неизвестный узел).
    pub outer_parent: Option<NodeKey>,
    /// Узлы куска.
    pub nodes: Vec<FragNode>,
}

/// Почему узел прочитать не удалось.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    /// Окно закрыто.
    WindowGone,
    /// Защита (`tree_gate`) не разрешила читать это окно.
    Guarded,
    /// Программа не ответила.
    Failed,
    /// Читатель не знает такого узла (новый, событие о нём пришло раньше родителя): починка
    /// одна, прочитать окно целиком в этом же вызове.
    Unknown,
}

/// Читатель узлов. На Windows это рука UI Automation, и читает она через защиту дерева.
pub trait Reader {
    /// Адрес корня окна.
    fn root(&self) -> NodeKey;
    /// Прочитать узел: с потомками (`deep`) или один. `None` — узла больше нет.
    ///
    /// # Errors
    /// Окно закрыто, защита против чтения или программа не ответила.
    fn read(&mut self, node: NodeKey, deep: bool) -> Result<Option<Fragment>, ReadError>;
}

/// Итог одного обновления: что изменилось и сколько узлов для этого прочитано.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WindowDelta {
    /// Появились.
    pub added: Vec<NodeInfo>,
    /// Исчезли.
    pub removed: Vec<NodeInfo>,
    /// Остались, но данные другие.
    pub changed: Vec<NodeKey>,
    /// Сколько узлов прочитано у программы (цена обновления).
    pub nodes_read: usize,
    /// Окно прочитано целиком, а не по частям.
    pub full: bool,
    /// Сколько миллисекунд окно не менялось до этого обновления (0 — менялось сейчас).
    pub quiet_ms: u64,
}

impl WindowDelta {
    /// Ничего не изменилось.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty()
    }
}

struct Entry {
    parent: Option<NodeKey>,
    /// Дети; порядок после приживления неизвестного узла не гарантируется.
    children: Vec<NodeKey>,
    data: NodeData,
}

/// Зеркало одного окна.
#[derive(Default)]
pub struct Mirror {
    nodes: HashMap<NodeKey, Entry>,
    /// Прошлое обновление сорвалось: зеркалу не доверяем до полного чтения.
    broken: bool,
    /// Когда зеркало менялось в последний раз.
    last_change: Option<std::time::Instant>,
    /// Процесс корня окна.
    root_pid: u32,
    /// Применённое, но не отданное из-за срыва чтения: уходит со следующим успешным обновлением.
    carry: WindowDelta,
}

impl Mirror {
    /// Пустое зеркало: первое обновление прочитает окно целиком.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Сколько узлов в зеркале.
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Пусто ли зеркало.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Данные узла.
    #[must_use]
    pub fn get(&self, key: NodeKey) -> Option<&NodeData> {
        self.nodes.get(&key).map(|e| &e.data)
    }

    /// Обновить зеркало по забранным переменам.
    ///
    /// # Errors
    /// Ошибка чтения; зеркало помечается недостоверным, следующий вызов читает окно целиком.
    pub fn refresh(
        &mut self,
        drained: Drained,
        reader: &mut dyn Reader,
    ) -> Result<WindowDelta, ReadError> {
        let before = self.last_change;
        let mut delta = std::mem::take(&mut self.carry);
        let mut result = match self.refresh_inner(drained, reader, &mut delta) {
            Ok(()) => Ok(delta),
            Err(e) => {
                self.carry = delta;
                Err(e)
            }
        };
        self.broken = result.is_err();
        if let Err(ReadError::WindowGone) = result {
            self.nodes.clear();
            self.carry = WindowDelta::default();
        }
        if let Ok(d) = result.as_mut() {
            // Ключ в итоге один раз: жив в зеркале — «появился» (переезд виден так же), нет — «исчез».
            d.added.retain(|n| self.nodes.contains_key(&n.key));
            d.removed.retain(|n| !self.nodes.contains_key(&n.key));
            if d.is_empty() && !d.full {
                d.quiet_ms = before.map_or(0, |t| {
                    u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX)
                });
            } else {
                self.last_change = Some(std::time::Instant::now());
            }
        }
        result
    }

    fn refresh_inner(
        &mut self,
        drained: Drained,
        reader: &mut dyn Reader,
        delta: &mut WindowDelta,
    ) -> Result<(), ReadError> {
        let mut pending = match drained {
            Drained::Nodes(p) if !self.nodes.is_empty() && !self.broken => p,
            Drained::Empty if !self.nodes.is_empty() && !self.broken => return Ok(()),
            _ => return self.read_full(reader, delta),
        };
        // Сначала известные узлы с перечитыванием детей: они же прочтут и своих новых детей.
        pending.sort_by_key(|p| (!self.nodes.contains_key(&p.node), !p.children));
        // Минимальное покрытие: узел под перечитываемым предком отдельно не читаем.
        let deep: HashSet<NodeKey> = pending
            .iter()
            .filter(|p| p.children)
            .map(|p| p.node)
            .collect();
        for p in pending {
            if !self.nodes.contains_key(&p.node) {
                match self.graft(p.node, reader, delta) {
                    Ok(true) => {}
                    // Родителя неизвестного узла нет: чинить по частям нечем, читаем окно целиком.
                    Ok(false) | Err(ReadError::Unknown) => return self.read_full(reader, delta),
                    Err(e) => return Err(e),
                }
                continue;
            }
            if self.covered(p.node, &deep) {
                continue;
            }
            match self.reread(p.node, p.children, reader, delta) {
                Err(ReadError::Unknown) => return self.read_full(reader, delta),
                other => other?,
            }
        }
        Ok(())
    }

    /// Предок (не сам узел) уже перечитывается целиком.
    fn covered(&self, node: NodeKey, deep: &HashSet<NodeKey>) -> bool {
        let mut at = self.nodes.get(&node).and_then(|e| e.parent);
        let mut steps = 0_usize;
        while let Some(p) = at {
            steps += 1;
            if deep.contains(&p) {
                return true;
            }
            if steps > self.nodes.len() {
                return false; // цепочка родителей зациклена: считаем непокрытым
            }
            at = self.nodes.get(&p).and_then(|e| e.parent);
        }
        false
    }

    fn read_full(
        &mut self,
        reader: &mut dyn Reader,
        delta: &mut WindowDelta,
    ) -> Result<(), ReadError> {
        delta.full = true;
        let root = reader.root();
        let Some(frag) = reader.read(root, true)? else {
            return Err(ReadError::WindowGone);
        };
        let frag = sanitized(frag);
        delta.nodes_read += frag.nodes.len();
        self.root_pid = frag.nodes.first().map_or(0, |n| n.data.pid);
        if self.nodes.contains_key(&root) {
            self.replace(root, &frag, true, delta);
        } else {
            self.nodes.clear();
            self.insert_fragment(&frag, delta);
        }
        Ok(())
    }

    /// Неизвестный узел: читаем его и приживляем к известному родителю. `false` — родителя нет.
    fn graft(
        &mut self,
        node: NodeKey,
        reader: &mut dyn Reader,
        delta: &mut WindowDelta,
    ) -> Result<bool, ReadError> {
        let Some(frag) = reader.read(node, true)? else {
            return Ok(true); // уже исчез: нечего приживлять
        };
        let frag = sanitized(frag);
        delta.nodes_read += frag.nodes.len();
        let Some(parent) = frag.outer_parent.filter(|p| self.nodes.contains_key(p)) else {
            return Ok(false);
        };
        let first = frag.nodes.first().map(|n| n.key);
        self.insert_fragment(&frag, delta);
        if let Some(first) = first
            && let Some(pe) = self.nodes.get_mut(&parent)
            && !pe.children.contains(&first)
        {
            pe.children.push(first);
        }
        Ok(true)
    }

    fn reread(
        &mut self,
        node: NodeKey,
        deep: bool,
        reader: &mut dyn Reader,
        delta: &mut WindowDelta,
    ) -> Result<(), ReadError> {
        match reader.read(node, deep)? {
            None if node == reader.root() => return Err(ReadError::WindowGone),
            None => self.remove_subtree(node, delta),
            Some(frag) => {
                let frag = sanitized(frag);
                delta.nodes_read += frag.nodes.len();
                self.replace(node, &frag, deep, delta);
            }
        }
        Ok(())
    }

    fn info(&self, key: NodeKey, d: &NodeData) -> NodeInfo {
        NodeInfo {
            key,
            role: d.role,
            name: d.name.clone(),
            same_process: d.pid == self.root_pid,
        }
    }

    fn remove_subtree(&mut self, node: NodeKey, delta: &mut WindowDelta) {
        let parent = self.nodes.get(&node).and_then(|e| e.parent);
        for k in self.subtree_keys(node) {
            if let Some(e) = self.nodes.remove(&k) {
                delta.removed.push(self.info(k, &e.data));
            }
        }
        if let Some(pe) = parent.and_then(|p| self.nodes.get_mut(&p)) {
            pe.children.retain(|c| *c != node);
        }
    }

    fn subtree_keys(&self, node: NodeKey) -> Vec<NodeKey> {
        let mut out = vec![node];
        let mut seen: HashSet<NodeKey> = out.iter().copied().collect();
        let mut i = 0;
        while let Some(&k) = out.get(i) {
            if let Some(e) = self.nodes.get(&k) {
                for c in &e.children {
                    if seen.insert(*c) {
                        out.push(*c);
                    }
                }
            }
            i += 1;
        }
        out
    }

    /// Заменить узел `node` (и, если кусок глубокий, всё под ним) прочитанным.
    fn replace(&mut self, node: NodeKey, frag: &Fragment, deep: bool, delta: &mut WindowDelta) {
        let shallow = !deep;
        let old_children = self.nodes.get(&node).map(|e| e.children.clone());
        let new: HashSet<NodeKey> = frag.nodes.iter().map(|n| n.key).collect();
        let mut old: HashSet<NodeKey> = HashSet::new();
        if !shallow {
            old.extend(self.subtree_keys(node));
            // Узел, переехавший сюда из другого места, тянет за собой прежних потомков.
            for n in &frag.nodes {
                if self.nodes.contains_key(&n.key) && !old.contains(&n.key) {
                    old.extend(self.subtree_keys(n.key));
                }
            }
        }
        for k in &old {
            if !new.contains(k)
                && let Some(e) = self.nodes.remove(k)
            {
                delta.removed.push(self.info(*k, &e.data));
            }
        }
        for n in &frag.nodes {
            match self.nodes.get_mut(&n.key) {
                Some(e) if e.data == n.data => {}
                Some(e) => {
                    e.data = n.data.clone();
                    delta.changed.push(n.key);
                }
                None => delta.added.push(self.info(n.key, &n.data)),
            }
        }
        let outer = self.nodes.get(&node).and_then(|e| e.parent);
        let keep_children = shallow;
        self.insert_fragment_quiet(frag, outer);
        if keep_children && let (Some(kids), Some(e)) = (old_children, self.nodes.get_mut(&node)) {
            e.children = kids;
        }
    }

    fn insert_fragment(&mut self, frag: &Fragment, delta: &mut WindowDelta) {
        for n in &frag.nodes {
            if !self.nodes.contains_key(&n.key) {
                delta.added.push(self.info(n.key, &n.data));
            }
        }
        let outer = frag.outer_parent;
        self.insert_fragment_quiet(frag, outer);
    }

    fn insert_fragment_quiet(&mut self, frag: &Fragment, outer: Option<NodeKey>) {
        // Дети перечисляются заново; порядок обхода сохраняет порядок детей.
        for n in &frag.nodes {
            let parent = n
                .parent
                .and_then(|i| frag.nodes.get(i))
                .map(|p| p.key)
                .or(outer);
            let moved_from = self
                .nodes
                .get(&n.key)
                .and_then(|e| e.parent)
                .filter(|old| Some(*old) != parent);
            if let Some(op) = moved_from.and_then(|o| self.nodes.get_mut(&o)) {
                op.children.retain(|c| *c != n.key);
            }
            self.nodes.insert(
                n.key,
                Entry {
                    parent,
                    children: Vec::new(),
                    data: n.data.clone(),
                },
            );
        }
        for n in &frag.nodes {
            if let Some(p) = n.parent.and_then(|i| frag.nodes.get(i)).map(|p| p.key)
                && let Some(pe) = self.nodes.get_mut(&p)
            {
                pe.children.push(n.key);
            }
        }
    }
}

/// Убрать из куска повторные ключи (программа отдала один `RuntimeId` двум узлам):
/// иначе узел становится своим потомком. Потомки повтора переходят к первому узлу с этим ключом.
fn sanitized(frag: Fragment) -> Fragment {
    let mut first: HashMap<NodeKey, usize> = HashMap::new();
    let mut map: Vec<Option<usize>> = Vec::with_capacity(frag.nodes.len());
    let mut kept: Vec<FragNode> = Vec::with_capacity(frag.nodes.len());
    for n in &frag.nodes {
        if let Some(&at) = first.get(&n.key) {
            map.push(Some(at));
            continue;
        }
        first.insert(n.key, kept.len());
        map.push(Some(kept.len()));
        let mut n = n.clone();
        n.parent = n.parent.and_then(|p| map.get(p).copied().flatten());
        kept.push(n);
    }
    if kept.len() == frag.nodes.len() {
        return frag;
    }
    Fragment {
        outer_parent: frag.outer_parent,
        nodes: kept,
    }
}

#[cfg(test)]
mod tests;
