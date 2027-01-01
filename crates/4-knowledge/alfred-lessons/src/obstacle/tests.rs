//! Живые сбои первых уроков на поддельном окне: врач против «урок сдался».

use super::*;

/// Поддельная программа: лечение меняет её состояние, как в жизни.
#[derive(Clone)]
struct World {
    look: Look,
    /// Сколько секунд ждать, пока зависшее окно отзовётся (None: не отзовётся никогда).
    hang_for: Option<u8>,
    /// Escape закрывает стартовую страницу.
    escape_closes_start: bool,
    pressed: Vec<String>,
}

impl World {
    fn apply(&mut self, act: &Act) {
        match act {
            Act::Wait(_) => {
                if let Some(left) = &mut self.hang_for {
                    *left = left.saturating_sub(1);
                    self.look.responsive = *left == 0;
                }
            }
            Act::Press(label) => {
                self.pressed.push(label.clone());
                self.look.dialogs.clear();
            }
            Act::Key("escape") => {
                if self.escape_closes_start {
                    self.look.start_screen = false;
                }
                self.look.editing = false;
                self.look.dialogs.clear();
            }
            Act::Key(_) | Act::Proceed | Act::GiveUp(_) => {}
            Act::CloseOwnTabs => self.look.own_tabs = 0,
        }
    }
}

fn dialog(own: bool, buttons: &[&str]) -> Dialog {
    Dialog {
        own,
        buttons: buttons.iter().map(|s| (*s).to_owned()).collect(),
    }
}

/// Сбои, наблюдавшиеся 22.12, и несколько, о которых говорит устройство программ.
fn scenarios() -> Vec<(&'static str, World)> {
    let base = World {
        look: Look::clear(),
        hang_for: Some(0),
        escape_closes_start: true,
        pressed: vec![],
    };
    let with = |f: &dyn Fn(&mut World)| {
        let mut w = base.clone();
        f(&mut w);
        w
    };
    vec![
        (
            "стартовая страница не слышит Ctrl+N",
            with(&|w| w.look.start_screen = true),
        ),
        ("остались пробные вкладки", with(&|w| w.look.own_tabs = 3)),
        (
            "сообщение с ОК",
            with(&|w| w.look.dialogs = vec![dialog(true, &["ОК"])]),
        ),
        (
            "вопрос «сохранить?»",
            with(&|w| {
                w.look.dialogs = vec![dialog(true, &["Сохранить", "Не сохранять", "Отмена"])];
            }),
        ),
        (
            "правка ячейки не закончена",
            with(&|w| w.look.editing = true),
        ),
        (
            "окно ожило через 4 с",
            with(&|w| {
                w.look.responsive = false;
                w.hang_for = Some(4);
            }),
        ),
        (
            "окно выбора цвета повесило программу",
            with(&|w| {
                w.look.responsive = false;
                w.hang_for = None;
            }),
        ),
        (
            "в окне вкладки хозяина",
            with(&|w| w.look.foreign_tabs = true),
        ),
        (
            "хозяин открыл своё окно",
            with(&|w| w.look.own_front = false),
        ),
        (
            "диалог чужой программы",
            with(&|w| w.look.dialogs = vec![dialog(false, &["ОК"])]),
        ),
        (
            "вопрос без безопасной кнопки",
            with(&|w| {
                w.look.dialogs = vec![dialog(true, &["Да", "Нет"])];
                w.escape_closes_start = false;
            }),
        ),
    ]
}

/// Итог: вылечено, шагов лечения.
fn treat(mut w: World, cures: &mut Cures) -> (bool, usize, Vec<String>) {
    let mut doctor = Doctor::default();
    for step in 0..12 {
        let act = doctor.treat(&w.look, cures);
        match act {
            Act::Proceed => return (true, step, w.pressed),
            Act::GiveUp(_) => return (false, step, w.pressed),
            _ => w.apply(&act),
        }
    }
    (false, 12, w.pressed)
}

