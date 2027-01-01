//! Окна вместе с их процессом. Процесс здесь поддельный.

use super::*;
use alfred_domain::{Pane as Named, PaneOp, PlayerOp, Target};
use alfred_pocket::{Part, ShelfError};
use alfred_turn::{Built, OwnName, OwnPlayer, OwnWindows, Played, Shown, Unclear};
use std::os::unix::fs::PermissionsExt;

/// Поддельный процесс окон: пишет в `log`, как запущен и что ему сказали, и отвечает как
/// настоящий. На `unstar` и на деле «упади» он падает, а на деле «закройся» уходит.
const SCRIPT: &str = r#"#!/bin/sh
echo "run $*" >> 'LOG'
while read -r line; do
    printf '%s\n' "$line" >> 'LOG'
    name=$(printf '%s' "$line" | sed 's/.*"name":"\([^"]*\)".*/\1/')
    case "$line" in
    *'"unstar"'* | *'"упади"'*'"do":'*) exit 9 ;;
    *'"закройся"'*'"do":'*) printf '{"closed":{"own":"%s"}}\n' "$name"; exit 0 ;;
    *'"чего нет"'*'"do":'*) printf '{"did":{"window":{"own":"%s"},"changed":false,"missed":["press чего нет"],"asks":[]}}\n' "$name" ;;
    *'"do":"own"'*) printf '{"inside":{"name":"%s","blocks":[{"list":[{"name":"хлеб","done":true}]}]}}\n{"did":{"window":{"own":"%s"},"changed":true,"missed":[],"asks":["открой почту"]}}\n' "$name" "$name" ;;
    *'"do":"player"'*) printf '%s\n' '{"listed":{"title":"Сабр","on":true,"section":"Лекции","rows":["Сабр"]}}' '{"did":{"window":"player","changed":false,"missed":[],"asks":[]}}' ;;
    *'"star"'*) echo '{"turned":false}' ;;
    *'{"player":'*) echo '{"turned":true}' ;;
    *'"close"'*'"player"'*) echo '{"closed":"player"}'; exit 0 ;;
    *'"такого нет"'*'"open":"player"'*) printf '{"opened":"player"}\n{"none":"такого нет"}\n' ;;
    *'"open":"player"'*'"Лекции"'*) printf '{"opened":"player"}\n%s\n' '{"playing":{"title":"Сабр","author":"","section":"Лекции","secs":60}}' ;;
    *'"open":"player"'*) echo '{"opened":"player"}' ;;
    *'"open":"code"'*) echo '{"opened":"code"}' ;;
    *'"нажми стоп"'*) printf '%s\n' '{"opened":"ring"}' '"heard"' '{"closed":"ring"}' ;;
    *'"open":"ring"'*) echo '{"opened":"ring"}' ;;
    *'"open":"mine"'*) printf '%s\n' '{"opened":"mine"}' '{"keep":{"part":"city","text":"Мюнхен"}}' '{"keep":{"part":"phone","text":"4111 1111 1111 1111"}}' '{"forget":"street"}' ;;
    *'"graph"'*'"open":"own"'*) printf '{"skipped":{"name":"%s","parts":["graph"]}}\n{"opened":{"own":"%s"}}\n' "$name" "$name" ;;
    *'"go":true'*'"open":"own"'*) printf '{"opened":{"own":"%s"}}\n{"rang":"%s"}\n' "$name" "$name" ;;
    *'"open":"own"'*) printf '{"inside":{"name":"%s","blocks":[{"text":"раз"}]}}\n{"opened":{"own":"%s"}}\n' "$name" "$name" ;;
    *'"close"'*'"own"'*) printf '{"closed":{"own":"%s"}}\n' "$name" ;;
    *'"look":"own"'*) printf '{"dressed":{"own":"%s"}}\n' "$name" ;;
    *'"look":"player"'*) echo '{"dressed":"player"}' ;;
    esac
done
echo bye >> 'LOG'
"#;

/// Полка из памяти вместо хранилища Windows.
#[derive(Default)]
struct Paper(Vec<(Part, String)>);

impl alfred_pocket::Shelf for Paper {
    fn read(&self, part: Part) -> Result<Option<alfred_pocket::Secret>, ShelfError> {
        let found = self.0.iter().find(|(kept, _)| *kept == part);
        Ok(found.map(|(_, text)| alfred_pocket::Secret::new(text.clone())))
    }

