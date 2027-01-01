//! Наблюдатель: дерево окна → факты для модели, без шума.
//!
//! Вход нейтральный (`Node`): его собирает вызывающий из карты и состояний UIA, чтобы крейт
//! оставался чистым. Ни имён программ, ни паролей: поля пароля вызывающий не передаёт.
//!
//! Факты берутся только то, что может решить исход действия: куда смотрит фокус, есть ли
//! модальный вопрос и какие в нём кнопки, переключатели, выбор, раскрытость, значения полей.
//! Всё остальное (подписи кнопок без состояния) это карта, а не состояние.

use crate::fact::State;
use std::collections::{HashMap, HashSet};

/// Вид элемента, достаточный для фактов.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Кнопка, пункт меню и прочее нажимаемое.
    Button,
    /// Поле ввода.
    Edit,
    /// Переключатель, флажок.
    Toggle,
    /// Элемент списка, вкладка, ячейка.
    Item,
    /// Окно вопроса.
    Dialog,
    /// Прочее.
    Other,
}

/// Элемент окна. В `Debug` подпись и значение не показываются (видна длина): это текст из
/// чужого окна, в журнал он не идёт.
#[derive(Clone)]
#[allow(clippy::struct_excessive_bools)] // признаки элемента, каждый читается отдельно
pub struct Node {
    /// Вид.
    pub kind: Kind,
    /// Подпись.
    pub name: String,
    /// Доступен ли.
    pub enabled: bool,
    /// Включён ли (для переключателя).
    pub on: Option<bool>,
    /// Выбран ли.
    pub selected: Option<bool>,
    /// Раскрыт ли.
    pub expanded: Option<bool>,
    /// Значение поля.
    pub value: Option<String>,
    /// Фокус на нём.
    pub focused: bool,
    /// Внутри модального окна вопроса.
    pub modal: bool,
    /// Состояние не прочитано (лимит чтений или сбой): это «неизвестно», а не «пропало».
    pub unread: bool,
}

impl std::fmt::Debug for Node {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Node")
            .field("kind", &self.kind)
            .field("name_len", &self.name.chars().count())
            .field("value_len", &self.value.as_ref().map(|v| v.chars().count()))
            .field("focused", &self.focused)
            .field("modal", &self.modal)
            .field("unread", &self.unread)
            .finish_non_exhaustive()
    }
}

impl Node {
    /// Элемент с нужным видом и подписью, всё остальное пусто.
    pub fn new(kind: Kind, name: &str) -> Self {
        Self {
            kind,
            name: name.into(),
            enabled: true,
            on: None,
            selected: None,
            expanded: None,
            value: None,
            focused: false,
            modal: false,
            unread: false,
        }
    }
}

/// Больше фактов в состоянии не держим: поиск по состояниям должен оставаться быстрым.
const MAX_FACTS: usize = 64;
const MAX_VALUE: usize = 64;
/// Меток «не прочитано» не больше (сверх предела фактов).
const MAX_UNKNOWN: usize = 256;
/// Сколько раз ключ должен расходиться в покое, чтобы счесть его мигающим.
const CALIBRATE_VOTES: u8 = 2;

/// Наблюдатель с памятью о том, что мигает само.
#[derive(Debug, Default, Clone)]
pub struct Observer {
    volatile: HashSet<String>,
    votes: HashMap<String, u8>,
}

fn clip(s: &str) -> String {
    s.chars().take(MAX_VALUE).collect()
}

/// Подпись для ключа: без пробелов по краям, цифры не режем (номер ячейки это смысл).
fn tag(n: &Node) -> String {
    n.name.trim().to_lowercase().replace(' ', "_")
}

/// Эти ключи решают исход действий: мигающими они не бывают, иначе вопрос, возникший между двумя
/// снимками, навсегда ослепил бы модель.
fn protected(key: &str) -> bool {
    key == "focus" || key.starts_with("dialog")
}

