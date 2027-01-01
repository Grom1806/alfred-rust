//! Строка `window …` о своих окнах Альфреда: собрать из частей, показать прежнее, закрыть, сменить
//! вид. Описание и вид это JSON, и разбирает их само окно: чего оно не поймёт, вернётся мозгу.

use alfred_domain::{ActionKind, Pane, PaneOp, Target};

use crate::line::{PlanLine, split_word};

/// Фрагмент системного промпта для мозга, рядом с которым есть окна Альфреда. Уходит с каждой просьбой,
/// поэтому короткий: что делают в открытом окне, рассказывает [`WINDOW_DEEDS`].
pub const WINDOW_PROTOCOL: &str = r#"
Your own windows. The owner wants a window, list, note, table, chart, remote or timer: build it yourself, no program or file.
window {"name":"Покупки","blocks":[parts, top to bottom]} - all in this one line
Parts: {"head":""} {"text":""} {"note":"he edits it"} {"list":["хлеб",{"name":"сыр","done":true}]} {"timer":{"name":"Чай","secs":600,"go":true}} {"watch":"name"} {"clock":true} {"count":{"name":"Подходы","at":0,"goal":5}} {"number":{"name":"","at":"8432","note":""}} {"bars":[["Пн",3]]} {"table":{"head":[""],"rows":[[""]]}} {"buttons":[{"name":"Пауза","say":"пауза"}]} {"slider":{"name":"","low":0,"high":100,"at":40,"say":"громкость {}"}} {"choice":{"name":"","of":["S","M"],"say":"размер {}"}} {"picture":[".#o","r#."]} (# ink, o pale, r red) {"row":[parts side by side]}
`say`: a request to you in his words, pressing runs it.
The same name changes that window: send all its parts again; `look <its name>` shows what is in it now.
window do <name|player|last> {"tick":"хлеб"} - press, write, start, move, as by his hand
window show <name|mine|player>; window close <name|mine|player|last|all>; mine: his name, address, phone, mail, he fills it himself
window look <name|player|last> {"tone":"light|dark|color","light":0-1,"hue":0-360 (OKLCH, blue 262),"rich":0-2,"live":accent hue,"grain":0.6-1.3,"shape":"round|square|diamond","text":0.9-1.2}, player also "face":"coil|wave|dunes|field","lay":"left|right|top|only","wide":0.7-1.3,"hide":["name","time","hops","star","speed","volume","sleep","list"]; or `usual`
player star|unstar|speed <0.5-2>|volume <0-100>|sleep <minutes>|sleep end|sleep off - while it is open
Few parts, the main first, true content; in his lists only what he named. "Any window": choose one, do not ask."#;

/// Чем мозг достаёт до открытого окна Альфреда. Нужно, только пока такое окно есть, и стоит рядом с
/// рассказом о нём.
pub const WINDOW_DEEDS: &str = r#"Do in them what his hand would, one line: window do <name|player|last> {"tick":"хлеб","add":["сыр"]}
Inside: press, tick, untick, remove "its name"; add; write (a new text); clear; back (undo); go true|false (timer, watch, player); reset; set "5 min"|7|"M"; by "1 min"|-1; scroll up|down|top|bottom; of: which part, if several. Player: press a row, a section, "next".
The window itself: front, low, pin true|false; size more|less|full|usual; move left|right|top|bottom|center|"top right"|"other screen".
last: the one he dealt with last; other names only from above. `press`, `click`, `scroll`, keys, `window left` reach programs, never these windows; `window do` never presses in a program.
"#;

/// `window {…}`, `window show|close|look <имя>`. Место окна впереди читает `window_line`.
pub(crate) fn own_window_line(rest: &str) -> PlanLine {
    let act = |op| PlanLine::Act(ActionKind::OwnWindow { op: Box::new(op) });
    if rest.starts_with('{') {
        return act(PaneOp::Build(Target::new(rest)));
    }
    let (verb, what) = split_word(rest);
    let is = |name: &str| verb.eq_ignore_ascii_case(name);
    if is("show") && !what.is_empty() {
        return act(PaneOp::Show(pane(what)));
    }
    if is("close") && what.eq_ignore_ascii_case("all") {
        return act(PaneOp::Close(None));
    }
    if is("close") {
        return act(PaneOp::Close(Some(pane(what))));
    }
    if is("do") {
        let at = what.find('{').unwrap_or(what.len());
        let (name, deeds) = what.split_at(at);
        if deeds.is_empty() {
            return PlanLine::Unknown;
        }
        return act(PaneOp::Do(pane(name), Target::new(deeds)));
    }
    if is("look") {
        let at = what.find('{').unwrap_or(what.len());
        let (name, view) = what.split_at(at);
        if !view.is_empty() {
            return act(PaneOp::Dress(pane(name), Some(Target::new(view))));
        }
        // «Проверь, что играет»: `window look player` значило «посмотри на плеер», а сбрасывало вид.
        return match name.trim_end().rsplit_once(' ') {
            Some((name, last)) if last.eq_ignore_ascii_case("usual") => {
                act(PaneOp::Dress(pane(name), None))
            }
            _ if what.is_empty() => PlanLine::Unknown,
            _ => PlanLine::Look(what.into()),
        };
    }
    PlanLine::Unknown
}

/// Какое окно назвал мозг. Без имени это последнее открытое.
fn pane(name: &str) -> Pane {
    let name = name.trim_matches(|c: char| c.is_whitespace() || "\"'«»`<>".contains(c));
    let is = |known: &str| name.eq_ignore_ascii_case(known);
    if name.is_empty() || is("last") {
        Pane::Last
    } else if is("player") {
        Pane::Player
    } else if is("mine") {
        Pane::Mine
    } else {
        Pane::Own(Target::new(name))
    }
}

#[cfg(test)]
mod tests {
    use alfred_domain::FrontOp;
    use alfred_intent::AppCatalog;

    use super::*;
    use crate::parse_line;

    #[test]
    fn the_window_line_builds_shows_closes_and_dresses() {
        let catalog = AppCatalog::builtin();
        let act = |op| PlanLine::Act(ActionKind::OwnWindow { op: Box::new(op) });
        let own = |name: &str| Pane::Own(Target::new(name));
        let plan = r#"{"name":"Покупки","blocks":[{"list":["хлеб"]}]}"#;
        let dark = Some(Target::new(r#"{"tone":"dark"}"#));
        let deeds = r#"{"tick":"хлеб","size":"more"}"#;
        for (line, want) in [
            (
                format!("window {plan}"),
                act(PaneOp::Build(Target::new(plan))),
            ),
            (
                "window show «Покупки»".to_owned(),
                act(PaneOp::Show(own("Покупки"))),
            ),
            ("window show mine".to_owned(), act(PaneOp::Show(Pane::Mine))),
            (
                "window close Список покупок".to_owned(),
                act(PaneOp::Close(Some(own("Список покупок")))),
            ),
            ("window close all".to_owned(), act(PaneOp::Close(None))),
            (
                r#"window do «Покупки» {"tick":"хлеб","size":"more"}"#.to_owned(),
                act(PaneOp::Do(own("Покупки"), Target::new(deeds))),
            ),
            (
                format!("window do last {deeds}"),
                act(PaneOp::Do(Pane::Last, Target::new(deeds))),
            ),
            (
                format!("window do player {deeds}"),
                act(PaneOp::Do(Pane::Player, Target::new(deeds))),
            ),
            // Что сделать, не сказано.
            ("window do Покупки".to_owned(), PlanLine::Unknown),
            (
                r#"window look player {"tone":"dark"}"#.to_owned(),
                act(PaneOp::Dress(Pane::Player, dark)),
            ),
            (
                "window look Список покупок usual".to_owned(),
                act(PaneOp::Dress(own("Список покупок"), None)),
            ),
            (
                "window look player".to_owned(),
                PlanLine::Look("player".into()),
            ),
            ("window look".to_owned(), PlanLine::Unknown),
            ("window show".to_owned(), PlanLine::Unknown),
            ("window dance".to_owned(), PlanLine::Unknown),
            // Окно впереди двигается как прежде.
            (
                "window left".to_owned(),
                PlanLine::Act(ActionKind::FrontWindow { op: FrontOp::Left }),
            ),
        ] {
            assert_eq!(parse_line(&line, &catalog), want, "{line}");
        }
    }

    /// Первое мозг читает с каждой просьбой, второе рядом с экраном, пока его окна открыты.
    #[test]
    fn what_the_brain_reads_about_windows_stays_short() {
        assert!(WINDOW_PROTOCOL.len() <= 1800, "{}", WINDOW_PROTOCOL.len());
        assert!(WINDOW_DEEDS.len() <= 700, "{}", WINDOW_DEEDS.len());
        for text in [WINDOW_PROTOCOL, WINDOW_DEEDS] {
            assert!(text.contains("window do <name|player|last> {"));
        }
    }
}
