//! Тесты урока на поддельном листе.

#![allow(clippy::expect_used)]
use super::*;
use crate::practice::{Budget, Learned, practice};

#[test]
fn dangerous_or_outside_steps_drop_the_whole_way() {
    let reply = "press Вставка > Фигуры\npress Овал\n---\npress Файл > Сохранить как\n---\n\
                 menu Правка > Удалить всё\n---\npress Овал @ word\n---\nopen notepad\n---\n\
                 type привет\n---\nselect Формат фигуры\ndone";
    assert_eq!(
        parse_ways(reply).0,
        [
            "press Вставка > Фигуры\npress Овал",
            "type привет",
            "select Формат фигуры"
        ]
    );
}

/// Программа, где работает только способ «good», а отмена снимает по одной записи.
struct Fake {
    marks: u8,
    /// Отметки, которые уже видно; у медленной программы (`late`) прибавляются лишь к
    /// второму взгляду.
    shown: u8,
    late: bool,
    clock: u64,
    tab: bool,
}

impl Sheet for Fake {
    fn run(&mut self, plan: &str) -> Steps {
        self.clock += 100;
        // «press fake» открывает вкладку, но на листе ничего не появляется.
        self.tab |= plan == "press fake";
        if plan == "press good" {
            self.marks += 2;
        }
        if !self.late {
            self.shown = self.marks;
        }
        Steps {
            total: 1,
            done: 1,
            proven: 0,
        }
    }
    fn picture(&mut self) -> Option<Picture> {
        // Вкладка остаётся открытой: окно другое, а на листе пусто.
        let width = if self.tab { 20 } else { 10 };
        Some(Picture {
            width,
            luma: vec![self.shown * 60; 100],
        })
    }
    fn undo(&mut self) -> bool {
        self.marks = self.marks.saturating_sub(1);
        if !self.late {
            self.shown = self.marks;
        }
        true
    }
    fn blink(&mut self) {}
    fn linger(&mut self) {
        self.shown = self.marks;
    }
    fn now_ms(&self) -> u64 {
        self.clock
    }
    fn interrupted(&mut self) -> bool {
        false
    }
}

#[test]
fn threshold_follows_the_noise_of_the_blank_sheet() {
    let sheet = |ink: &dyn Fn(usize) -> u8| Picture {
        width: 100,
        luma: (0..1000).map(ink).collect(),
    };
    let blank = sheet(&|_| 200);
    // Зернистый фон: дрожь на 14 ступеней не след, а чёрная черта след.
    let grain = sheet(&|i| 200 - u8::from(i % 3 == 0) * 14);
    let noise = Noise::between(&blank, &grain);
    assert!(!grain.differs_beyond(&blank, noise));
    assert!(sheet(&|i| if i < 50 { 0 } else { 200 }).differs_beyond(&blank, noise));
    // Курсор шириной 12 пикселей: не след, и порог яркости он не поднимает.
    let caret = sheet(&|i| if i % 100 < 12 { 0 } else { 200 });
    let noise = Noise::between(&blank, &caret);
    assert!(!caret.differs_beyond(&blank, noise));
    assert!(sheet(&|i| if i < 50 { 180 } else { 200 }).differs_beyond(&blank, noise));
}

#[test]
fn selection_frame_is_not_a_drawing() {
    let sheet = |ink: &dyn Fn(usize, usize) -> bool| Picture {
        width: 300,
        luma: (0..300 * 200)
            .map(|i| if ink(i % 300, i / 300) { 0 } else { 255 })
            .collect(),
    };
    let blank = sheet(&|_, _| false);
    let rim = |x: usize, y: usize| {
        (40..=240).contains(&x)
            && (30..=150).contains(&y)
            && (x == 40 || x == 240 || y == 30 || y == 150)
    };
    let dashed = |x: usize, y: usize| rim(x, y) && (x + y) % 8 < 4;
    assert!(sheet(&dashed).only_selected(&blank));
    // Контур прямоугольника, выделенная фигура с заливкой и мазок наискосок это след.
    assert!(!sheet(&rim).only_selected(&blank));
    let filled =
        |x: usize, y: usize| dashed(x, y) || ((45..235).contains(&x) && (35..145).contains(&y));
    assert!(!sheet(&filled).only_selected(&blank));
    assert!(!sheet(&|x, y| x < 200 && x.abs_diff(y) < 3).only_selected(&blank));
    assert!(!blank.only_selected(&blank));
    // Линия идёт вдоль пути мыши, рамка текста и рамка выделения нет.
    let path = [(20, 20), (100, 100), (180, 20)];
    let roof = |x: usize, y: usize| {
        x.min(200_usize.saturating_sub(x)).abs_diff(y) < 2 && (20..=100).contains(&y)
    };
    assert!(sheet(&roof).follows(&blank, &path));
    assert!(!sheet(&dashed).follows(&blank, &path) && !blank.follows(&blank, &path));
}

#[test]
fn pressing_without_a_trace_is_not_a_skill() {
    let mut lesson = Lesson::new(Fake {
        marks: 0,
        shown: 0,
        late: false,
        clock: 0,
        tab: false,
    })
    .expect("лист снимается");
    let ways = ["press fake".to_owned(), "press good".to_owned()];
    let learned = practice(&mut lesson, &ways, 90.0, Budget::default());
    assert!(
        matches!(learned, Learned::Best { way: 1, .. }),
        "{learned:?}"
    );
    assert!(lesson.reset());
    assert_eq!(lesson.into_sheet().marks, 0);
}

/// Большое окно: на снимке мелкий текст не виден, но программа сама его показывает.
#[derive(Default)]
struct Blind {
    cell: Vec<u8>,
    /// Переключатель показывает «выключено».
    off: bool,
}

