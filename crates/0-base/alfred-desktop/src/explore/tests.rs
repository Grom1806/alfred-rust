#![allow(clippy::unwrap_used, clippy::assert_is_empty)]
use std::collections::HashSet;

use super::*;

#[derive(Clone, Copy)]
enum Show {
    Always,
    IfExpanded(usize),
    IfSelected(usize),
}

struct N {
    info: Info,
    parent: Option<usize>,
    show: Show,
}

/// Дерево окна: пункты видны по условию, действия пишутся в журнал.
struct Fake {
    nodes: Vec<N>,
    expanded: HashSet<usize>,
    selected: HashSet<usize>,
    log: Vec<String>,
    /// После скольких действий «хозяин трогает мышь».
    input_after: Option<usize>,
    actions: usize,
    /// Раскрытие этого пункта закрывает окно.
    dies_on: Option<usize>,
    dead: bool,
}

impl Fake {
    fn new() -> Self {
        Self {
            nodes: Vec::new(),
            expanded: HashSet::new(),
            selected: HashSet::new(),
            log: Vec::new(),
            input_after: None,
            actions: 0,
            dies_on: None,
            dead: false,
        }
    }

    fn add(&mut self, info: Info, parent: Option<usize>, show: Show) -> usize {
        self.nodes.push(N { info, parent, show });
        self.nodes.len() - 1
    }

    fn visible(&self, i: usize) -> bool {
        let n = &self.nodes[i];
        let own = match n.show {
            Show::Always => true,
            Show::IfExpanded(x) => self.expanded.contains(&x),
            Show::IfSelected(x) => self.selected.contains(&x),
        };
        own && n.parent.is_none_or(|p| self.visible(p))
    }

    fn dfs(&self, parent: Option<usize>, out: &mut Vec<Sub<usize>>, up: Option<usize>) {
        for (i, n) in self.nodes.iter().enumerate() {
            if n.parent == parent && self.visible(i) {
                let mut info = n.info.clone();
                info.selected = self.selected.contains(&i);
                out.push(Sub {
                    el: i,
                    info,
                    parent: up,
                });
                let me = out.len() - 1;
                self.dfs(Some(i), out, Some(me));
            }
        }
    }
}

impl Tree for Fake {
    type El = usize;

    fn subtree(&mut self, root: Option<&usize>, max: usize) -> Vec<Sub<usize>> {
        let mut out = Vec::new();
        self.dfs(root.copied(), &mut out, None);
        out.truncate(max);
        out
    }
    fn parent(&mut self, el: &usize) -> Option<usize> {
        self.nodes[*el].parent
    }
    fn expand(&mut self, el: &usize) -> bool {
        self.actions += 1;
        self.log
            .push(format!("expand {}", self.nodes[*el].info.name));
        self.dead |= self.dies_on == Some(*el);
        // Закрывшееся окно на саму просьбу отвечает отказом.
        !self.dead && self.expanded.insert(*el)
    }
    fn collapse(&mut self, el: &usize) {
        self.log
            .push(format!("collapse {}", self.nodes[*el].info.name));
        self.expanded.remove(el);
    }
    fn select(&mut self, el: &usize) -> bool {
        self.actions += 1;
        self.log
            .push(format!("select {}", self.nodes[*el].info.name));
        let parent = self.nodes[*el].parent;
        let siblings: Vec<usize> = (0..self.nodes.len())
            .filter(|&i| self.nodes[i].parent == parent)
            .collect();
        for s in siblings {
            self.selected.remove(&s);
        }
        self.selected.insert(*el);
        true
    }
    fn input_changed(&mut self) -> bool {
        self.input_after.is_some_and(|n| self.actions >= n)
    }
    fn alive(&mut self) -> bool {
        !self.dead
    }
}

fn menu_item(name: &str) -> Info {
    let mut i = Info::new(name, UiRole::MenuItem);
    i.patterns = Patterns::EXPAND;
    i
}

