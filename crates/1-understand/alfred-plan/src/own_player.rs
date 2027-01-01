//! Строка `player open|close|play …`: свой плеер Альфреда. Паузой и перемоткой ведает `set player`:
//! она одна на все плееры.

use alfred_domain::{ActionKind, PlayerOp, PlayerTurn, Shelf, Target};

use crate::line::{PlanLine, split_word};

const SHELVES: [(&str, Shelf); 5] = [
    ("nasheeds", Shelf::Nasheeds),
    ("quran", Shelf::Quran),
    ("lectures", Shelf::Lectures),
    ("starred", Shelf::Starred),
    ("mine", Shelf::Mine),
];

/// `player open [<полка>]`, `player play [<полка>|<слова названия>]`, `player close` и то, что крутит
/// открытый плеер, см. [`turn`]. `None`: строка не о плеере.
pub(crate) fn player_line(word: &str, rest: &str) -> Option<PlanLine> {
    if !word.eq_ignore_ascii_case("player") {
        return None;
    }
    let (verb, what) = split_word(rest.trim());
    let mut shelves = SHELVES.iter();
    let shelf = shelves.find(|(name, _)| what.eq_ignore_ascii_case(name));
    let shelf = shelf.map(|(_, shelf)| *shelf);
    let is_known = what.is_empty() || shelf.is_some();
    let is = |name: &str| verb.eq_ignore_ascii_case(name);
    let op = if is("open") && is_known {
        PlayerOp::Open(shelf)
    } else if is("play") && is_known {
        PlayerOp::Play(shelf)
    } else if is("play") {
        PlayerOp::Find(Target::new(what))
    } else if is("close") && what.is_empty() {
        PlayerOp::Close
    } else if let Some(turn) = turn(&verb.to_ascii_lowercase(), &what.to_ascii_lowercase()) {
        PlayerOp::Turn(turn)
    } else {
        return Some(PlanLine::Unknown);
    };
    Some(PlanLine::Act(ActionKind::OwnPlayer { op }))
}

/// `star`, `unstar`, `speed 1.5`, `volume 40`, `sleep <минуты>|end|off`.
fn turn(verb: &str, what: &str) -> Option<PlayerTurn> {
    Some(match (verb, what) {
        ("star", "") => PlayerTurn::Star(true),
        ("unstar", "") => PlayerTurn::Star(false),
        ("speed", _) => {
            let speed = hundredths(what)?;
            // «150%» это та же скорость, что 1.5.
            let percent = if speed > 1000 { speed / 100 } else { speed };
            PlayerTurn::Speed(u16::try_from(percent.clamp(50, 200)).ok()?)
        }
        ("volume", _) => {
            let percent = (hundredths(what)? / 100).min(100);
            PlayerTurn::Volume(u8::try_from(percent).ok()?)
        }
        ("sleep", "end") => PlayerTurn::SleepAtEnd,
        ("sleep", "off") => PlayerTurn::StayAwake,
        ("sleep", _) => {
            let minutes = (hundredths(what)? / 100).clamp(1, 720);
            PlayerTurn::Sleep(u16::try_from(minutes).ok()?)
        }
        _ => return None,
    })
}

/// «1.25», «1,5x» и «40%» в сотых долях.
fn hundredths(what: &str) -> Option<u32> {
    let what = what.trim_end_matches(['%', 'x']).trim_end();
    let (whole, part) = what.split_once(['.', ',']).unwrap_or((what, ""));
    let part: String = part.chars().chain("00".chars()).take(2).collect();
    let whole: u32 = whole.parse().ok()?;
    whole.checked_mul(100)?.checked_add(part.parse().ok()?)
}

#[cfg(test)]
mod tests {
    use alfred_intent::AppCatalog;

    use super::*;
    use crate::parse_line;

    #[test]
    fn the_player_line_names_a_shelf_or_a_record() {
        let catalog = AppCatalog::builtin();
        let act = |op| PlanLine::Act(ActionKind::OwnPlayer { op });
        let find = PlayerOp::Find(Target::new("о терпении"));
        for (line, want) in [
            ("player open", act(PlayerOp::Open(None))),
            ("player play", act(PlayerOp::Play(None))),
            ("player play Quran", act(PlayerOp::Play(Some(Shelf::Quran)))),
            ("player play о терпении", act(find)),
            ("player close", act(PlayerOp::Close)),
            ("player star", act(PlayerOp::Turn(PlayerTurn::Star(true)))),
            (
                "player speed 1,25",
                act(PlayerOp::Turn(PlayerTurn::Speed(125))),
            ),
            (
                "player volume 40%",
                act(PlayerOp::Turn(PlayerTurn::Volume(40))),
            ),
            (
                "player sleep 10",
                act(PlayerOp::Turn(PlayerTurn::Sleep(10))),
            ),
            (
                "player sleep end",
                act(PlayerOp::Turn(PlayerTurn::SleepAtEnd)),
            ),
            ("player sleep well", PlanLine::Unknown),
            ("player", PlanLine::Unknown),
            ("player close now", PlanLine::Unknown),
        ] {
            assert_eq!(parse_line(line, &catalog), want, "{line}");
        }
    }
}
