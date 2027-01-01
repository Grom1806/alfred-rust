#![allow(clippy::unwrap_used)]

mod brief;
mod deeds;
#[cfg(unix)]
mod ring;
#[cfg(unix)]
mod with_process;

use std::time::{Duration, Instant};

use alfred_panes::line::{Mute, Say, Which, read};
use alfred_run::RingWhat;
use alfred_turn::NoSound;
use serde_json::json;

use super::known::{Answer, Known};
use super::line::{self, Inside, Plan, Said};
use super::ring::Card;
use super::room::{End, Room};
use super::secret::Secret;
use super::*;

const CODE: &str = "918273";
const SHELVES: [Shelf; 5] = [
    Shelf::Nasheeds,
    Shelf::Quran,
    Shelf::Lectures,
    Shelf::Starred,
    Shelf::Mine,
];

fn ask(from: &[&str]) -> CodeAsk {
    let row = |from: &&str| CodeRow {
        from: (*from).to_owned(),
        ago: Some(Duration::from_secs(12)),
        ours: true,
    };
    CodeAsk {
        place: "github.com".to_owned(),
        left: Duration::from_mins(1),
        rows: from.iter().map(row).collect(),
    }
}

/// Карточка, у которой код есть в каждой строке, кроме `missing`.
fn card(from: &[&str], missing: usize) -> Order {
    let (line, rows) = line::code(&ask(from), |row, put| {
        if row != missing {
            put(CODE);
        }
    });
    Order::Code(line, rows, 1)
}

fn text(line: &Secret) -> &str {
    line.text().strip_suffix('\n').unwrap()
}

fn named(name: &str) -> Pane {
    Pane::Own(name.to_owned())
}

/// Просьба собрать пустое окно с этим именем.
fn blank(name: &str) -> Order {
    let plan = Plan::read(&json!({"name": name, "blocks": []}).to_string());
    Order::Own(name.to_owned(), plan.unwrap().line(None))
}

#[cfg(unix)]
fn take(panes: &Panes) -> Option<Pressed> {
    panes.heard.news().pressed.pop_front()
}

/// Каждую нашу строку понимает тот же разбор, что стоит в самом процессе окон.
#[test]
fn the_windows_understand_every_line_of_ours() {
    let mut lines = vec![line::player(None, " ", true)];
    lines.extend(SHELVES.map(|shelf| line::player(Some(shelf), "о «терпении»", false)));
    let turns = [
        PlayerTurn::Star(true),
        PlayerTurn::Star(false),
        PlayerTurn::Speed(125),
        PlayerTurn::Volume(40),
        PlayerTurn::Sleep(10),
        PlayerTurn::SleepAtEnd,
        PlayerTurn::StayAwake,
    ];
    lines.extend(turns.map(line::turn));
    lines.push(line::look(&Pane::Player, "{\"face\":\"wave\",\n\"tone\":\"dark\"}").unwrap());
    lines.push(line::look_back(&named("Покупки")));
    let plan = "{\"name\":\"Покупки\",\n\"blocks\":[{\"list\":[\"хлеб\"]}]}";
    let inside = Inside::from(json!([{"list": ["хлеб", "сыр"]}]));
    for seen in [None, Some(&inside)] {
        lines.push(Plan::read(plan).unwrap().line(seen));
    }
    for pane in [Pane::Player, named("Покупки")] {
        let deeds = line::Deeds::read("{\"tick\":\"хлеб\",\n\"move\":\"right\"}");
        lines.push(deeds.unwrap().line(&pane).unwrap());
    }
    lines.push(line::own("Покупки"));
    lines.push(line::own_again("Покупки", &inside));
    lines.push(line::close(&Pane::Player));
    lines.push(line::close(&named("Покупки")));
    let known = [
        ("city".to_owned(), Secret::new("Бер\"лин\n")),
        ("first-name".to_owned(), Secret::new("Иван")),
    ];
    lines.push(line::mine(&known, &["phone".to_owned()]));
    lines.push(line::mine(&[], &[]));
    lines.extend([line::kept("city"), line::gone("post-code")]);
    lines.push(line::refused("phone", "слишком длинно"));
    lines.push(line::code(&ask(&["GitHub", "Steam"]), |_, put| put(CODE)).0);
    for (what, text) in [
        (RingWhat::Alarm, "Будильник: чай"),
        (RingWhat::Timer, "Таймер: Чай"),
    ] {
        lines.push(line::ring(&Card::new(what, text, 480)));
    }
    lines.push(line::close(&Pane::Ring));
    for line in &lines {
        let line = text(line);
        assert!(!line.contains('\n') && read(line).is_ok(), "{line}");
    }
    for name in SHELVES.map(line::shelf_name) {
        let shown = alfred_panes::shelf::Shown::named(name);
        assert_eq!(shown.unwrap().name(), name);
    }
}