fn limits() -> ExploreLimits {
    ExploreLimits {
        max_nodes: 1000,
        max_depth: 25,
        budget: Duration::from_secs(5),
        tabs: true,
        watch_input: true,
    }
}

fn names(e: &Explored) -> Vec<&str> {
    e.nodes.iter().map(|n| &*n.name).collect()
}

/// Окно с меню «Файл > Экспорт > PDF», опасным «Выход» и обычными кнопками.
fn menus() -> Fake {
    let mut t = Fake::new();
    let bar = t.add(Info::new("Меню", UiRole::Other), None, Show::Always);
    let file = t.add(menu_item("Файл"), Some(bar), Show::Always);
    let export = t.add(menu_item("Экспорт"), Some(file), Show::IfExpanded(file));
    t.add(
        Info::new("PDF", UiRole::MenuItem),
        Some(export),
        Show::IfExpanded(export),
    );
    let mut exit = menu_item("Выход");
    exit.accelerator = Some("Alt+F4".into());
    let exit = t.add(exit, Some(bar), Show::Always);
    t.add(
        Info::new("Скрыто", UiRole::MenuItem),
        Some(exit),
        Show::IfExpanded(exit),
    );
    let mut pass = Info::new("Пароль", UiRole::Edit);
    pass.kind = Kind::Password;
    t.add(pass, None, Show::Always);
    t
}

#[test]
fn menus_are_expanded_read_and_collapsed_never_invoked() {
    let mut t = menus();
    let e = walk(&mut t, limits(), &[], &|| false);
    assert_eq!(e.stop, None);
    let pdf = e.nodes.iter().position(|n| &*n.name == "PDF").unwrap();
    assert_eq!(e.nodes[pdf].via, Via::Expand);
    let export = e.nodes[pdf].parent.unwrap() as usize;
    assert_eq!(&*e.nodes[export].name, "Экспорт");
    assert_eq!(e.revealed, 2);
    // «Выход» не раскрывался; пароль не прочитан; всё свёрнуто.
    assert!(!names(&e).contains(&"Скрыто") && !names(&e).contains(&"Пароль"));
    assert_eq!(
        t.log,
        [
            "expand Файл",
            "expand Экспорт",
            "collapse Экспорт",
            "collapse Файл"
        ]
    );
    assert!(t.expanded.is_empty());
}

#[test]
fn unchanged_section_is_not_revealed_again() {
    let mut t = menus();
    let first = walk(&mut t, limits(), &[], &|| false);
    t.log.clear();
    let again = walk(&mut t, limits(), &first.done, &|| false);
    assert!(t.log.is_empty(), "известные разделы не раскрываются");
    assert_eq!(again.revealed, 0);
    assert_eq!(again.skipped, first.done.len());
}

#[test]
fn owner_input_stops_and_restores() {
    let mut t = menus();
    t.input_after = Some(1);
    let e = walk(&mut t, limits(), &[], &|| false);
    assert_eq!(e.stop, Some(Stop::Aborted));
    assert!(t.expanded.is_empty(), "меню свёрнуты");
    // Недоизученный раздел не считается изученным: в следующий раз начнём с него.
    assert!(e.done.len() < 3);
}

