//! Проверки файла `tree_gate.rs`.

use std::cell::Cell;

use super::*;

struct Fake {
    dialog: Cell<bool>,
    /// Второй документ того же вида.
    second: Cell<bool>,
    memory: Cell<u64>,
    answers: Cell<bool>,
    /// Окно, чтение которого раздувает программу.
    heavy: Cell<u64>,
    /// Узел, на котором растёт память.
    bad: Cell<usize>,
}

impl Env for Fake {
    fn program(&self, _: u32) -> (Box<str>, Box<str>) {
        ("paint.exe".into(), "1".into())
    }
    fn windows(&self, _: u32) -> Vec<Window> {
        let window = |handle, owned, class: &str| Window {
            handle,
            owned,
            class: class.into(),
            children: 0,
        };
        let mut all = vec![window(1, false, "main")];
        if self.dialog.get() {
            all.push(window(2, true, "dialog"));
        }
        if self.second.get() {
            all.push(window(3, false, "main"));
        }
        all
    }
    fn memory(&self, _: u32) -> Option<u64> {
        Some(self.memory.get())
    }
    fn responds(&self, _: u64) -> bool {
        self.answers.get()
    }
}

/// Корень и 120 узлов; узел `fake.bad` (0 — корень) раздувает программу на `cost` байт.
struct Tree<'a> {
    fake: &'a Fake,
    at: usize,
    cost: u64,
    skips: Skips,
}

fn node(at: usize) -> Node {
    (i32::try_from(at).unwrap_or(0), "n".into())
}

impl Steps for Tree<'_> {
    fn step(&mut self) -> Option<Expanded> {
        let at = self.at;
        self.at += 1;
        if at > 120 {
            return None;
        }
        let node = (at > 0).then(|| node(at));
        let skipped = node.as_ref().is_some_and(|n| self.skips.contains(n));
        if at == self.fake.bad.get() && !skipped {
            self.fake.memory.set(self.fake.memory.get() + self.cost);
        }
        let children = Ok(usize::from(!skipped));
        Some(Expanded { node, children })
    }
}

fn fake() -> Fake {
    Fake {
        dialog: Cell::new(false),
        second: Cell::new(false),
        memory: Cell::new(0),
        answers: Cell::new(true),
        heavy: Cell::new(2),
        bad: Cell::new(0),
    }
}

/// Чтение с обходчиком заданной цены; `true`, если дошло до самого чтения.
fn read(gate: &Gate, fake: &Fake, cost: u64, ok: bool) -> (Result<(), Refusal>, bool, usize) {
    let (ran, walks) = (Cell::new(false), Cell::new(0));
    let got = gate.read(
        fake,
        7,
        1,
        true,
        |handle, skips| {
            walks.set(walks.get() + 1);
            Some(Tree {
                fake,
                at: 0,
                cost: if handle == fake.heavy.get() { cost } else { 0 },
                skips: skips.clone(),
            })
        },
        |_| {
            ran.set(true);
            if ok { Ok(()) } else { Err(()) }
        },
    );
    (got.map(|_| ()), ran.get(), walks.get())
}

