//! Перенос умения между похожими программами: освоенное в одной пробуется первым в другой.
//!
//! Чужой способ разбирается на понятия (что нажать, какое поле заполнить), а путь до узла строится
//! заново по карте этой программы: у одной программы это вкладка и кнопка, у другой меню, но
//! понятие то же. Источники упорядочены по родству программ: чем больше общих понятий и черт, тем
//! раньше способ. Хранилище здесь не трогается: вызывающий отдаёт [`Known`] из книги или банка.

use std::collections::BTreeSet;

use alfred_app_maps::AppMap;

use alfred_desktop::UiRole;

use crate::concept::{Lexicon, find};
use crate::lesson::parse_ways;
use crate::skill::{Trait, traits};
use crate::zero::{FIELDS, chain_ok, plain, steps_to};

/// Освоенный способ чужой программы.
#[derive(Debug, Clone, PartialEq)]
pub struct Known {
    /// Программа, где способ освоен.
    pub app: String,
    /// Строки способа.
    pub way: String,
    /// Оценка освоения.
    pub score: f32,
}

/// Понятия и черты, которые есть в карте.
fn profile(map: &AppMap, lex: &Lexicon) -> (BTreeSet<&'static str>, Vec<Trait>) {
    let concepts = map
        .nodes
        .iter()
        .filter_map(|n| lex.concept_of(&n.name))
        .collect();
    (concepts, traits(map.nodes.iter().map(|n| &*n.name)))
}

fn jaccard<T: Ord>(a: &BTreeSet<T>, b: &BTreeSet<T>) -> f32 {
    let both = a.intersection(b).count();
    let any = a.union(b).count();
    if any == 0 {
        0.0
    } else {
        f32::from(u16::try_from(both).unwrap_or(u16::MAX))
            / f32::from(u16::try_from(any).unwrap_or(u16::MAX))
    }
}

/// Родство двух программ, 0..1: общие понятия весят больше общих черт.
#[must_use]
pub fn kinship(a: &AppMap, b: &AppMap, lex: &Lexicon) -> f32 {
    let ((ca, ta), (cb, tb)) = (profile(a, lex), profile(b, lex));
    let marks =
        |t: Vec<Trait>| -> BTreeSet<String> { t.iter().map(|x| format!("{x:?}")).collect() };
    0.7 * jaccard(&ca, &cb) + 0.3 * jaccard(&marks(ta), &marks(tb))
}

