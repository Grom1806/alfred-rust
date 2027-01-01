//! Очередь перемен: события пишут сюда, зеркало забирает. Память ограничена.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use crate::NodeKey;

/// Вид перемены узла. Хранится маской: повтор того же узла сливается в одну запись.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    /// У узла изменились дети (добавлены, удалены, переставлены): читать его поддерево.
    Children,
    /// Изменилось свойство самого узла (имя, значение, выбор): читать только его.
    Property,
}

impl ChangeKind {
    const fn bit(self) -> u8 {
        match self {
            Self::Children => 1,
            Self::Property => 2,
        }
    }
}

/// Слитая запись об одном узле.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pending {
    /// Узел, у которого что-то изменилось.
    pub node: NodeKey,
    /// Менялись ли дети (тогда нужно поддерево, а не один узел).
    pub children: bool,
}

/// Что забрали у очереди.
#[derive(Debug, PartialEq, Eq)]
pub enum Drained {
    /// Перемен не было.
    Empty,
    /// Узлы, которые надо перечитать.
    Nodes(Vec<Pending>),
    /// Перемен слишком много или очередь переполнилась: доверять нечему, читать окно целиком.
    Overflow,
}

#[derive(Default)]
struct Slot {
    marks: HashMap<NodeKey, u8>,
    overflow: bool,
}

/// Очередь перемен по окнам. События чужих окон, которые не заказаны, отбрасываются.
pub struct ChangeFeed {
    cap: usize,
    slots: Mutex<HashMap<u64, Slot>>,
}

impl ChangeFeed {
    /// Очередь, в которой на окно помещается не больше `cap` разных узлов.
    #[must_use]
    pub fn new(cap: usize) -> Self {
        Self {
            cap,
            slots: Mutex::new(HashMap::new()),
        }
    }

    /// Начать слушать окно. До этого его события пропадают: покой не платит за чужие окна.
    pub fn watch(&self, window: u64) {
        // Новый слот начинается с «читать целиком»: пока не слушали, перемены могли пройти мимо.
        self.lock().entry(window).or_insert_with(|| Slot {
            marks: HashMap::new(),
            overflow: true,
        });
    }

    /// Перестать слушать окно и забыть накопленное.
    pub fn unwatch(&self, window: u64) {
        self.lock().remove(&window);
    }

    /// Запись из обработчика события: одна блокировка, одно обращение к карте, без выделений
    /// при повторе. Сверх предела запись не растёт: ставится метка «читать окно целиком».
    pub fn push(&self, window: u64, node: NodeKey, kind: ChangeKind) {
        let mut slots = self.lock();
        let Some(slot) = slots.get_mut(&window) else {
            return;
        };
        if slot.overflow {
            return;
        }
        if let Some(mask) = slot.marks.get_mut(&node) {
            *mask |= kind.bit();
        } else if slot.marks.len() >= self.cap {
            slot.overflow = true;
            slot.marks = HashMap::new();
        } else {
            slot.marks.insert(node, kind.bit());
        }
    }

    /// Очередь окна уже переполнена или окно не заказано: новые события ничего не изменят.
    #[must_use]
    pub fn saturated(&self, window: u64) -> bool {
        self.lock().get(&window).is_none_or(|s| s.overflow)
    }

    /// Забрать накопленное по окну и очистить.
    pub fn drain(&self, window: u64) -> Drained {
        let mut slots = self.lock();
        let Some(slot) = slots.get_mut(&window) else {
            // Окно не слушали: «перемен нет» никто не докажет.
            return Drained::Overflow;
        };
        if slot.overflow {
            slot.overflow = false;
            return Drained::Overflow;
        }
        if slot.marks.is_empty() {
            return Drained::Empty;
        }
        let out = slot
            .marks
            .drain()
            .map(|(node, mask)| Pending {
                node,
                children: mask & ChangeKind::Children.bit() != 0,
            })
            .collect();
        Drained::Nodes(out)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Slot>> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::{ChangeFeed, ChangeKind, Drained};
    use crate::NodeKey;

    #[test]
    fn repeats_merge_and_unwatched_windows_are_ignored() {
        let f = ChangeFeed::new(4);
        f.push(1, NodeKey(1), ChangeKind::Property); // окно не заказано
        assert_eq!(f.drain(1), Drained::Overflow);
        f.watch(1);
        assert_eq!(f.drain(1), Drained::Overflow); // новый слот: читать целиком
        for _ in 0..1000 {
            f.push(1, NodeKey(5), ChangeKind::Property);
        }
        f.push(1, NodeKey(5), ChangeKind::Children);
        let Drained::Nodes(n) = f.drain(1) else {
            panic!("ждали узлы");
        };
        assert_eq!(n.len(), 1);
        assert!(n[0].children);
    }

    #[test]
    fn flood_becomes_overflow_once() {
        let f = ChangeFeed::new(3);
        f.watch(1);
        let _ = f.drain(1);
        for i in 0..10 {
            f.push(1, NodeKey(i), ChangeKind::Property);
        }
        assert_eq!(f.drain(1), Drained::Overflow);
        assert_eq!(f.drain(1), Drained::Empty);
    }
}