impl Sheet for Blind {
    fn run(&mut self, plan: &str) -> Steps {
        self.cell
            .extend(plan.lines().map(|l| u8::from(l.starts_with("type "))));
        Steps {
            total: plan.lines().count(),
            done: plan.lines().count(),
            proven: 0,
        }
    }
    fn picture(&mut self) -> Option<Picture> {
        Some(Picture {
            width: 10,
            luma: vec![200; 100],
        })
    }
    fn count(&mut self, _words: &[String]) -> Option<usize> {
        Some(usize::from(self.cell.contains(&1)))
    }
    fn holds(&mut self, _what: Expect) -> Option<bool> {
        Some(!self.off)
    }
    fn undo(&mut self) -> bool {
        self.cell.pop();
        true
    }
    fn blink(&mut self) {}
    fn linger(&mut self) {}
    fn now_ms(&self) -> u64 {
        0
    }
    fn interrupted(&mut self) -> bool {
        false
    }
}

#[test]
fn typed_words_are_a_trace_even_when_the_picture_misses_them() {
    let mut lesson = Lesson::new(Blind::default()).expect("лист снимается");
    let way = "type Alfred 123\npress Bold".to_owned();
    let trial = lesson.attempt(&way).expect("проба");
    assert!(trial.score >= 95.0, "{}", trial.score);
    // Напечатанное, но не отменённое, чистым листом не считается.
    lesson.sheet.run(&way);
    assert!(lesson.reset());
    assert!(!lesson.sheet.cell.contains(&1));
}

#[test]
fn a_trace_with_the_wrong_result_is_not_a_skill() {
    // Лист меняется, но программа нужного числа не показывает.
    let mut lesson = Lesson::new(Blind::default())
        .expect("лист снимается")
        .expecting(&[Expect::Shown("5")]);
    let good = lesson.attempt(&"type 2".to_owned()).expect("проба");
    assert!(good.score >= 95.0, "{}", good.score);
    assert!(lesson.reset());
    lesson.expect = vec![Expect::On("bold")];
    lesson.sheet.off = true;
    let bad = lesson.attempt(&"type 2".to_owned()).expect("проба");
    assert!(bad.score < 95.0, "{}", bad.score);
}

#[test]
fn unread_required_result_cannot_win_even_with_a_reversible_change() {
    const CASES: &[&[Expect]] = &[
        &[Expect::Shown("5")],
        &[Expect::On("bold")],
        &[Expect::Field("width", "20")],
    ];
    for &expect in CASES {
        let mut lesson = Lesson::new(Fake {
            marks: 0,
            shown: 0,
            late: false,
            clock: 0,
            tab: false,
        })
        .expect("лист снимается")
        .expecting(expect);
        let ways = ["press good".to_owned()];
        let result = practice(&mut lesson, &ways, 95.0, Budget::default());
        assert!(!matches!(result, Learned::Best { .. }));
        assert!(lesson.had_unread_result());
        assert!(lesson.reset());
        assert_eq!(lesson.into_sheet().marks, 0);
    }
}

#[test]
fn readable_result_can_still_win_on_two_trials() {
    let mut lesson = Lesson::new(Blind::default())
        .expect("лист снимается")
        .expecting(&[Expect::On("bold")]);
    let ways = ["type sample".to_owned()];
    let result = practice(&mut lesson, &ways, 95.0, Budget::default());
    assert!(matches!(result, Learned::Best { .. }));
    assert!(!lesson.had_unread_result());
    assert!(lesson.reset());
}

#[test]
fn a_typed_answer_does_not_prove_a_calculation() {
    for (way, good) in [("type =11", false), ("type =A1+B1", true)] {
        let mut lesson = Lesson::new(Blind::default())
            .expect("лист снимается")
            .expecting(&[Expect::Shown("11")]);
        let trial = lesson.attempt(&way.to_owned()).expect("проба");
        assert_eq!(trial.score >= 95.0, good, "{way}: {}", trial.score);
    }
}

#[test]
fn confirmation_uses_other_numbers_everywhere() {
    let cell = crate::skill::SKILLS
        .iter()
        .find(|s| s.id == "cell")
        .expect("умение есть");
    assert_eq!(
        swapped(
            "key tab\ntype 2\ntype =A2+B3\ntype 2,5\nset Width 2 = 3 cm",
            cell.swap
        ),
        "key tab\ntype 7\ntype =A2+B3\ntype 2,5\nset Width 2 = 9 cm"
    );
    // И в других ячейках: формула обязана ссылаться на новые.
    assert_eq!(
        moved("key ctrl+home\ntype 2\nkey tab\ntype =SUM(A1:$B$1)+C10"),
        "key ctrl+home\nkey down\nkey down\nkey right\ntype 2\nkey tab\ntype =SUM(B3:C3)+D12"
    );
    assert_eq!(moved("type =A1+B1"), "type =A1+B1");
    // Старый итог на новых числах умением не станет.
    for s in crate::skill::SKILLS.iter().filter(|s| !s.swap.is_empty()) {
        assert!(s.expect.iter().all(|e| e.swapped(s.swap) != *e), "{}", s.id);
    }
}

#[test]
fn a_late_redraw_is_still_a_trace() {
    let mut lesson = Lesson::new(Fake {
        marks: 0,
        shown: 0,
        late: true,
        clock: 0,
        tab: false,
    })
    .expect("лист снимается");
    let trial = lesson.attempt(&"press good".to_owned()).expect("проба");
    assert!(trial.score > 90.0, "{}", trial.score);
}