/// Часть способа в понятиях.
enum Part {
    /// Узел понятия; хвост ` = on|off` переключателя.
    Go(&'static str, Option<String>),
    Field(&'static str, String),
    /// Строка, подписи которой проверены по этой карте.
    Raw(String),
}

/// Подписи строки действия: путь `A > B` и хвост `= …`.
fn labels(rest: &str) -> (Vec<&str>, Option<&str>) {
    let (path, tail) = rest
        .split_once(" = ")
        .map_or((rest, None), |(p, t)| (p, Some(t)));
    (path.split(" > ").collect(), tail)
}

/// Все подписи строки есть в этой карте и стоят друг за другом так же, как там.
fn literal(line: &str, here: &AppMap) -> bool {
    let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
    let (path, tail) = labels(rest);
    // Хвост бывает только у переключателя и только «on» или «off».
    if tail.is_some_and(|t| verb != "toggle" || !["on", "off"].contains(&t)) {
        return false;
    }
    let ids: Option<Vec<usize>> = path
        .iter()
        .map(|l| {
            let norm = alfred_desktop::normalize(l);
            here.nodes
                .iter()
                .position(|n| alfred_desktop::normalize(&n.name) == norm && plain(&n.name))
        })
        .collect();
    ids.is_some_and(|ids| {
        let switch = ids
            .last()
            .is_some_and(|&i| here.nodes[i].role == UiRole::CheckBox);
        (tail.is_none() || switch) && chain_ok(here, verb, &ids)
    })
}

/// Подпись `label` лежит на пути к `next` в карте источника: это переход, а не само действие.
fn is_path(src: Option<&AppMap>, label: &str, next: &str) -> bool {
    let Some(src) = src else {
        return false;
    };
    let at = |name: &str| src.nodes.iter().position(|n| &*n.name == name);
    let (Some(l), Some(n)) = (at(label), at(next)) else {
        return false;
    };
    src.trail(n).contains(&l)
}

fn is_act(line: &str) -> bool {
    matches!(
        line.split(' ').next(),
        Some("press" | "toggle" | "menu" | "select")
    )
}

/// Чужой способ в понятиях; `None`: перенос потерял бы смысл. Переходы (раскрыть, вкладка, меню)
/// отбрасываются, только если в карте источника они лежат на пути к следующему нажатию; нажатие без
/// понятия допускается, только если все его подписи есть и стоят так же в этой карте. «select» и
/// хвост ` = …`, который не перенести, дают отказ.
fn abstracted(way: &str, here: &AppMap, src: Option<&AppMap>, lex: &Lexicon) -> Option<Vec<Part>> {
    let lines: Vec<&str> = way.lines().collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
        match verb {
            "select" => return None,
            "press" | "toggle" | "menu" => {
                let (path, tail) = labels(rest);
                let label = path.last().copied()?;
                if let Some(c) = lex.concept_of(label) {
                    let tail = tail.map(str::to_owned);
                    // Хвост бывает только у переключателя.
                    (tail.is_none() || verb == "toggle").then_some(())?;
                    out.push(Part::Go(c, tail));
                    continue;
                }
                let next = lines.get(i + 1).filter(|l| is_act(l));
                let next_label = next.and_then(|n| {
                    labels(n.split_once(' ').map_or("", |x| x.1))
                        .0
                        .last()
                        .copied()
                });
                // Переход лежит на пути к следующему нажатию в карте источника или в этой.
                let moves = next_label
                    .is_some_and(|nl| is_path(src, label, nl) || is_path(Some(here), label, nl));
                if moves && tail.is_none() {
                    continue;
                }
                // Следующее нажатие строится заново по понятию, а этот переход ни одна карта не
                // подтвердила: он удвоил бы путь или был бы выдуман.
                if next_label.is_some_and(|nl| lex.concept_of(nl).is_some()) {
                    return None;
                }
                literal(line, here).then_some(())?;
                out.push(Part::Raw((*line).to_owned()));
            }
            "expand" => {}
            "set" => {
                let (field, value) = rest.split_once(" = ")?;
                out.push(Part::Field(lex.concept_of(field)?, value.to_owned()));
            }
            _ => out.push(Part::Raw((*line).to_owned())),
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Способ в строках этой программы; `None`: нужного узла нет.
fn rebuilt(parts: &[Part], here: &AppMap, lex: &Lexicon) -> Option<String> {
    let mut lines = Vec::new();
    for part in parts {
        match part {
            Part::Raw(l) => lines.push(l.clone()),
            Part::Go(c, tail) => {
                let at = find(here, lex, c, &[])?;
                if !here.trail(at).iter().all(|&i| plain(&here.nodes[i].name)) {
                    return None;
                }
                let mut steps = steps_to(here, at);
                if let Some(t) = tail {
                    // Значение переносится только на переключатель.
                    let last = steps.last_mut().filter(|l| l.starts_with("toggle "))?;
                    *last = format!("{last} = {t}");
                }
                lines.extend(steps);
            }
            Part::Field(c, v) => {
                let at = find(here, lex, c, FIELDS)?;
                plain(&here.nodes[at].name).then_some(())?;
                lines.push(format!("set {} = {v}", here.nodes[at].name));
            }
        }
    }
    Some(lines.join("\n"))
}

/// Способы из других программ для этой (все `known` об одном умении), самые родственные первыми. `map_of` отдаёт карту
/// программы по имени (из хранилища карт); без карты источник идёт последним.
#[must_use]
pub fn transfer_round(
    here: &AppMap,
    known: &[Known],
    map_of: impl Fn(&str) -> Option<AppMap>,
    lex: &Lexicon,
) -> Vec<String> {
    let mut ranked: Vec<(f32, f32, &Known, Option<AppMap>)> = known
        .iter()
        .filter(|k| k.app != here.app.as_str())
        .map(|k| {
            let src = map_of(&k.app);
            let kin = src.as_ref().map_or(0.0, |m| kinship(here, m, lex));
            (kin, k.score, k, src)
        })
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.total_cmp(&a.1)));
    let ways: Vec<String> = ranked
        .iter()
        .filter_map(|(_, _, k, src)| {
            rebuilt(&abstracted(&k.way, here, src.as_ref(), lex)?, here, lex)
        })
        .collect();
    parse_ways(&ways.join("\n---\n")).0
}

#[cfg(test)]
mod tests;
