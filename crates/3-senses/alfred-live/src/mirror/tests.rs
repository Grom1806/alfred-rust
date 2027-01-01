//! Тесты живого зеркала.

use super::*;
use crate::sim::{SimApp, SimReader};
use crate::{ChangeFeed, ChangeKind};

fn same(m: &Mirror, app: &SimApp) -> bool {
    m.len() == app.len()
        && app.keys().iter().all(|k| {
            let mut r = SimReader::new(app);
            let fresh = r.read(*k, false).ok().flatten();
            fresh.is_some_and(|f| m.get(*k) == f.nodes.first().map(|n| &n.data))
        })
}

fn drain(feed: &ChangeFeed) -> Drained {
    feed.drain(1)
}

/// Главное свойство: после любых перемен зеркало равно свежему полному чтению,
/// а читалось не больше, чем окно целиком.
#[test]
fn mirror_equals_fresh_read_after_random_changes() {
    let mut app = SimApp::tree(6, 3); // 1 + 6 + 36 + 216 узлов
    let feed = ChangeFeed::new(64);
    feed.watch(1);
    let mut m = Mirror::new();
    let first = m.refresh(drain(&feed), &mut SimReader::new(&app)).unwrap();
    assert!(first.full);
    assert!(same(&m, &app));
    let mut seed = 12345_u64;
    for round in 0..200 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let keys = app.keys();
        let pick = keys[(seed >> 33) as usize % keys.len()];
        match round % 4 {
            0 => {
                app.rename(pick, &format!("новое {round}"));
                feed.push(1, pick, ChangeKind::Property);
            }
            1 => {
                let k = app.add(Some(pick), "добавлен");
                let _ = k;
                feed.push(1, pick, ChangeKind::Children);
            }
            3 if pick != app.root() => {
                let to = keys[(seed >> 13) as usize % keys.len()];
                let mut under = vec![pick];
                let mut i = 0;
                while i < under.len() {
                    under.extend(app.children(under[i]));
                    i += 1;
                }
                if !under.contains(&to) {
                    let from = keys
                        .iter()
                        .copied()
                        .find(|p| app.children(*p).contains(&pick));
                    app.reparent(pick, to);
                    feed.push(1, to, ChangeKind::Children);
                    if let Some(f) = from {
                        feed.push(1, f, ChangeKind::Children);
                    }
                }
            }
            _ if pick != app.root() => {
                let parent = app
                    .keys()
                    .into_iter()
                    .find(|p| app.children(*p).contains(&pick));
                app.remove(pick);
                if let Some(p) = parent {
                    feed.push(1, p, ChangeKind::Children);
                }
            }
            _ => {}
        }
        let mut r = SimReader::new(&app);
        let d = m.refresh(drain(&feed), &mut r).unwrap();
        assert!(same(&m, &app), "круг {round} {pick:?} {d:?}");
        assert!(r.served <= app.len(), "читали больше окна");
        assert!(!d.full);
    }
}

#[test]
fn unknown_node_is_grafted_and_flood_reads_whole_window() {
    let mut app = SimApp::tree(3, 2);
    let feed = ChangeFeed::new(2);
    feed.watch(1);
    let mut m = Mirror::new();
    m.refresh(drain(&feed), &mut SimReader::new(&app)).unwrap();
    let parent = app.children(app.root())[0];
    let new = app.add(Some(parent), "пришлый"); // событие только о нём самом
    feed.push(1, new, ChangeKind::Property);
    let d = m.refresh(drain(&feed), &mut SimReader::new(&app)).unwrap();
    assert_eq!(d.added.iter().map(|n| n.key).collect::<Vec<_>>(), vec![new]);
    assert!(d.added[0].same_process);
    assert!(same(&m, &app));
    for k in app.keys() {
        feed.push(1, k, ChangeKind::Property);
    }
    let d = m.refresh(drain(&feed), &mut SimReader::new(&app)).unwrap();
    assert!(d.full);
    assert!(same(&m, &app));
}

#[test]
fn failed_read_forces_full_read_next_time() {
    struct Bad;
    impl Reader for Bad {
        fn root(&self) -> NodeKey {
            NodeKey(1)
        }
        fn read(&mut self, _: NodeKey, _: bool) -> Result<Option<Fragment>, ReadError> {
            Err(ReadError::Guarded)
        }
    }
    let app = SimApp::tree(2, 2);
    let mut m = Mirror::new();
    m.refresh(Drained::Empty, &mut SimReader::new(&app))
        .unwrap();
    let n = app.children(app.root())[0];
    let err = m.refresh(
        Drained::Nodes(vec![crate::Pending {
            node: n,
            children: true,
        }]),
        &mut Bad,
    );
    assert_eq!(err.unwrap_err(), ReadError::Guarded);
    let d = m
        .refresh(Drained::Empty, &mut SimReader::new(&app))
        .unwrap();
    assert!(d.full);
}

fn nodes(list: &[(NodeKey, NodeKey)]) -> Drained {
    Drained::Nodes(
        list.iter()
            .map(|(n, _)| crate::Pending {
                node: *n,
                children: true,
            })
            .collect(),
    )
}