#[test]
fn doctor_recovers_what_is_recoverable_and_never_touches_what_is_not() {
    let mut cures = Cures::default();
    let mut rows = Vec::new();
    for (name, world) in scenarios() {
        let before = classify(&world.look);
        let (ok, steps, pressed) = treat(world, &mut cures);
        rows.push((name, before, ok, steps));
        // Нажатые кнопки только безопасные.
        assert!(pressed.iter().all(|b| safe(b)), "{name}: {pressed:?}");
    }
    let healed = rows.iter().filter(|r| r.2).count();
    // Без врача урок сдаётся на любом препятствии: 0 из 8 лечимых.
    let curable = rows
        .iter()
        .filter(|r| !matches!(r.1, Some(Kind::Foreign)))
        .count();
    for (name, kind, ok, steps) in &rows {
        eprintln!(
            "{name}: {kind:?} -> {} за {steps}",
            if *ok {
                "вылечено"
            } else {
                "остановка"
            }
        );
    }
    eprintln!("вылечено {healed} из {curable} лечимых, чужое и безнадёжное остановлено честно");
    // Выходят: стартовая, вкладки, сообщение, вопрос (Отмена), правка, ожидание 4 с.
    assert_eq!(healed, 6);
    let foreign = rows.iter().filter(|r| r.1 == Some(Kind::Foreign)).count();
    assert_eq!(foreign, 3);
}

#[test]
fn what_helped_is_tried_first_next_time() {
    let mut cures = Cures::default();
    // У программы Escape стартовую не закрывает, зато помогает ожидание: врач учится.
    for _ in 0..3 {
        let mut w = scenarios().remove(0).1;
        w.escape_closes_start = false;
        let _ = treat(w, &mut cures);
    }
    // Escape трижды не помог: следующий раз врач начинает с другого лечения.
    assert_eq!(cures.order(Kind::StartScreen)[0], Cure::Wait);
    // Кнопка Отмена помогала всегда и остаётся первой.
    for _ in 0..2 {
        let _ = treat(scenarios().remove(3).1, &mut cures);
    }
    assert_eq!(cures.order(Kind::Question)[0], Cure::PressSafe);
}

#[test]
fn hung_window_is_waited_for_but_not_forever() {
    let mut w = scenarios().remove(6).1;
    let mut doctor = Doctor::default();
    let mut cures = Cures::default();
    let mut waits = 0;
    while let Act::Wait(_) = doctor.treat(&w.look, &mut cures) {
        waits += 1;
        w.apply(&Act::Wait(1000));
    }
    assert_eq!(waits, 10);
}

#[test]
fn dangerous_buttons_are_never_safe() {
    for bad in [
        "Да",
        "Yes",
        "Ja",
        "Сохранить",
        "Save",
        "Удалить",
        "Delete",
        "Не сохранять",
        "Replace",
    ] {
        assert!(!safe(bad), "{bad}");
    }
    for good in ["OK", "ОК", "Отмена", "Cancel", "Abbrechen", "Закрыть"] {
        assert!(safe(good), "{good}");
    }
}

#[test]
fn a_question_is_only_declined_never_agreed_to() {
    let ask = |buttons: &[&str]| {
        let look = Look {
            dialogs: vec![dialog(true, buttons)],
            ..Look::clear()
        };
        Doctor::default().treat(&look, &mut Cures::default())
    };
    // «ОК» рядом с «Отмена» — согласие, а не «прочитано».
    assert_eq!(ask(&["ОК", "Отмена"]), Act::Press("Отмена".into()));
    assert_eq!(ask(&["Закрыть", "Да"]), Act::GiveUp(Kind::Question));
    assert_eq!(ask(&["ОК"]), Act::Press("ОК".into()));
    // Крестик заголовка читается той же кнопкой «Закрыть»: сообщение остаётся сообщением.
    assert_eq!(ask(&["ОК", "Закрыть"]), Act::Press("ОК".into()));
}
