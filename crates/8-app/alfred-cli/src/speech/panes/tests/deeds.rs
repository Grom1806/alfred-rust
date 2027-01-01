//! Дела в окнах по слову: что уходит окну, что из него возвращается и какое окно «это».

use super::line::{Deeds, Did};
use super::*;
use alfred_domain::Pane as Named;
use alfred_turn::OwnWindows;

const TICK: &str = r#"{"tick":"хлеб"}"#;

fn did(pane: Pane) -> Did {
    Did {
        pane,
        changed: true,
        missed: vec![Secret::new("press старт")],
        asks: vec![Secret::new("открой почту")],
    }
}

#[test]
fn a_deed_goes_to_its_window_and_never_to_a_private_one() {
    let line = |pane: &Pane| Deeds::read(TICK).unwrap().line(pane);
    let own = r#"{"deeds":{"tick":"хлеб"},"do":"own","name":"Покупки"}"#;
    assert_eq!(text(&line(&named("Покупки")).unwrap()), own);
    let player = r#"{"deeds":{"tick":"хлеб"},"do":"player"}"#;
    assert_eq!(text(&line(&Pane::Player).unwrap()), player);
    assert!(line(&Pane::Code).is_none() && line(&Pane::Mine).is_none());
    for (broken, at) in [("{\"tick\":", 8), ("[]", 1), ("хлеб", 1)] {
        assert_eq!(Deeds::read(broken).err(), Some(at), "{broken}");
    }
    let listed = json!({"title": "Сабр", "on": true, "section": "Лекции", "rows": ["Сабр"]});
    for (line, said) in [
        (
            json!({"did": {
                "window": {"own": "Чай"},
                "changed": true,
                "missed": ["press старт"],
                "asks": ["открой почту"],
            }}),
            Said::Did(did(named("Чай"))),
        ),
        (
            json!({"front": {"own": "Чай"}}),
            Said::Front(Some(named("Чай"))),
        ),
        (json!({"front": "player"}), Said::Front(Some(Pane::Player))),
        (json!({"front": null}), Said::Front(None)),
        (json!({"listed": listed}), Said::Listed(listed.into())),
    ] {
        let heard = line::said(&Secret::new(&line.to_string()));
        assert_eq!(heard, Some(said));
        // Слов хозяина и того, что в окне, в отладочной записи нет.
        let shown = format!("{heard:?}");
        assert!(!shown.contains("старт") && !shown.contains("почту") && !shown.contains("Сабр"));
    }
}

/// Вошёл хозяин в окно, и «это окно» теперь оно. О личных окнах мозг не знает.
#[test]
fn this_window_is_the_one_he_is_in() {
    let panes = Panes::new(None, None, None, None);
    let hear = |pressed| panes.heard.news().add(pressed);
    let all = [named("Покупки"), Pane::Player, named("Чай"), Pane::Mine];
    for pane in all.into_iter().chain([Pane::Code]) {
        hear(Pressed::Opened(pane));
    }
    panes.heard.news().pressed.clear();
    let open = || -> Vec<(Option<String>, bool)> {
        let open = panes.open().into_iter();
        open.map(|own| (own.name.map(String::from), own.is_front))
            .collect()
    };
    let own = |name: &str, is_front| (Some(name.to_owned()), is_front);
    assert_eq!(
        open(),
        [own("Чай", false), (None, false), own("Покупки", false)]
    );
    hear(Pressed::Front(Some(named("покупки"))));
    assert_eq!(
        open(),
        [own("Покупки", true), own("Чай", false), (None, false)]
    );
    assert_eq!(panes.named(&Named::Last), Some(named("Покупки")));
    hear(Pressed::Front(None));
    assert_eq!(open()[0], own("Покупки", false));
    // Просили о чае: «закрой окно» после этого тоже о нём.
    hear(Pressed::Did(did(named("Чай"))));
    assert_eq!(panes.named(&Named::Last), Some(named("Чай")));
    hear(Pressed::Front(Some(Pane::Player)));
    hear(Pressed::Listed(json!({"title": "Сабр", "on": true}).into()));
    assert_eq!(&*panes.open()[0].brief, "playing \"Сабр\"");
    // Обо всём этом вслух не говорят, и в очереди оно не копится.
    assert!(panes.heard.news().pressed.is_empty());
    hear(Pressed::Closed(Pane::Player));
    hear(Pressed::Opened(Pane::Player));
    assert_eq!(open()[0], (None, false));
    assert_eq!(&*panes.open()[0].brief, "it has not said what is in it");
    // О карточке с кодом отвечают иначе: среди открытых окон она осталась бы навсегда.
    assert!(!panes.is_open(&Pane::Code));
}

/// Таймер закрытого окна стоит на том, на чём его закрыли, и мозг видит именно это.
#[test]
fn a_timer_stands_still_in_a_closed_window() {
    let panes = Panes::new(None, None, None, None);
    let timer = |on: bool| json!([{"timer": {"secs": 600, "left": 540, "on": on}}]);
    let was = vec![("Чай".to_owned(), Inside::from(timer(true)))];
    panes.heard.news().own.remember(was);
    let brain = || panes.show_brain(&["чай".into()]).remove(0).1;
    assert_eq!(*brain(), *timer(false).to_string());
    let hear = |pressed| panes.heard.news().add(pressed);
    let blocks = timer(true).into();
    hear(Pressed::Inside {
        name: "Чай".to_owned(),
        blocks,
    });
    hear(Pressed::Opened(named("Чай")));
    assert_eq!(*brain(), *timer(true).to_string());
    hear(Pressed::Closed(named("Чай")));
    assert_eq!(*brain(), *timer(false).to_string());
}