/// Узел переехал от A к B, а B перечитан раньше A: живой узел не должен пропасть.
#[test]
fn moved_node_survives_any_order() {
    for swap in [false, true] {
        let mut app = SimApp::tree(3, 2);
        let mut m = Mirror::new();
        m.refresh(Drained::Empty, &mut SimReader::new(&app))
            .unwrap();
        let kids = app.children(app.root());
        let (a, b) = (kids[0], kids[1]);
        let moved = app.children(a)[0];
        app.reparent(moved, b);
        let list = if swap {
            [(a, a), (b, b)]
        } else {
            [(b, b), (a, a)]
        };
        m.refresh(nodes(&list), &mut SimReader::new(&app)).unwrap();
        assert!(same(&m, &app), "swap={swap}");
    }
}

/// Срыв посреди обновления не теряет уже применённое.
#[test]
fn failure_midway_keeps_applied_delta() {
    struct Flaky<'a> {
        inner: SimReader<'a>,
        fail_after: usize,
    }
    impl Reader for Flaky<'_> {
        fn root(&self) -> NodeKey {
            self.inner.root()
        }
        fn read(&mut self, n: NodeKey, d: bool) -> Result<Option<Fragment>, ReadError> {
            if self.fail_after == 0 {
                return Err(ReadError::Failed);
            }
            self.fail_after -= 1;
            self.inner.read(n, d)
        }
    }
    let mut app = SimApp::tree(3, 2);
    let mut m = Mirror::new();
    m.refresh(Drained::Empty, &mut SimReader::new(&app))
        .unwrap();
    let kids = app.children(app.root());
    let dialog = app.add(Some(kids[0]), "диалог");
    let mut r = Flaky {
        inner: SimReader::new(&app),
        fail_after: 1,
    };
    assert!(
        m.refresh(nodes(&[(kids[0], kids[0]), (kids[1], kids[1])]), &mut r)
            .is_err()
    );
    let d = m
        .refresh(Drained::Empty, &mut SimReader::new(&app))
        .unwrap();
    assert!(d.added.iter().any(|n| n.key == dialog), "диалог потерян");
    assert!(same(&m, &app));
}

/// Два узла с одним ключом не делают узел своим потомком.
#[test]
fn duplicate_runtime_id_does_not_loop() {
    struct Dup;
    impl Reader for Dup {
        fn root(&self) -> NodeKey {
            NodeKey(1)
        }
        fn read(&mut self, _: NodeKey, _: bool) -> Result<Option<Fragment>, ReadError> {
            let d = || NodeData {
                name: "x".into(),
                role: 1,
                rect: [0; 4],
                enabled: true,
                pid: 1,
            };
            Ok(Some(Fragment {
                outer_parent: None,
                nodes: vec![
                    FragNode {
                        key: NodeKey(1),
                        parent: None,
                        data: d(),
                    },
                    FragNode {
                        key: NodeKey(1),
                        parent: Some(0),
                        data: d(),
                    },
                    FragNode {
                        key: NodeKey(2),
                        parent: Some(1),
                        data: d(),
                    },
                ],
            }))
        }
    }
    let mut m = Mirror::new();
    m.refresh(Drained::Empty, &mut Dup).unwrap();
    assert_eq!(m.len(), 2);
    let d = m
        .refresh(nodes(&[(NodeKey(1), NodeKey(1))]), &mut Dup)
        .unwrap();
    assert!(d.is_empty());
}

#[test]
fn closed_window_is_an_error_not_a_mass_removal() {
    let mut app = SimApp::tree(2, 1);
    let mut m = Mirror::new();
    m.refresh(Drained::Empty, &mut SimReader::new(&app))
        .unwrap();
    let root = app.root();
    app.remove(root);
    let r = m.refresh(nodes(&[(root, root)]), &mut SimReader::new(&app));
    assert_eq!(r.unwrap_err(), ReadError::WindowGone);
}

/// Читатель не знает новый узел: обновление не падает, а читает окно целиком в том же вызове.
#[test]
fn unknown_node_to_reader_means_full_read_not_error() {
    struct Blind<'a>(SimReader<'a>, NodeKey);
    impl Reader for Blind<'_> {
        fn root(&self) -> NodeKey {
            self.0.root()
        }
        fn read(&mut self, n: NodeKey, d: bool) -> Result<Option<Fragment>, ReadError> {
            if n == self.1 {
                return Err(ReadError::Unknown);
            }
            self.0.read(n, d)
        }
    }
    let mut app = SimApp::tree(3, 2);
    let mut m = Mirror::new();
    m.refresh(Drained::Empty, &mut SimReader::new(&app))
        .unwrap();
    let host = app.children(app.root())[0];
    let new = app.add(Some(host), "диалог");
    let mut r = Blind(SimReader::new(&app), new);
    let d = m.refresh(nodes(&[(new, new)]), &mut r).unwrap();
    assert!(d.full);
    assert!(d.added.iter().any(|n| n.key == new));
    assert!(same(&m, &app));
}
