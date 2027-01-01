//! Поддельная программа для проб и тестов: дерево в памяти, которое можно менять,
//! и читатель, считающий прочитанные узлы. Так видно цену обновления без Windows.

use std::collections::HashMap;

use crate::FragNode;
use crate::{Fragment, NodeData, NodeKey, ReadError, Reader};

/// Дерево «программы».
#[derive(Default, Clone)]
pub struct SimApp {
    /// Узлы по адресу: данные, родитель, дети по порядку.
    nodes: HashMap<NodeKey, (NodeData, Option<NodeKey>, Vec<NodeKey>)>,
    root: NodeKey,
    next: u64,
}

impl SimApp {
    /// Дерево ширины `width` и глубины `depth`: всего порядка `width^depth` узлов.
    #[must_use]
    pub fn tree(width: usize, depth: usize) -> Self {
        let mut app = Self::default();
        app.root = app.add(None, "окно");
        let mut level = vec![app.root];
        for d in 0..depth {
            let mut nxt = Vec::new();
            for p in &level {
                for i in 0..width {
                    nxt.push(app.add(Some(*p), &format!("узел {d}.{i}")));
                }
            }
            level = nxt;
        }
        app
    }

    /// Все адреса узлов.
    #[must_use]
    pub fn keys(&self) -> Vec<NodeKey> {
        let mut k: Vec<_> = self.nodes.keys().copied().collect();
        k.sort();
        k
    }

    /// Сколько узлов.
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Пусто ли.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Корень.
    #[must_use]
    pub fn root(&self) -> NodeKey {
        self.root
    }

    /// Дети узла.
    #[must_use]
    pub fn children(&self, k: NodeKey) -> Vec<NodeKey> {
        self.nodes.get(&k).map_or_default(|n| n.2.clone())
    }

    /// Добавить узел под родителя.
    pub fn add(&mut self, parent: Option<NodeKey>, name: &str) -> NodeKey {
        self.next += 1;
        let key = NodeKey(self.next);
        let data = NodeData {
            name: name.into(),
            role: 50000,
            rect: [0, 0, 10, 10],
            enabled: true,
            pid: 100,
        };
        self.nodes.insert(key, (data, parent, Vec::new()));
        if let Some(p) = parent.and_then(|p| self.nodes.get_mut(&p)) {
            p.2.push(key);
        }
        key
    }

    /// Сменить имя узла.
    pub fn rename(&mut self, k: NodeKey, name: &str) {
        if let Some(n) = self.nodes.get_mut(&k) {
            n.0.name = name.into();
        }
    }

    /// Переселить узел (со всем, что под ним) к другому родителю.
    pub fn reparent(&mut self, k: NodeKey, to: NodeKey) {
        let old = self.nodes.get(&k).and_then(|n| n.1);
        if let Some(pn) = old.and_then(|o| self.nodes.get_mut(&o)) {
            pn.2.retain(|c| *c != k);
        }
        if let Some(n) = self.nodes.get_mut(&k) {
            n.1 = Some(to);
        }
        if let Some(t) = self.nodes.get_mut(&to) {
            t.2.push(k);
        }
    }

    /// Удалить узел с потомками.
    pub fn remove(&mut self, k: NodeKey) {
        let kids = self.children(k);
        for c in kids {
            self.remove(c);
        }
        if let Some((_, Some(p), _)) = self.nodes.get(&k).cloned()
            && let Some(pn) = self.nodes.get_mut(&p)
        {
            pn.2.retain(|c| *c != k);
        }
        self.nodes.remove(&k);
    }

    fn walk(&self, k: NodeKey, parent: Option<usize>, deep: bool, out: &mut Vec<FragNode>) {
        let Some((data, _, kids)) = self.nodes.get(&k) else {
            return;
        };
        let at = out.len();
        out.push(FragNode {
            key: k,
            parent,
            data: data.clone(),
        });
        if deep {
            for c in kids {
                self.walk(*c, Some(at), true, out);
            }
        }
    }
}

/// Читатель поддельной программы со счётчиком прочитанных узлов.
pub struct SimReader<'a> {
    /// Программа.
    pub app: &'a SimApp,
    /// Сколько узлов отдано за всё время.
    pub served: usize,
}

impl<'a> SimReader<'a> {
    /// Читатель над программой.
    #[must_use]
    pub fn new(app: &'a SimApp) -> Self {
        Self { app, served: 0 }
    }
}

impl Reader for SimReader<'_> {
    fn root(&self) -> NodeKey {
        self.app.root
    }

    fn read(&mut self, node: NodeKey, deep: bool) -> Result<Option<Fragment>, ReadError> {
        let Some((_, parent, _)) = self.app.nodes.get(&node) else {
            return Ok(None);
        };
        let mut nodes = Vec::new();
        self.app.walk(node, None, deep, &mut nodes);
        self.served += nodes.len();
        Ok(Some(Fragment {
            outer_parent: *parent,
            nodes,
        }))
    }
}