/// Процесс не ответил на дело: просивший узнаёт об этом, а новый процесс дела не повторяет.
#[test]
fn a_deed_is_never_done_twice() {
    let act = || {
        let line = Deeds::read(TICK).unwrap().line(&named("Дела"));
        Order::Do(named("Дела"), line.unwrap())
    };
    for end in [End::Fell, End::Left] {
        let mut room = Room::default();
        told(&mut room, vec![blank("Дела")]);
        room.said(Said::Opened(named("Дела")));
        room.said(Said::Front(Some(named("Дела"))));
        told(&mut room, vec![act()]);
        room.take();
        room.over(end, Instant::now());
        let said = room.take();
        let failed = Pressed::Failed(Some(named("Дела")), room::NOT_SO);
        assert_eq!(said[..2], [Pressed::Front(None), failed], "{end:?}");
        let again = room.send(Instant::now());
        assert!(!again.iter().any(|line| text(line).contains("deeds")));
    }
    // Окна уже нет, или его закрыли вместо ответа.
    let closed = || Pressed::Closed(named("Дела"));
    let mut room = Room::default();
    told(&mut room, vec![act()]);
    assert_eq!(room.take(), [closed()]);
    told(&mut room, vec![blank("Дела"), act()]);
    room.said(Said::Closed(named("Дела")));
    assert_eq!(room.take(), [closed()]);
}

#[cfg(unix)]
mod with_process {
    use super::super::with_process::Fake;
    use super::*;
    use alfred_domain::{PaneOp, Target};
    use alfred_turn::{InWindow, Shown, Unclear};

    fn own(name: &str) -> Named {
        Named::Own(Target::new(name))
    }

    fn run(fake: &Fake, op: &PaneOp) -> Shown {
        OwnWindows::run(&fake.panes, op, Duration::from_secs(20))
    }

    fn act(fake: &Fake, pane: Named, deeds: &str) -> Shown {
        run(fake, &PaneOp::Do(pane, Target::new(deeds)))
    }

    #[test]
    fn a_deed_ends_with_what_changed_in_the_window() {
        let fake = Fake::new("do");
        for pane in [own("Покупки"), Named::Last, Named::Mine] {
            assert_eq!(act(&fake, pane, TICK), Shown::NotFound);
        }
        let plan = r#"{"name":"Покупки","blocks":[{"text":"раз"}]}"#;
        let build = PaneOp::Build(Target::new(plan));
        assert!(matches!(run(&fake, &build), Shown::Built(_)));
        let ticked = Shown::Did(InWindow {
            name: Some("Покупки".into()),
            changed: true,
            missed: Vec::new(),
            asks: vec!["открой почту".into()],
            handed: false,
            now: "list 1 row, 1 ticked: +хлеб".into(),
        });
        assert_eq!(act(&fake, Named::Last, TICK), ticked);
        let broken = Shown::Unclear(Unclear::Form(8));
        assert_eq!(act(&fake, Named::Last, "{\"tick\":"), broken);
        // Такого в окне нет: видно, чего именно и что в нём есть.
        let missed = Shown::Did(InWindow {
            name: Some("Покупки".into()),
            changed: false,
            missed: vec!["press чего нет".into()],
            asks: Vec::new(),
            handed: false,
            now: "list 1 row, 1 ticked: +хлеб".into(),
        });
        let press = r#"{"press":"чего нет"}"#;
        assert_eq!(act(&fake, own("покупки"), press), missed);
        // Закрытое окно сначала показывается.
        let close = PaneOp::Close(Some(own("покупки")));
        assert_eq!(run(&fake, &close), Shown::Closed);
        assert_eq!(act(&fake, own("покупки"), TICK), ticked);
        let log = fake.log();
        let last: Vec<&str> = log.lines().rev().take(2).collect();
        assert!(last[1].contains("\"open\":\"own\"") && last[0].contains("\"do\":\"own\""));
        // В плеере так и было, но самого плеера на экране не было.
        let player = Shown::Did(InWindow {
            name: None,
            changed: true,
            missed: Vec::new(),
            asks: Vec::new(),
            handed: false,
            now: r#"playing "Сабр"; section "Лекции"; rows: Сабр"#.into(),
        });
        assert_eq!(act(&fake, Named::Player, r#"{"go":true}"#), player);
        assert_eq!(take(&fake.panes), None);
    }

    /// Дело могло быть уже сделано: второй раз его не просят, а хозяин слышит об этом один раз.
    #[test]
    fn a_process_that_fell_in_the_middle_of_a_deed_does_not_get_it_again() {
        let mut fake = Fake::new("do-fall");
        let plan = r#"{"name":"Покупки","blocks":[{"text":"раз"}]}"#;
        run(&fake, &PaneOp::Build(Target::new(plan)));
        let fall = r#"{"press":"упади"}"#;
        assert_eq!(act(&fake, Named::Last, fall), Shown::Failed);
        assert!(matches!(act(&fake, Named::Last, TICK), Shown::Did(_)));
        let said = fake.until("поднялся", |fake| fake.runs() == 2);
        assert!(said.is_empty(), "{said:?}");
        assert_eq!(fake.log().matches("упади").count(), 1);
        // Хозяин закрыл окно, пока в нём просили.
        let close = r#"{"press":"закройся"}"#;
        assert_eq!(act(&fake, Named::Last, close), Shown::Failed);
        assert!(fake.panes.open().is_empty());
        assert!(!matches!(take(&fake.panes), Some(Pressed::Failed(..))));
    }
}