impl Observer {
    /// Факты окна. Порядок важности (а не порядок элементов в дереве): фокус и вопрос,
    /// переключатели, выбор, раскрытость, значения полей, серые кнопки. Одинаковые подписи не
    /// затирают друг друга (`#2`, `#3`).
    pub fn facts(&self, nodes: &[Node]) -> State {
        let mut all: Vec<(u8, String, String)> = Vec::new();
        let mut unknown: Vec<String> = Vec::new();
        let focus = nodes.iter().find(|n| n.focused);
        all.push((
            0,
            "focus".into(),
            focus.map_or_else(|| "none".into(), |n| format!("{:?}:{}", n.kind, tag(n))),
        ));
        let modal: Vec<&Node> = nodes.iter().filter(|n| n.modal).collect();
        // Пустые тексты отбрасываются до склейки: вопрос из одних пустых не опознан.
        let titles: Vec<String> = modal
            .iter()
            .filter(|n| n.kind == Kind::Dialog)
            .map(|n| tag(n))
            .collect();
        if titles.is_empty() {
            all.push((0, "dialog".into(), "none".into()));
        } else {
            // Личность вопроса: все его тексты и кнопки. Пустая подпись это «?»: такой вопрос не
            // опознан, ответ на него не выучить.
            let mut b: Vec<String> = modal
                .iter()
                .filter(|n| n.kind == Kind::Button && n.enabled)
                .map(|n| tag(n))
                .collect();
            b.sort();
            let t = titles
                .iter()
                .filter(|t| !t.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join("+");
            all.push((
                0,
                "dialog".into(),
                format!("{}|{}", if t.is_empty() { "?" } else { &t }, b.join(",")),
            ));
        }
        // Номер одинаковой подписи считается по ЭЛЕМЕНТУ, а не по ключу: непрочитанный первый
        // не сдвигает второго.
        let mut seen: HashMap<String, u32> = HashMap::new();
        for n in nodes.iter().filter(|n| !n.modal) {
            let base = tag(n);
            let c = seen.entry(base.clone()).or_default();
            *c += 1;
            let t = if *c == 1 { base } else { format!("{base}#{c}") };
            if n.unread {
                unknown.push(format!("?@{t}"));
            }
            if !n.unread {
                if let Some(on) = n.on {
                    all.push((1, format!("on@{t}"), if on { "yes" } else { "no" }.into()));
                }
                if n.selected == Some(true) {
                    all.push((1, format!("selected@{t}"), "yes".into()));
                }
                if let Some(e) = n.expanded {
                    all.push((1, format!("open@{t}"), if e { "yes" } else { "no" }.into()));
                }
                if (n.kind == Kind::Edit || n.kind == Kind::Item)
                    && let Some(v) = n.value.as_deref().filter(|v| !v.is_empty())
                {
                    all.push((2, format!("value@{t}"), clip(v)));
                }
            }
            if !n.enabled && n.kind == Kind::Button {
                all.push((3, format!("disabled@{t}"), "yes".into()));
            }
        }
        all.retain(|(_, k, _)| !self.volatile.contains(k));
        all.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        let mut out: State = all
            .into_iter()
            .take(MAX_FACTS)
            .map(|(_, k, v)| (k, v))
            .collect();
        // Метки «не прочитано» живут отдельно от предела фактов: они не вытесняют настоящие.
        if unknown.len() > MAX_UNKNOWN {
            // Слишком много, чтобы перечислить: «все состояния элементов неизвестны» одной
            // меткой, иначе непомеченный элемент снова выглядел бы пропавшим.
            out.insert("?@*".into(), String::new());
        } else {
            for k in unknown {
                out.insert(k, String::new());
            }
        }
        out
    }

    /// Два снимка подряд без действия между ними: ключ, различающийся в покое не раз, мигает сам
    /// и в факты не идёт. Фокус и вопрос не отсеиваются никогда. Звать в разные моменты жизни
    /// программы.
    pub fn calibrate(&mut self, a: &[Node], b: &[Node]) {
        let (fa, fb) = (self.facts(a), self.facts(b));
        for k in fa.keys().chain(fb.keys()) {
            if !protected(k) && fa.get(k) != fb.get(k) {
                let v = self.votes.entry(k.clone()).or_default();
                *v = v.saturating_add(1);
                if *v >= CALIBRATE_VOTES {
                    self.volatile.insert(k.clone());
                }
            }
        }
    }

    /// Сколько ключей признано мигающими.
    pub fn volatile_len(&self) -> usize {
        self.volatile.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(clock: &str, cell: &str, dlg: bool) -> Vec<Node> {
        let mut v = vec![
            Node::new(Kind::Edit, "Formula bar"),
            Node::new(Kind::Item, &format!("cell {cell}")),
            Node::new(Kind::Edit, "Status clock"),
        ];
        v[0].focused = true;
        v[0].value = Some("=1+1".into());
        v[2].value = Some(clock.into());
        v.push(Node {
            on: Some(true),
            ..Node::new(Kind::Toggle, "Bold")
        });
        if dlg {
            let mut d = Node::new(Kind::Dialog, "Save changes?");
            d.modal = true;
            let mut b = Node::new(Kind::Button, "Cancel");
            b.modal = true;
            let mut n = Node::new(Kind::Button, "No");
            n.modal = true;
            v.extend([d, b, n]);
        }
        v
    }

    /// Часы в строке состояния не попадают в факты, вопрос и его кнопки попадают.
    #[test]
    fn noise_is_dropped_and_modal_is_seen() {
        let mut o = Observer::default();
        o.calibrate(&win("12:00", "B2", false), &win("12:01", "B2", false));
        o.calibrate(&win("12:02", "B2", false), &win("12:03", "B2", false));
        assert!(o.volatile_len() >= 1);
        let f = o.facts(&win("12:02", "B2", true));
        assert!(!f.contains_key("value@status_clock"));
        assert_eq!(f["dialog"], "save_changes?|cancel,no");
        assert_eq!(f["focus"], "Edit:formula_bar");
        assert_eq!(f["on@bold"], "yes");
        assert_eq!(f["value@formula_bar"], "=1+1");
    }
}

#[cfg(test)]
mod more {
    use super::*;

    /// Вопрос, возникший между двумя снимками, не делает `dialog` мигающим.
    #[test]
    fn dialog_is_never_volatile() {
        let mut o = Observer::default();
        let plain = vec![Node::new(Kind::Edit, "f")];
        let mut d = Node::new(Kind::Dialog, "Save?");
        d.modal = true;
        for _ in 0..3 {
            o.calibrate(&plain, &[Node::new(Kind::Edit, "f"), d.clone()]);
        }
        assert_eq!(o.facts(&[d])["dialog"], "save?|");
    }

    /// Серые кнопки ленты не вытесняют значение поля; одинаковые подписи не затирают друг друга.
    #[test]
    fn importance_beats_tree_order_and_duplicates_survive() {
        let mut v: Vec<Node> = (0..100)
            .map(|i| Node {
                enabled: false,
                ..Node::new(Kind::Button, &format!("b{i}"))
            })
            .collect();
        for _ in 0..2 {
            v.push(Node {
                value: Some("x".into()),
                ..Node::new(Kind::Edit, "Size")
            });
        }
        let f = Observer::default().facts(&v);
        assert_eq!(f.len(), MAX_FACTS);
        assert!(f.contains_key("value@size") && f.contains_key("value@size#2"));
    }
}