    fn write(&mut self, part: Part, value: &str) -> Result<(), ShelfError> {
        self.erase(part)?;
        self.0.push((part, value.to_owned()));
        Ok(())
    }

    fn erase(&mut self, part: Part) -> Result<(), ShelfError> {
        self.0.retain(|(kept, _)| *kept != part);
        Ok(())
    }
}

pub(super) struct Fake {
    dir: PathBuf,
    pub(super) panes: Panes,
    seen: Vec<Pressed>,
}

impl Fake {
    pub(super) fn new(name: &str) -> Self {
        Self::with(name, Pocket::open(Box::<Paper>::default()).unwrap())
    }

    fn with(name: &str, pocket: Pocket) -> Self {
        let pocket = Arc::new(Mutex::new(pocket));
        let dir = std::env::temp_dir().join(format!("alf-panes-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("matter");
        let log = dir.join("log").display().to_string();
        std::fs::write(&exe, SCRIPT.replace("LOG", &log)).unwrap();
        std::fs::set_permissions(&exe, PermissionsExt::from_mode(0o755)).unwrap();
        let panes = Panes::new(
            Some(exe),
            Some(Path::new("/память")),
            Some(Path::new("/дом")),
            Some(pocket),
        );
        let seen = Vec::new();
        Self { dir, panes, seen }
    }

    pub(super) fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("log")).unwrap_or_default()
    }

    pub(super) fn runs(&self) -> usize {
        let log = self.log();
        log.lines().filter(|line| line.starts_with("run")).count()
    }