#[test]
fn tabs_are_read_and_the_original_is_restored() {
    let mut t = Fake::new();
    let pane = t.add(Info::new("Лента", UiRole::Other), None, Show::Always);
    let tabs = t.add(
        Info::new("Вкладки", UiRole::Other),
        Some(pane),
        Show::Always,
    );
    let mut sel = Info::new("Главная", UiRole::Tab);
    sel.patterns = Patterns::SELECT;
    let home = t.add(sel, Some(tabs), Show::Always);
    let mut ins = Info::new("Вставка", UiRole::Tab);
    ins.patterns = Patterns::SELECT;
    let insert = t.add(ins, Some(tabs), Show::Always);
    t.selected.insert(home);
    t.add(
        Info::new("Вставить", UiRole::Button),
        Some(pane),
        Show::IfSelected(home),
    );
    t.add(
        Info::new("Таблица", UiRole::Button),
        Some(pane),
        Show::IfSelected(insert),
    );
    let e = walk(&mut t, limits(), &[], &|| false);
    let table = e.nodes.iter().find(|n| &*n.name == "Таблица").unwrap();
    assert_eq!(table.via, Via::Select);
    assert_eq!(&*e.nodes[table.parent.unwrap() as usize].name, "Вставка");
    assert_eq!(e.nodes.iter().filter(|n| &*n.name == "Вставить").count(), 1);
    assert!(t.selected.contains(&home) && !t.selected.contains(&insert));
    // Браузерные вкладки не переключаем.
    let mut t2 = Fake::new();
    let bar = t2.add(Info::new("Вкладки", UiRole::Other), None, Show::Always);
    let mut a = Info::new("Страница А", UiRole::Tab);
    a.patterns = Patterns::SELECT;
    let a = t2.add(a, Some(bar), Show::Always);
    let mut b = Info::new("Страница Б", UiRole::Tab);
    b.patterns = Patterns::SELECT;
    t2.add(b, Some(bar), Show::Always);
    t2.selected.insert(a);
    let no_tabs = ExploreLimits {
        tabs: false,
        ..limits()
    };
    walk(&mut t2, no_tabs, &[], &|| false);
    assert!(t2.log.is_empty());
}

#[test]
fn abort_in_the_middle_of_a_tab_still_returns_to_it() {
    let mut t = Fake::new();
    let tabs = t.add(Info::new("Вкладки", UiRole::Other), None, Show::Always);
    let mut sel = Info::new("Раз", UiRole::Tab);
    sel.patterns = Patterns::SELECT;
    let one = t.add(sel, Some(tabs), Show::Always);
    for name in ["Два", "Три"] {
        let mut i = Info::new(name, UiRole::Tab);
        i.patterns = Patterns::SELECT;
        t.add(i, Some(tabs), Show::Always);
    }
    t.selected.insert(one);
    t.input_after = Some(1);
    let e = walk(&mut t, limits(), &[], &|| false);
    assert_eq!(e.stop, Some(Stop::Aborted));
    assert!(t.selected.contains(&one) && t.selected.len() == 1);
}

#[test]
fn danger_words_are_whole_word_starts() {
    for bad in [
        "Удалить",
        "Delete all",
        "Оплатить",
        "Send to",
        "Exit",
        "Sign out",
        "Выход",
        "Format disk",
    ] {
        assert!(danger_name(bad), "{bad}");
    }
    for ok in [
        "Файл",
        "Export as PDF",
        "Paste",
        "Display",
        "Paragraph",
        "Сохранить",
    ] {
        assert!(!danger_name(ok), "{ok}");
    }
}

#[test]
fn closing_things_are_left_alone_and_a_section_that_killed_the_window_is_skipped_next_time() {
    let mut t = Fake::new();
    let bar = t.add(Info::new("Меню", UiRole::Other), None, Show::Always);
    for name in ["Закрыть вкладку", "Файл"] {
        let mut button = Info::new(name, UiRole::Button);
        button.patterns = Patterns::EXPAND;
        t.add(button, Some(bar), Show::Always);
    }
    let bad = t.add(menu_item("Вид"), Some(bar), Show::Always);
    let other = t.add(Info::new("Лента", UiRole::Other), None, Show::Always);
    t.add(menu_item("Вставка"), Some(other), Show::Always);
    t.dies_on = Some(bad);
    let first = walk(&mut t, limits(), &[], &|| false);
    assert_eq!(first.stop, Some(Stop::Gone));
    assert_eq!(t.log, ["expand Вид"]);
    // Программу открыли снова: погубивший раздел не трогается, остальное изучается.
    t.dead = false;
    t.log.clear();
    let again = walk(&mut t, limits(), &first.done, &|| false);
    assert_eq!(again.stop, None);
    assert_eq!(t.log, ["expand Вставка", "collapse Вставка"]);
}
