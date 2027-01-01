//! Проверка `--real` для окон Альфреда: настоящая `alfred-matter.exe` рядом с этой программой
//! собирает окно, отмечает в нём строку и открывает плеер.
//!
//! Память окон и папка плеера здесь свои, временные: окна и записи хозяина не читаются и не
//! меняются. Плеер только открывается, звука нет.

use std::path::Path;
use std::time::Duration;

use alfred_domain::{Pane, PaneOp, PlayerOp, Target};
use alfred_turn::{OwnPlayer, OwnWindows, Played, Shown};

use super::{Report, lab};
use crate::speech::face::beside;
use crate::speech::panes::Panes;

/// Столько же ждут руки, см. `PATIENCE` в `alfred_exec`.
const PATIENCE: Duration = Duration::from_secs(4);

pub(super) fn check(r: &mut Report) {
    const OWN: &str = "real: своё окно собрать, отметить в нём и закрыть";
    const PLAYER: &str = "real: плеер открыть и закрыть, без звука";
    if beside().is_none() {
        r.skip(OWN, "рядом нет alfred-matter.exe");
        return;
    }
    let place = match lab::fresh_root() {
        Ok(place) => place,
        Err(why) => return r.check(OWN, || Err(why)),
    };
    let panes = Panes::new(beside(), Some(&place), Some(&place), None);
    r.check(OWN, || own(&panes));
    r.check(PLAYER, || player(&panes));
    drop(panes);
    leave(&place);
}

fn own(panes: &Panes) -> Result<(), String> {
    let run = |op| OwnWindows::run(panes, &op, PATIENCE);
    let plan =
        r#"{"name":"Проверка","blocks":[{"list":["первое","второе"]},{"timer":{"secs":60}}]}"#;
    match run(PaneOp::Build(Target::new(plan))) {
        Shown::Built(built) if built.skipped.is_empty() => {}
        other => return Err(format!("не собралось: {other:?}")),
    }
    let ticked = run(PaneOp::Do(Pane::Last, Target::new(r#"{"tick":"второе"}"#)));
    if !matches!(&ticked, Shown::Did(did) if did.changed && did.missed.is_empty()) {
        return Err(format!("строка не отмечена: {ticked:?}"));
    }
    match run(PaneOp::Close(Some(Pane::Last))) {
        Shown::Closed => Ok(()),
        other => Err(format!("не закрылось: {other:?}")),
    }
}

fn player(panes: &Panes) -> Result<(), String> {
    for (op, want) in [
        (PlayerOp::Open(None), Played::Opened),
        (PlayerOp::Close, Played::Closed),
    ] {
        let got = OwnPlayer::run(panes, &op, PATIENCE);
        if got != want {
            return Err(format!("{op:?}: {got:?}"));
        }
    }
    Ok(())
}

/// Убрать за собой. Процесс окон в это время дописывает, где они стояли, и держит свою папку.
fn leave(place: &Path) {
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(100));
        if std::fs::remove_dir_all(place).is_ok() {
            break;
        }
    }
}