    /// Дождаться этого и вернуть всё, что случилось с прошлого раза.
    pub(super) fn until(&mut self, what: &str, is: impl Fn(&Self) -> bool) -> Vec<Pressed> {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            self.seen.extend(std::iter::from_fn(|| take(&self.panes)));
            if is(self) {
                return std::mem::take(&mut self.seen);
            }
            let told = (&self.seen, self.log());
            assert!(Instant::now() < until, "не дождались: {what}, {told:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_fallen_process_is_raised_three_times_and_never_with_a_code() {
    let opened = |fake: &Fake| fake.seen.contains(&Pressed::Opened(Pane::Code));
    let mut fake = Fake::new("fall");
    fake.panes.open_player(Some(Shelf::Nasheeds), "", true);
    fake.panes.code(&ask(&["GitHub"]), |_, put| put(CODE));
    fake.until("карточка", opened);
    for run in 2..=4 {
        fake.panes.turn_player(PlayerTurn::Star(false));
        fake.until("поднялся", |fake| {
            fake.runs() == run
                && fake
                    .log()
                    .ends_with("{\"open\":\"player\",\"play\":false}\n")
        });
        assert!(fake.panes.is_open(&Pane::Player));
    }
    fake.panes.turn_player(PlayerTurn::Star(false));
    let failed = || Pressed::Failed(None, NO_WINDOWS);
    let said = fake.until("честный ответ", |fake| {
        fake.seen.contains(&failed())
    });
    assert_eq!(said, [Pressed::Closed(Pane::Player), failed()]);
    assert!(!fake.panes.is_open(&Pane::Player));
    assert_eq!(fake.runs(), 4);
    // Код видел только первый процесс, и в словах запуска его нет.
    let log = fake.log();
    assert_eq!(log.matches(CODE).count(), 1);
    assert!(
        log.starts_with("run --panes --data /память --home /дом\n"),
        "{log}"
    );
    // Следующая просьба пробует снова.
    fake.panes.open_player(None, "", true);
    fake.until("снова открылся", |fake| {
        fake.seen.contains(&Pressed::Opened(Pane::Player))
    });
}

/// Просьба ждёт ответа самого окна, и второй раз о нём уже не говорят.
#[test]
fn a_wish_to_the_player_ends_with_the_answer_of_its_window() {
    let fake = Fake::new("play");
    let speed = PlayerOp::Turn(PlayerTurn::Speed(150));
    let ended = [
        (PlayerOp::Close, Played::WasClosed),
        (speed.clone(), Played::WasClosed),
        (PlayerOp::Open(None), Played::Opened),
        (
            PlayerOp::Play(Some(Shelf::Lectures)),
            Played::Playing("Сабр".into()),
        ),
        (PlayerOp::Find(Target::new("такого нет")), Played::NotFound),
        (speed, Played::Turned),
        (PlayerOp::Turn(PlayerTurn::Star(true)), Played::Idle),
        (PlayerOp::Close, Played::Closed),
    ];
    for (op, played) in ended {
        let told = OwnPlayer::run(&fake.panes, &op, Duration::from_secs(20));
        assert_eq!(told, played, "{op:?}");
    }
    assert_eq!(take(&fake.panes), None);
}

#[test]
fn a_wish_to_a_window_ends_with_what_became_of_it() {
    let fake = Fake::new("own");
    let own = |name: &str| Named::Own(Target::new(name));
    let build = |part: &str| {
        let plan = format!("{{\"name\":\"Покупки\",\"blocks\":[{{\"{part}\":\"раз\"}}]}}");
        PaneOp::Build(Target::new(&plan))
    };
    let dress = |view: &str| PaneOp::Dress(Named::Last, Some(Target::new(view)));
    let with = |is_new: bool, skipped: &[&str]| Built {
        name: "Покупки".into(),
        is_new,
        skipped: skipped.iter().map(|part| Box::from(*part)).collect(),
    };
    let ended = [
        (PaneOp::Show(own("Покупки")), Shown::NotFound),
        (PaneOp::Close(Some(Named::Last)), Shown::NotFound),
        (PaneOp::Close(None), Shown::WasClosed),
        // О непонятой части говорим один раз.
        (build("graph"), Shown::Short(with(true, &["graph"]))),
        (build("graph"), Shown::Built(with(false, &["graph"]))),
        (build("text"), Shown::Built(with(false, &[]))),
        (
            PaneOp::Build(Target::new("{")),
            Shown::Unclear(Unclear::Form(1)),
        ),
        (dress("{\"tone\":\"dark\"}"), Shown::Dressed),
        (dress("потемнее"), Shown::Unclear(Unclear::Look)),
        (PaneOp::Close(Some(own("покупки"))), Shown::Closed),
        (PaneOp::Close(Some(own("покупки"))), Shown::WasClosed),
        (
            PaneOp::Show(own("ПОКУПКИ")),
            Shown::Opened("Покупки".into()),
        ),
        (PaneOp::Close(None), Shown::Closed),
    ];
    for (op, shown) in ended {
        let told = OwnWindows::run(&fake.panes, &op, Duration::from_secs(20));
        assert_eq!(told, shown, "{op:?}");
    }
    assert_eq!(take(&fake.panes), None);
    let name = |is_open| OwnName {
        name: "Покупки".into(),
        is_open,
    };
    assert_eq!(fake.panes.names(), [name(false)]);
    // Мозг правит то, что видел, и сверяют с увиденным только первую его правку.
    let shown = fake.panes.show_brain(&["покупки".into()]);
    assert_eq!(shown, [("Покупки".into(), r#"[{"text":"раз"}]"#.into())]);
    for sight in [r#","seen":[{"text":"раз"}]}"#, r#","open":"own"}"#] {
        OwnWindows::run(&fake.panes, &build("text"), Duration::from_secs(20));
        assert!(fake.log().trim_end().ends_with(sight), "{}", fake.log());
    }
    assert_eq!(fake.panes.names(), [name(true)]);
}

/// Вписанное ложится в карман, окно узнаёт, что вышло, а больше никто об этом не слышит.
#[test]
fn what_he_writes_about_himself_goes_only_to_the_pocket() {
    let was = [
        (Part::Street, "Садовая".to_owned()),
        (Part::City, "Берлин".to_owned()),
    ];
    let pocket = Pocket::open(Box::new(Paper(was.to_vec()))).unwrap();
    let mut fake = Fake::with("mine", pocket);
    let show = PaneOp::Show(Named::Mine);
    let shown = OwnWindows::run(&fake.panes, &show, Duration::from_secs(20));
    assert_eq!(shown, Shown::Opened("".into()));
    let said = fake.until("ответ окну", |fake| {
        fake.log().contains("\"gone\"")
    });
    assert!(said.is_empty(), "{said:?}");
    let log = fake.log();
    let told: Vec<&str> = log.lines().skip(1).collect();
    assert_eq!(
        told,
        [
            r#"{"open":"mine","known":{"street":"Садовая","city":"Берлин"},"unread":[]}"#,
            r#"{"mine":{"kept":"city"}}"#,
            r#"{"mine":{"refused":"phone","why":"это похоже на номер карты, карты я не храню"}}"#,
            r#"{"mine":{"gone":"street"}}"#,
        ]
    );
    let known = fake.panes.mine.known().unwrap().line();
    assert_eq!(
        text(&known),
        r#"{"open":"mine","known":{"city":"Мюнхен"},"unread":[]}"#
    );
}

#[test]
fn a_card_that_fell_is_closed_and_no_word_about_it_has_the_code() {
    let mut fake = Fake::new("code");
    let ask = ask(&["GitHub"]);
    fake.panes.open_player(None, "", false);
    fake.panes.code(&ask, |_, put| put(CODE));
    fake.panes.turn_player(PlayerTurn::Star(false));
    let said = fake.until("код закрыт", |fake| {
        fake.seen.contains(&Pressed::CodeLost) && fake.runs() == 2
    });
    let (line, rows) = line::code(&ask, |_, put| put(CODE));
    let told = format!("{said:?} {ask:?} {line:?} {rows:?} {:?}", Secret::new(CODE));
    assert!(!told.contains(CODE), "{told}");
    // Кода нет ни у одного письма: ждать нечего.
    fake.panes.code(&ask, |_, _| {});
    assert_eq!(take(&fake.panes), Some(Pressed::CodeLost));
}

#[test]
fn a_process_leaves_after_the_last_window_and_the_next_wish_raises_it() {
    let mut fake = Fake::new("leave");
    let window = || named("Дела");
    let closed = |fake: &Fake| fake.seen.contains(&Pressed::Closed(window()));
    for _ in 0..2 {
        fake.panes.ask(blank("Дела"));
        fake.panes.ask(Order::Close(Some(window())));
        let said = fake.until("закрылось", closed);
        assert_eq!(said, [Pressed::Opened(window()), Pressed::Closed(window())]);
    }
    // Сразу он не уходит: следующее окно открыл он же. Ничего не просят, и мы его отпускаем.
    assert_eq!(fake.runs(), 1);
    fake.until("ушёл", |fake| fake.log().ends_with("bye\n"));
    // Этот уходит с последним окном сам и просьбу, сказанную вдогонку, уже не читает.
    let close = || Order::Close(Some(Pane::Player));
    let opened = |fake: &Fake| fake.seen.contains(&Pressed::Opened(Pane::Player));
    fake.panes.open_player(None, "", true);
    // Не дождись мы его, «закрой» и «открой» сложились бы в очереди в одно «открой».
    fake.until("открылся", opened);
    fake.panes.ask(close());
    fake.panes.open_player(Some(Shelf::Quran), "", true);
    let said = fake.until("открылся снова", |fake| {
        fake.runs() == 3 && opened(fake) && fake.log().ends_with("\"Коран\"}\n")
    });
    assert!(
        !said.iter().any(|said| matches!(said, Pressed::Failed(..))),
        "{said:?}"
    );
    // Вид меняется и без окон, а процесс после этого не остаётся.
    fake.panes.ask(close());
    fake.until("закрылся", |fake| {
        fake.seen.contains(&Pressed::Closed(Pane::Player))
    });
    let dark = line::look(&Pane::Player, "{\"tone\":\"dark\"}").unwrap();
    fake.panes.ask(Order::Look(Pane::Player, dark));
    let said = fake.until("вид", |fake| {
        fake.runs() == 4 && fake.log().ends_with("bye\n")
    });
    assert_eq!(said, [Pressed::Dressed(Pane::Player)]);
    assert!(fake.log().contains("\"tone\":\"dark\""));
}

#[test]
fn without_a_program_every_wish_is_refused_at_once() {
    let nothing = std::env::temp_dir().join("alf-panes-такой-программы-нет");
    for exe in [None, Some(nothing)] {
        let panes = Panes::new(exe, None, None, None);
        panes.open_player(None, "", true);
        let until = Instant::now() + Duration::from_secs(20);
        let said = loop {
            assert!(Instant::now() < until, "ответа нет");
            match take(&panes) {
                Some(said) => break said,
                None => std::thread::sleep(Duration::from_millis(10)),
            }
        };
        assert_eq!(said, Pressed::Failed(None, NO_WINDOWS));
    }
}
