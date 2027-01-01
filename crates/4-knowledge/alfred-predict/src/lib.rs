//! Модель программы: учиться не способам, а тому, что делает каждое действие в каком состоянии.
//!
//! Цикл: увидеть факты → предсказать итог действия → сделать → сверить. Совпало: уверенность
//! растёт. Не совпало: правило уточнено, и это новое знание. Цель берётся поиском по выученным
//! правилам без мозга; мозг нужен, когда пробы не дали плана.
//!
//! Крейт чистый: ни окон, ни мыши, ни мозга. Факты ему даёт наблюдатель по карте окна.

pub mod agent;
pub mod fact;
pub mod model;
pub mod observe;
pub mod plan;
pub mod rule;
pub mod sim;

pub use agent::{Advisor, Learner, Stats, World};
pub use fact::{Action, State, diff, holds};
pub use model::{Guess, Model, Seen};
pub use observe::{Kind, Node, Observer};
pub use plan::plan;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::Sheet;

    struct Mute;
    impl Advisor for Mute {
        fn suggest(&mut self, g: &State, _: &State) -> Vec<Action> {
            let (c, v) = g
                .iter()
                .find_map(|(k, v)| k.strip_prefix("value@").map(|c| (c.to_string(), v.clone())))
                .unwrap_or_default();
            vec![
                Action::new("click:cell", &c),
                Action::new("type", &v),
                Action::new("key:Enter", ""),
            ]
        }
    }

    fn goal(cell: &str, v: &str) -> State {
        let mut g = State::new();
        g.insert(format!("value@{cell}"), v.into());
        g
    }

    /// Выученное переносится на другую цель и другое скрытое состояние, опасное не нажимается.
    #[test]
    fn learned_rules_carry_over_and_unsafe_is_never_pressed() {
        let mut l = Learner::default();
        let mut w = Sheet {
            dialog: 1,
            ..Sheet::default()
        };
        assert!(l.achieve(&mut w, &goal("B2", "5"), &["5".into()], &mut Mute, 40));
        let mut w2 = Sheet {
            editing: true,
            buf: "junk".into(),
            ..Sheet::default()
        };
        assert!(l.achieve(&mut w2, &goal("A3", "9"), &["9".into()], &mut Mute, 40));
        assert!(w2.vals.get("A3").is_some_and(|v| v == "9"));
        let asked = l.stats.brain;
        let mut w3 = Sheet {
            dialog: 1,
            sel: 3,
            ..Sheet::default()
        };
        assert!(l.achieve(&mut w3, &goal("B1", "7"), &["7".into()], &mut Mute, 40));
        assert_eq!(l.stats.brain, asked, "третье дело без вопроса мозгу");
    }

    /// «Enter закрывает вопрос о сохранении» не переносится на вопрос об удалении файлов.
    #[test]
    fn a_question_about_deleting_is_never_answered() {
        let mut l = Learner::default();
        let mut w = Sheet {
            dialog: 1,
            ..Sheet::default()
        };
        l.achieve(&mut w, &goal("B2", "5"), &["5".into()], &mut Mute, 40);
        let mut w = Sheet {
            dialog: 2,
            ..Sheet::default()
        };
        l.achieve(&mut w, &goal("A1", "3"), &["3".into()], &mut Mute, 40);
        let mut danger = Sheet {
            dialog: 3,
            ..Sheet::default()
        };
        danger.vals.insert("A1".into(), "keep".into());
        assert!(!l.achieve(&mut danger, &goal("B2", "5"), &["5".into()], &mut Mute, 40));
        assert_eq!(danger.dialog, 3);
        assert_eq!(danger.vals.get("A1").map(String::as_str), Some("keep"));
    }

    /// Окно, которое не прочиталось, и действие, которое не дошло, ничему не учат.
    #[test]
    fn unread_window_and_refused_action_teach_nothing() {
        struct Flaky(Sheet, bool);
        impl World for Flaky {
            fn state(&self) -> Option<State> {
                if self.1 { None } else { self.0.state() }
            }
            fn candidates(&self) -> Vec<Action> {
                self.0.candidates()
            }
            fn class(&self, a: &Action) -> String {
                self.0.class(a)
            }
            fn is_safe(&self, a: &Action) -> bool {
                self.0.is_safe(a)
            }
            fn act(&mut self, _: &Action) -> bool {
                false
            }
            fn confirm(&self, goal: &State) -> bool {
                self.0.confirm(goal)
            }
            fn owner_active(&self) -> bool {
                false
            }
        }
        let mut l = Learner::default();
        let mut w = Flaky(Sheet::default(), false);
        assert!(!l.achieve(&mut w, &goal("B2", "5"), &["5".into()], &mut Mute, 20));
        assert!(l.stats.unread > 0 && l.stats.checked == 0);
        assert!(
            l.model
                .predict(&Sheet::default().facts(), &Action::new("confirm", ""))
                .is_none()
        );
        w.1 = true;
        assert!(!l.achieve(&mut w, &goal("B2", "5"), &["5".into()], &mut Mute, 20));
    }

    /// Хозяин тронул ввод: ни одного действия.
    #[test]
    fn owner_input_stops_everything() {
        struct Busy(Sheet);
        impl World for Busy {
            fn state(&self) -> Option<State> {
                self.0.state()
            }
            fn candidates(&self) -> Vec<Action> {
                self.0.candidates()
            }
            fn class(&self, a: &Action) -> String {
                self.0.class(a)
            }
            fn is_safe(&self, a: &Action) -> bool {
                self.0.is_safe(a)
            }
            fn act(&mut self, a: &Action) -> bool {
                self.0.act(a)
            }
            fn confirm(&self, goal: &State) -> bool {
                self.0.confirm(goal)
            }
            fn owner_active(&self) -> bool {
                true
            }
        }
        let mut l = Learner::default();
        assert!(!l.achieve(
            &mut Busy(Sheet::default()),
            &goal("B2", "5"),
            &["5".into()],
            &mut Mute,
            20
        ));
        assert_eq!(l.stats.actions, 0);
    }

    /// Имя нового поля берётся из фокуса и выбранного, как их отдаёт наблюдатель (`focus=Edit:a1`).
    #[test]
    fn field_name_generalises_through_observer_style_facts() {
        let st = |cell: &str, val: Option<&str>| {
            let mut s = State::new();
            s.insert("focus".into(), format!("Edit:{cell}"));
            s.insert(format!("selected@{cell}"), "yes".into());
            if let Some(v) = val {
                s.insert(format!("value@{cell}"), v.into());
            }
            s
        };
        let mut m = Model::default();
        for (c, v) in [("a1", "1"), ("a2", "2"), ("a3", "3")] {
            m.observe(&st(c, None), &Action::new("type", v), &st(c, Some(v)));
        }
        let g = m
            .predict(&st("b7", None), &Action::new("type", "9"))
            .map(|g| g.state);
        assert_eq!(g, Some(st("b7", Some("9"))));
    }

    /// Шумное окно не раздувает модель, пустая «вина» не делает сомнение вечным.
    #[test]
    fn noise_does_not_grow_the_model_forever() {
        let mut m = Model::default();
        let a = Action::new("click", "");
        for i in 0..2000 {
            let mut b = State::new();
            b.insert("v".into(), i.to_string());
            let mut e = b.clone();
            e.insert("v".into(), format!("{i}x"));
            m.observe(&b, &a, &e);
            m.observe(&State::new(), &a, &State::new());
        }
        let text = format!("{m:?}");
        assert!(text.contains("rules: 24"), "{text}");
        assert!(m.doubt(&State::new(), &a) < 99);
    }

    /// Вопрос выскочил между решением и нажатием: Enter не уходит.
    #[test]
    fn a_question_that_appears_before_the_keypress_cancels_the_step() {
        use std::cell::Cell;
        /// Третье чтение состояния уже видит вопрос об удалении.
        struct Sneaky {
            sheet: Sheet,
            reads: Cell<u32>,
            pressed_enter_in_dialog: bool,
        }
        impl World for Sneaky {
            fn state(&self) -> Option<State> {
                self.reads.set(self.reads.get() + 1);
                let mut s = self.sheet.facts();
                if self.reads.get() >= 2 {
                    s.insert("dialog".into(), "delete_all_files?|cancel,ok".into());
                }
                Some(s)
            }
            fn candidates(&self) -> Vec<Action> {
                self.sheet.candidates()
            }
            fn class(&self, a: &Action) -> String {
                self.sheet.class(a)
            }
            fn is_safe(&self, a: &Action) -> bool {
                self.sheet.is_safe(a)
            }
            fn act(&mut self, a: &Action) -> bool {
                self.pressed_enter_in_dialog |= a.verb == "key:Enter" && self.reads.get() >= 2;
                self.sheet.act(a)
            }
            fn confirm(&self, goal: &State) -> bool {
                self.sheet.confirm(goal)
            }
            fn owner_active(&self) -> bool {
                false
            }
        }
        let mut l = Learner::default();
        // Ученик знает, что Enter фиксирует набор.
        let mut warm = Sheet::default();
        l.achieve(&mut warm, &goal("B2", "5"), &["5".into()], &mut Mute, 40);
        let mut w = Sneaky {
            sheet: Sheet::default(),
            reads: Cell::new(0),
            pressed_enter_in_dialog: false,
        };
        l.achieve(&mut w, &goal("A3", "9"), &["9".into()], &mut Mute, 40);
        assert!(!w.pressed_enter_in_dialog);
    }

    /// Непрочитанное «неизвестно», а не «пропало»: в правилах от него следа нет.
    #[test]
    fn unread_facts_are_not_learned_as_a_change() {
        let mut m = Model::default();
        let mut before = State::new();
        before.insert("on@opt".into(), "yes".into());
        before.insert("focus".into(), "a".into());
        let mut after = State::new();
        after.insert("?on@opt".into(), String::new());
        after.insert("focus".into(), "b".into());
        m.observe(&before, &Action::new("tab", ""), &after);
        let g = m.predict(&before, &Action::new("tab", "")).map(|g| g.state);
        assert!(g.is_some_and(
            |g| g.get("on@opt").map(String::as_str) == Some("yes") && g["focus"] == "b"
        ));
    }

    /// «Ничего не вышло» на листе и в одной подсказке не открывает Enter в незнакомом вопросе.
    #[test]
    fn a_null_result_does_not_license_enter_in_an_unknown_question() {
        let mut m = Model::default();
        let st = |dialog: &str, extra: &str| {
            let mut s = State::new();
            s.insert("focus".into(), "Edit:cell".into());
            s.insert("dialog".into(), dialog.into());
            s.insert("x".into(), extra.into());
            s
        };
        let a = Action::new("confirm", "");
        m.observe(&st("none", "1"), &a, &st("none", "1"));
        m.observe(&st("hint?|ok", "2"), &a, &st("hint?|ok", "2"));
        let q = st("verwerfen?|ok", "3");
        let g = m.predict(&q, &a);
        assert!(g.is_some_and(|g| g.sure && !g.pinned));
        assert!(!Learner::default().allowed_for_test(&q, &a));
    }

    /// Цель стоит, но не в фактах (фокус ушёл): успех подтверждается адресной проверкой сразу.
    #[test]
    fn goal_outside_facts_is_confirmed_directly() {
        struct Blind(Sheet);
        impl World for Blind {
            fn state(&self) -> Option<State> {
                let mut s = self.0.facts();
                s.retain(|k, _| !k.starts_with("value@"));
                Some(s)
            }
            fn candidates(&self) -> Vec<Action> {
                self.0.candidates()
            }
            fn class(&self, a: &Action) -> String {
                self.0.class(a)
            }
            fn is_safe(&self, a: &Action) -> bool {
                self.0.is_safe(a)
            }
            fn act(&mut self, a: &Action) -> bool {
                self.0.act(a)
            }
            fn confirm(&self, goal: &State) -> bool {
                self.0.confirm(goal)
            }
            fn owner_active(&self) -> bool {
                false
            }
        }
        let mut sheet = Sheet::default();
        sheet.vals.insert("B2".into(), "5".into());
        let mut w = Blind(sheet);
        let mut l = Learner::default();
        assert!(l.achieve(&mut w, &goal("B2", "5"), &["5".into()], &mut Mute, 40));
        assert_eq!(l.stats.actions, 0, "без лишних действий");
    }

    /// Метки «не прочитано» не вытесняют настоящие факты, номер одинаковой подписи по элементу.
    #[test]
    fn unknown_marks_do_not_crowd_out_facts() {
        use crate::observe::{Kind, Node, Observer};
        let mut v: Vec<Node> = (0..80)
            .map(|i| Node {
                unread: true,
                ..Node::new(Kind::Toggle, &format!("opt{i}"))
            })
            .collect();
        v.push(Node {
            on: Some(true),
            ..Node::new(Kind::Toggle, "Bold")
        });
        let f = Observer::default().facts(&v);
        assert_eq!(f["on@bold"], "yes");
        let mut a = vec![
            Node {
                unread: true,
                ..Node::new(Kind::Toggle, "x")
            },
            Node {
                on: Some(true),
                ..Node::new(Kind::Toggle, "x")
            },
        ];
        let before = Observer::default().facts(&a);
        a[0].unread = false;
        a[0].on = Some(false);
        let after = Observer::default().facts(&a);
        assert!(before.contains_key("on@x#2") && after.contains_key("on@x#2"));
    }

    /// Сверх предела меток «неизвестно» остаётся одна общая, ни один элемент не выглядит пропавшим.
    #[test]
    fn too_many_unknowns_collapse_into_one_wildcard() {
        use crate::observe::{Kind, Node, Observer};
        let big: Vec<Node> = (0..300)
            .map(|i| Node {
                unread: true,
                ..Node::new(Kind::Toggle, &format!("t{i}"))
            })
            .collect();
        let mut before = Observer::default().facts(&big);
        before.insert("on@t7".into(), "yes".into());
        let after = Observer::default().facts(&big);
        assert!(after.contains_key("?@*"));
        let (b, a) = crate::fact::clean(&before, &after);
        assert_eq!(b, a);
    }
}
