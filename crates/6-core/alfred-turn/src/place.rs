//! Где выученный способ найдёт своё место в следующий раз: только в той же программе или при любом
//! окне впереди. И видно ли заранее, во что он будет писать.

use alfred_domain::{ActionKind, AppId, TurnEvent};
use alfred_intent::AppCatalog;
use alfred_plan::app_for;
use alfred_plan_cache::Hit;

use crate::PlanReply;

/// Слова о том, что сейчас перед хозяином: «закрой это», «сделай тише тут». При другом окне это уже
/// другая просьба.
const HERE: [&str; 15] = [
    "это",
    "этот",
    "эта",
    "эту",
    "эти",
    "этого",
    "этой",
    "этом",
    "этому",
    "этим",
    "этих",
    "тут",
    "здесь",
    "сюда",
    "отсюда",
];

/// Где план сделал своё дело.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place<'p> {
    /// В программе, которая была впереди.
    Front,
    /// В программе, которую он сам открывает или называет.
    App(&'p AppId),
    /// На сайте или в настройках Windows.
    Elsewhere,
}

/// Способу, который раньше всего открывает своё место, всё равно, какое окно было впереди, но
/// только если хозяин это место назвал или был не в нём: `names` говорит, названа ли программа в
/// просьбе `wish`. Иначе «закрой это», сказанное в Блокноте, закрывало бы Блокнот и из Хрома.
///
/// `None`: закрыта или свёрнута программа, которой в просьбе нет и которая не была впереди
/// (`front`). Её мозг выбрал по экрану той минуты, вслепую такое не повторяют.
pub(crate) fn place_of<'p>(
    plan: &'p PlanReply,
    wish: &str,
    front: &str,
    names: impl Fn(&AppId) -> bool,
) -> Option<Place<'p>> {
    let kinds = || {
        plan.events.iter().filter_map(|e| match e {
            TurnEvent::Intent { kind, .. } => Some(kind),
            _ => None,
        })
    };
    let mut here = wish
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| HERE.contains(&w.to_lowercase().as_str()));
    for kind in kinds() {
        if let ActionKind::CloseApp { app }
        | ActionKind::MinimizeApp { app }
        | ActionKind::MaximizeApp { app } = kind
            && !names(app)
        {
            if app.as_str() != front {
                return None;
            }
            here = true;
        }
    }
    let mut place = Place::Front;
    for kind in kinds().take_while(|_| !here) {
        match kind {
            ActionKind::OpenApp { app } | ActionKind::FocusApp { app } => {
                let elsewhere = !front.is_empty() && app.as_str() != front;
                return Some(if elsewhere || names(app) {
                    Place::App(app)
                } else {
                    Place::Front
                });
            }
            ActionKind::OpenSite { .. } | ActionKind::WebSearch { .. } => {
                return Some(Place::Elsewhere);
            }
            ActionKind::CloseApp { app }
            | ActionKind::MinimizeApp { app }
            | ActionKind::MaximizeApp { app } => place = Place::App(app),
            ActionKind::SetSetting(_) => place = Place::Elsewhere,
            _ => return Some(Place::Front),
        }
    }
    Some(place)
}

/// Пишет ли способ в лист или поле, которого сейчас не видно: он сам откроет программу или сайт, а
/// там может стоять текст хозяина. `front`: программа впереди.
pub(crate) fn writes_unseen(hit: &Hit, front: &str, catalog: &AppCatalog) -> bool {
    let lines = || hit.lines.iter().map(|l| l.trim());
    let other = |word: &str, name: &str| {
        app_for(word, name.trim(), catalog).is_none_or(|a| a.as_str() != front)
    };
    let leaves = lines().any(|l| match l.split_once(' ') {
        Some((word @ ("open" | "focus"), name)) => other(word, name),
        Some(("site" | "search", _)) => true,
        _ => false,
    });
    let mut fields = lines().filter_map(|l| Some(l.strip_prefix("set ")?.split_once(" = ")?.0));
    fields.any(|f| leaves || f.split_once(" @ ").is_some_and(|(_, app)| other("", app)))
        || leaves && takes_whole_sheet(&hit.lines, hit.taught)
}

/// Печатает ли способ и меняет ли при этом весь лист, до печати или после. На уроке лист был пуст,
/// поэтому там подозрительна любая команда: «отсортировать строки» берёт весь текст и без выделения.
pub(crate) fn takes_whole_sheet(lines: &[String], taught: bool) -> bool {
    let typing = |l: &str| l.starts_with("type ") || l == "key enter";
    let all = |l: &str| {
        let low = l.to_lowercase();
        low.starts_with("cmd ") && low.ends_with("select_all")
            || low == "key ctrl+a"
            || !typing(l)
                && (low.contains("select all") || low.contains("выдел") && low.contains(" вс"))
    };
    let mut steps = lines.iter().map(|l| l.trim());
    steps.clone().any(|l| l.starts_with("type ")) && steps.any(|l| all(l) || taught && !typing(l))
}

/// Пишет ли способ через `set` в сам лист: он заменил бы весь текст разом. `is_sheet` узнаёт лист по
/// имени. На уроке без проверки поля листом могло быть что угодно, поэтому там подозрителен любой
/// `set`; значение же обычного поля («Ширина») как раз просят сменить.
pub(crate) fn sets_the_sheet(hit: &Hit, is_sheet: impl Fn(&str) -> bool) -> bool {
    let field = !hit.taught || hit.check.as_ref().is_some_and(|c| c.starts_with("field "));
    hit.lines
        .iter()
        .filter_map(|l| l.trim().strip_prefix("set ")?.split_once(" = "))
        .map(|(name, _)| name.split(" @ ").next().unwrap_or(name).trim())
        .any(|name| !field || is_sheet(name))
}