#[test]
fn we_understand_every_answer_of_the_windows() {
    let part: alfred_panes::mine::Part = serde_json::from_str("\"post-code\"").unwrap();
    let playing = Say::Playing {
        title: "Терпение".to_owned(),
        author: String::new(),
        section: "Нашиды".to_owned(),
        secs: 2.5,
    };
    let (kept, forgot) = (
        Say::Keep {
            part,
            text: alfred_panes::hidden::Hidden::new("10\"115".to_owned()),
        },
        Say::Forget(part),
    );
    let blocks = json!([{"list": ["хлеб"]}]);
    let own = Which::Own("Покупки".to_owned());
    for (say, heard) in [
        (Say::Opened(own), Said::Opened(named("Покупки"))),
        (Say::Closed(Which::Code), Said::Closed(Pane::Code)),
        (Say::Dressed(Which::Player), Said::Dressed(Pane::Player)),
        (Say::Mute(Mute::File), Said::NoSound(NoSound::File)),
        (Say::Mute(Mute::Speakers), Said::NoSound(NoSound::Speakers)),
        (Say::Turned(true), Said::Turned(true)),
        (
            Say::Skipped {
                name: "Покупки".to_owned(),
                parts: vec!["graph".to_owned()],
            },
            Said::Skipped {
                name: "Покупки".to_owned(),
                parts: vec!["graph".to_owned()],
            },
        ),
        (
            Say::Inside {
                name: "Покупки".to_owned(),
                blocks: serde_json::from_value(blocks.clone()).unwrap(),
            },
            Said::Inside {
                name: "Покупки".to_owned(),
                blocks: blocks.into(),
            },
        ),
        (
            playing,
            Said::Playing {
                title: "Терпение".to_owned(),
                author: String::new(),
                section: "Нашиды".to_owned(),
                secs: 2.5,
            },
        ),
        (Say::Paused, Said::Paused),
        (Say::Ended, Said::Ended),
        (Say::Heard, Said::Heard),
        (
            Say::None("о дожде".into()),
            Said::NothingFound("о дожде".into()),
        ),
        (Say::Put(1), Said::Put(1)),
        (
            kept,
            Said::Keep {
                part: "post-code".to_owned(),
                text: Secret::new("10\"115"),
            },
        ),
        (forgot, Said::Forget("post-code".to_owned())),
        (
            Say::Ask("открой почту".into()),
            Said::Ask("открой почту".into()),
        ),
        (Say::Bad("почему".into()), Said::Bad),
    ] {
        let line = Secret::from(serde_json::to_string(&say).unwrap() + "\n");
        assert_eq!(line::said(&line), Some(heard));
    }
    let rang = Said::Rang("Чай".to_owned());
    assert_eq!(line::said(&Secret::new(r#"{"rang":"Чай"}"#)), Some(rang));
    // Незнакомое слово и обрывок связи не рвут.
    for odd in [
        r#"{"sung":"Чай"}"#,
        r#"{"put":-1}"#,
        r#"{"opened":"#,
        "[]",
        "\"спето\"",
    ] {
        assert_eq!(line::said(&Secret::new(odd)), None, "{odd}");
    }
}

#[test]
fn we_understand_how_a_deed_in_a_window_ended() {
    for (say, heard) in [
        (
            Say::Did {
                window: Which::Own("Покупки".to_owned()),
                changed: true,
                missed: vec!["press старт".to_owned()],
                asks: vec!["открой почту".to_owned()],
            },
            Said::Did(line::Did {
                pane: named("Покупки"),
                changed: true,
                missed: vec![Secret::new("press старт")],
                asks: vec![Secret::new("открой почту")],
            }),
        ),
        (
            Say::Front(Some(Which::Own("Чай".to_owned()))),
            Said::Front(Some(named("Чай"))),
        ),
        (Say::Front(None), Said::Front(None)),
        (
            Say::Listed(json!({"title": "Сабр"})),
            Said::Listed(json!({"title": "Сабр"}).into()),
        ),
    ] {
        let line = Secret::from(serde_json::to_string(&say).unwrap() + "\n");
        assert_eq!(line::said(&line), Some(heard));
    }
}

/// Отправитель пишет себя сам: переставить слова на карточке он не может.
#[test]
fn a_sender_stays_one_short_line() {
    let sly = format!("Git\u{202e}Hub\r\n\u{feff}{}", "Ы".repeat(200));
    let (line, _) = line::code(&ask(&[&sly]), |_, put| put(CODE));
    let line: serde_json::Value = serde_json::from_str(line.text()).unwrap();
    let from = line["rows"][0]["from"].as_str().unwrap();
    assert!(
        from.starts_with("GitHub") && from.chars().count() <= 60,
        "{from}"
    );
}

/// Комната, в которой процесс уже получил все просьбы.
fn told(room: &mut Room, orders: Vec<Order>) {
    for order in orders {
        room.order(order);
    }
    room.send(Instant::now());
}

#[test]
fn a_pressed_card_says_so_once_and_a_hidden_one_says_nothing() {
    let opened = || Pressed::Opened(Pane::Code);
    let mut room = Room::default();
    // Нажато: номер у зовущего свой, строки без кода окно не видело.
    told(&mut room, vec![card(&["а", "б", "в"], 1)]);
    room.said(Said::Opened(Pane::Code));
    room.said(Said::Put(1));
    room.said(Said::Closed(Pane::Code));
    assert_eq!(room.take(), [opened(), Pressed::Code(2)]);
    assert!(room.is_idle());
    // Закрыл хозяин или вышел срок.
    told(&mut room, vec![card(&["а"], 9)]);
    room.said(Said::Opened(Pane::Code));
    room.said(Said::Closed(Pane::Code));
    assert_eq!(room.take(), [opened(), Pressed::CodeClosed]);
    // Код больше не нужен, а нажатие было уже в пути.
    told(&mut room, vec![card(&["а"], 9)]);
    told(&mut room, vec![Order::HideCode]);
    assert!(!room.is_idle());
    for said in [
        Said::Opened(Pane::Code),
        Said::Put(0),
        Said::Closed(Pane::Code),
    ] {
        room.said(said);
    }
    assert!(room.take().is_empty() && room.is_idle());
    // Спрятан раньше, чем о нём узнал процесс: говорить ему нечего.
    room.order(card(&["а"], 9));
    room.order(Order::HideCode);
    assert!(room.take().is_empty() && room.is_idle());
    // Нажато на прежней карточке, когда новая уже просится: строка в ней другая.
    told(&mut room, vec![card(&["а"], 9)]);
    room.said(Said::Opened(Pane::Code));
    told(&mut room, vec![card(&["б", "а"], 9)]);
    for said in [
        Said::Put(0),
        Said::Closed(Pane::Code),
        Said::Opened(Pane::Code),
    ] {
        room.said(said);
    }
    assert_eq!(room.take(), [opened(), opened()]);
    room.said(Said::Put(1));
    assert_eq!(room.take(), [Pressed::Code(1)]);
}

/// Нажатие, которое ещё не забрали, к новой карточке не относится, и после «убери» его тоже нет.
#[test]
fn a_press_on_a_former_card_never_reaches_the_caller() {
    for is_in_time in [false, true] {
        let (heard, mut room) = (Heard::default(), Room::default());
        heard.next_card();
        told(&mut room, vec![card(&["а"], 9)]);
        for said in [Said::Opened(Pane::Code), Said::Put(0)] {
            room.said(said);
        }
        if is_in_time {
            heard.learn(&mut room);
        }
        let pressed = is_in_time.then_some(&Pressed::Code(0));
        assert_eq!(heard.news().pressed.get(1), pressed);
        heard.next_card();
        heard.learn(&mut room);
        assert_eq!(heard.news().pressed, [Pressed::Opened(Pane::Code)]);
    }
}

/// После падения «Мои данные» показывают то, что записано сейчас, а закрываемое не возвращается.
#[test]
fn after_a_fall_windows_come_back_as_they_were() {
    let known = vec![
        ("city".to_owned(), Secret::new("Берлин")),
        ("phone".to_owned(), Secret::new("112")),
    ];
    let mut room = Room::default();
    told(
        &mut room,
        vec![
            Order::Mine(Known::new(known, vec!["email".to_owned()])),
            blank("Покупки"),
            blank("Дела"),
            Order::Player(line::player(Some(Shelf::Quran), "", true)),
        ],
    );
    let was = || [Pane::Mine, named("Дела"), Pane::Player];
    room.said(Said::Opened(named("Покупки")));
    for pane in was() {
        room.said(Said::Opened(pane));
    }
    // Хозяин дописал сам.
    room.said(Said::Inside {
        name: "дела".to_owned(),
        blocks: json!([{"list": ["зубной"]}]).into(),
    });
    for (part, text) in [("city", "Мюнхен"), ("street", "Садовая")] {
        room.said(Said::Keep {
            part: part.to_owned(),
            text: Secret::new(text),
        });
    }
    room.said(Said::Playing {
        title: "Аль-Фатиха".to_owned(),
        author: String::new(),
        section: "Коран".to_owned(),
        secs: 60.0,
    });
    told(
        &mut room,
        vec![
            Order::Answer(Answer::Kept("city".to_owned())),
            Order::Answer(Answer::Gone("phone".to_owned())),
            Order::Answer(Answer::Refused("street".to_owned(), "нет такой".to_owned())),
            Order::Close(Some(named("покупки"))),
        ],
    );
    room.take();
    room.over(End::Fell, Instant::now());
    assert_eq!(room.take(), [Pressed::Closed(named("Покупки"))]);
    let lines = room.send(Instant::now());
    let lines: Vec<&str> = lines.iter().map(|line| text(line)).collect();
    assert_eq!(
        lines,
        [
            r#"{"open":"mine","known":{"city":"Мюнхен"},"unread":["email"]}"#,
            r#"{"blocks":[{"list":["зубной"]}],"name":"дела","open":"own","seen":[{"list":["зубной"]}]}"#,
            r#"{"open":"player","play":true}"#,
        ]
    );
    // Для хозяина они и не закрывались.
    for pane in was() {
        room.said(Said::Opened(pane));
    }
    assert!(room.take().is_empty() && !room.is_idle());
}

/// Каждый ждёт ответа о своём окне, а лишнее остаётся в очереди.
#[test]
fn an_answer_reaches_the_one_who_waits_for_it() {
    let heard = Heard::default();
    let wait = |pane: Pane| heard.hear(Some(pane), Duration::ZERO);
    let (mut list, mut notes) = (wait(named("Покупки")), wait(named("Заметки")));
    let opened = |name: &str| Pressed::Opened(named(name));
    for pressed in [opened("заметки"), Pressed::Paused, opened("Покупки")] {
        heard.news().add(pressed);
    }
    assert_eq!(notes.next(), Some(opened("заметки")));
    assert_eq!(list.next(), Some(opened("Покупки")));
    // Окон нет совсем: это ответ каждому.
    let none = || Pressed::Failed(None, NO_WINDOWS);
    heard.news().add(none());
    assert_eq!((list.next(), notes.next()), (Some(none()), Some(none())));
    drop((list, notes));
    heard.news().add(opened("Дела"));
    assert_eq!(heard.news().pressed, [Pressed::Paused, opened("Дела")]);
}

#[test]
fn former_windows_are_known_by_their_names() {
    let data = std::env::temp_dir().join(format!("alf-panes-own-{}", std::process::id()));
    let panes = data.join("panes");
    std::fs::create_dir_all(&panes).unwrap();
    for (file, kept) in [
        (
            "own-1.json",
            r#"{"name":"Покупки","inside":[{"text":"раз"}]}"#,
        ),
        ("own-2.json", "{"),
        ("own-3.json", r#"{"name":""}"#),
        ("player.json", r#"{"name":"Плеер"}"#),
    ] {
        std::fs::write(panes.join(file), kept).unwrap();
    }
    let was = own::from_disk(&data);
    let _ = std::fs::remove_dir_all(&data);
    let inside = Inside::from(json!([{"text": "раз"}]));
    assert_eq!(was, [("Покупки".to_owned(), inside)]);
}

/// Голос берёт из очереди своё, а код и данные оставляет тому, кто их просил.
#[test]
fn the_voice_takes_a_phrase_and_leaves_the_code() {
    let panes = Panes::new(None, None, None, None);
    panes.code(&ask(&["GitHub"]), |_, put| put(CODE));
    let more = [Pressed::Paused, Pressed::Ask("открой почту".to_owned())];
    panes.heard.news().pressed.extend(more);
    let said = std::cell::RefCell::new(String::new());
    let phrase = panes.phrase(|why| said.borrow_mut().push_str(why));
    assert_eq!(phrase.as_deref(), Some("открой почту"));
    assert_eq!(said.into_inner(), NO_WINDOWS);
    assert_eq!(panes.phrase(|_| {}), None);
    assert_eq!(panes.take_code(), Some(Pressed::CodeLost));
    assert_eq!(panes.take_code(), None);
}