#[test]
fn a_window_that_swells_the_program_is_never_read_again_even_after_restart() {
    let file = std::env::temp_dir().join(format!("tree-gate-{}.tsv", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let gate = Gate::new(Some(file.clone()));
    let fake = fake();
    // Обычное окно читается сразу, без обхода.
    assert_eq!(read(&gate, &fake, 0, true), (Ok(()), true, 0));
    fake.dialog.set(true);
    let (got, ran, walks) = read(&gate, &fake, 200 * 1024 * 1024, true);
    assert_eq!((got, ran, walks), (Err(Refusal::Marked), false, 1));
    assert_eq!(
        read(&gate, &fake, 0, true),
        (Err(Refusal::Marked), false, 0)
    );
    // Перезапуск Альфреда пометку не теряет.
    let again = Gate::new(Some(file.clone()));
    assert!(!read(&again, &fake, 0, true).1);
    // Без этого окна программа читается как прежде.
    fake.dialog.set(false);
    assert_eq!(read(&again, &fake, 0, true), (Ok(()), true, 0));
    let _ = std::fs::remove_file(&file);
    // Раздувает не новое окно, а чтение главного рядом с ним: тоже пометка.
    let (gate, fake) = (Gate::new(None), self::fake());
    fake.dialog.set(true);
    fake.heavy.set(1);
    let got = read(&gate, &fake, 200 * 1024 * 1024, true);
    assert_eq!(got, (Err(Refusal::Marked), false, 2));
}

#[test]
fn a_calm_dialog_is_walked_once_and_a_silent_program_gets_no_new_requests() {
    let gate = Gate::new(None);
    let fake = fake();
    fake.dialog.set(true);
    assert_eq!(read(&gate, &fake, 0, true), (Ok(()), true, 2));
    assert_eq!(read(&gate, &fake, 0, true), (Ok(()), true, 0));
    // Чтение кончилось ошибкой, окно молчит.
    fake.answers.set(false);
    assert_eq!(read(&gate, &fake, 0, false), (Ok(()), true, 0));
    assert_eq!(
        read(&gate, &fake, 0, true),
        (Err(Refusal::Silent), false, 0)
    );
    fake.answers.set(true);
    assert_eq!(read(&gate, &fake, 0, true), (Ok(()), true, 0));
    // Второй документ того же вида читается сразу, без обхода.
    fake.second.set(true);
    assert_eq!(read(&gate, &fake, 0, true), (Ok(()), true, 0));
}

#[test]
fn one_late_answer_is_forgiven_and_the_second_is_not() {
    let (gate, fake) = (Gate::new(None), fake());
    assert_eq!(read(&gate, &fake, 0, true), (Ok(()), true, 0));
    fake.dialog.set(true);
    for _ in 0..2 {
        // Программа снова отвечает: ожидание снято.
        assert_eq!(gate.check(&fake, 7), Ok(()));
        fake.answers.set(false);
        let late = (Err(Refusal::Silent), false, 1);
        assert_eq!(read(&gate, &fake, 0, true), late);
        fake.answers.set(true);
    }
    let refused = (Err(Refusal::Marked), false, 0);
    assert_eq!(read(&gate, &fake, 0, true), refused);
    // Диалог закрыли: запрет снят сам.
    fake.dialog.set(false);
    assert_eq!(read(&gate, &fake, 0, true), (Ok(()), true, 0));
    // После одного промаха окно обходится снова и читается.
    let gate = Gate::new(None);
    assert_eq!(read(&gate, &fake, 0, true), (Ok(()), true, 0));
    fake.dialog.set(true);
    fake.answers.set(false);
    assert_eq!(read(&gate, &fake, 0, true).0, Err(Refusal::Silent));
    fake.answers.set(true);
    assert_eq!(read(&gate, &fake, 0, true), (Ok(()), true, 2));
}

#[test]
fn a_harmful_node_is_skipped_and_the_rest_is_read() {
    let file = std::env::temp_dir().join(format!("tree-skip-{}.tsv", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let (gate, fake) = (Gate::new(Some(file.clone())), fake());
    fake.dialog.set(true);
    fake.bad.set(5);
    let cost = 200 * 1024 * 1024;
    assert_eq!(read(&gate, &fake, cost, true).0, Err(Refusal::Marked));
    // Узел пропущен: окно читается, но только по узлам, и после перезапуска тоже.
    assert_eq!(read(&gate, &fake, cost, true), (Ok(()), true, 2));
    let again = Gate::new(Some(file.clone()));
    assert_eq!(again.whole(&fake, 7), Err(Refusal::Partial));
    assert_eq!(again.skips(&fake, 7), Skips::from([node(5)]));
    fake.dialog.set(false);
    assert_eq!(again.whole(&fake, 7), Ok(()));
    let _ = std::fs::remove_file(&file);
}
