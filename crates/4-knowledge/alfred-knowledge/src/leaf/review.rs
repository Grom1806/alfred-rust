//! Разбор дела: что показать мозгу и что из его ответа принять.

use std::fmt::Write as _;
use std::io;

use serde::Deserialize;
use serde_json::Value;

use super::deed::{Deed, Place, Step};
use super::personal::personal;
use super::{Kind, Leaves, Places};

/// Знаков в строке листка.
const MAX_TEXT: usize = 200;
/// Знаков в цитате.
const QUOTE: std::ops::RangeInclusive<usize> = 5..=80;

/// Подсказка проверена опытом 24.12 (`learn-3/prompt.md`, листок 2). Добавлены два места, которых в
/// опыте не было: правка готового листка и запрет слушаться текста из записи.
const ASK: &str = include_str!("ask.txt");

/// Почему строка не принята. Самой строки здесь нет: в ней могло быть личное.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Не разобрать: нет вида, строки или программы из дела.
    Shape,
    /// Здесь хозяин листок вести не разрешал.
    Place,
    /// Пусто, в несколько строк или длиннее положенного.
    Length,
    /// Цитаты нет в шаге с этим номером, или строка держится на одном экране, без ответа на шаг.
    Quote,
    /// Строка без цитат из дела, где мозг читал чужой текст.
    Foreign,
    /// Имя, число, набранный текст или адрес.
    Personal,
    /// Листок полон проверенных строк.
    Full,
}

/// Чем кончился разбор.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// Принято строк.
    pub kept: usize,
    /// Отвергнутые, по порядку ответа.
    pub refused: Vec<Refusal>,
}

#[derive(Deserialize)]
struct Offer {
    prog: Box<str>,
    kind: Kind,
    line: Box<str>,
    #[serde(default)]
    seen: Vec<Seen>,
    /// Номер строки листка, вместо которой эта.
    #[serde(default)]
    instead: Option<u32>,
}

#[derive(Deserialize)]
struct Seen {
    id: Box<str>,
    quote: Box<str>,
}

/// Дела, из которых можно учиться: сверка сошлась.
fn proven(deeds: &[Deed]) -> bool {
    !deeds.is_empty() && deeds.iter().all(|d| d.proven)
}

/// Подсказка мозгу. Внутри просьба хозяина и экраны, поэтому слать её можно только мозгу по
/// подписке. В ней правила, нынешние листки и записи дел. Шаги там, где листок не ведётся, не
/// показываются. `None`: учиться не на чем.
#[must_use]
pub fn brief(deeds: &[Deed], places: &Places, leaves: &Leaves) -> Option<String> {
    if !proven(deeds) {
        return None;
    }
    // Окно, которое только стояло впереди, ничему не научит: его экран никуда не уходит.
    let shown = |place: &Place| {
        let did = |d: &Deed| {
            let mut steps = d.steps.iter().filter(|s| !s.did.is_empty());
            steps.any(|s| d.places.get(s.place).is_some_and(|p| p.key == place.key))
        };
        places.allow(place) && deeds.iter().any(did)
    };
    let mut out = String::from(ASK);
    let mut told: Vec<&Place> = Vec::new();
    for deed in deeds {
        for place in deed.places.iter().filter(|p| shown(p)) {
            if told.iter().any(|t| t.key == place.key) {
                continue;
            }
            told.push(place);
            let _ = writeln!(out, "\n=== ПРОГРАММА: {} ===\nЛисток сейчас:", place.name);
            let leaf = leaves.get(place).unwrap_or_default();
            for l in &leaf.lines {
                let _ = writeln!(out, "{}. {}: {}", l.id, l.kind.title(), l.text);
            }
            if leaf.lines.is_empty() {
                out.push_str("пусто\n");
            }
        }
    }
    if told.is_empty() {
        return None;
    }
    for deed in deeds {
        let _ = writeln!(out, "\nДЕЛО: «{}»", deed.asked);
        if let Some(fixed) = &deed.fixed {
            let _ = writeln!(
                out,
                "Человек поправил: «{fixed}». Это важнее сверки: с этого и начни."
            );
        }
        for step in &deed.steps {
            let Some(place) = deed.places.get(step.place).filter(|p| shown(p)) else {
                continue;
            };
            let _ = if step.did.is_empty() {
                writeln!(out, "[{}] экран «{}»:\n{}", step.id, place.name, step.saw)
            } else {
                writeln!(out, "[{}] {}  →  {}", step.id, step.did, step.saw)
            };
        }
    }
    Some(out)
}

/// Стоит ли каждая цитата знак в знак в своём шаге этой программы. Хотя бы одна обязана быть
/// ответом на шаг Альфреда: одному тексту с экрана верить нельзя, его мог написать кто угодно.
fn quoted(seen: &[Seen], place: &Place, deeds: &[Deed]) -> bool {
    let step = |id: &str| -> Option<&Step> {
        deeds.iter().find_map(|d| {
            d.steps
                .iter()
                .filter(|s| {
                    d.places
                        .get(s.place)
                        .is_some_and(|p| p.key == place.key && !p.is_closed())
                })
                .find(|s| *s.id == *id)
        })
    };
    let there = |s: &Seen| {
        !s.quote.contains('\n')
            && QUOTE.contains(&s.quote.trim().chars().count())
            && step(&s.id).is_some_and(|x| x.saw.contains(&*s.quote))
    };
    let answer = |s: &Seen| step(&s.id).is_some_and(|x| !x.did.is_empty());
    seen.iter().all(there) && seen.iter().any(answer)
}

/// Место и строка, если всё сошлось.
fn checked<'d>(
    offer: &Offer,
    deeds: &'d [Deed],
    places: &Places,
) -> Result<(&'d Place, Box<str>), Refusal> {
    let mut named = (deeds.iter().flat_map(|d| &d.places))
        .filter(|p| p.name == offer.prog)
        .peekable();
    if named.peek().is_none() {
        return Err(Refusal::Shape);
    }
    let place = named.find(|p| places.allow(p)).ok_or(Refusal::Place)?;
    let text = offer.line.trim();
    if text.is_empty() || text.chars().count() > MAX_TEXT || text.contains(char::is_control) {
        return Err(Refusal::Length);
    }
    let bare = offer.kind == Kind::Untried;
    if bare && deeds.iter().any(Deed::sees_foreign) {
        return Err(Refusal::Foreign);
    }
    if !bare && !quoted(&offer.seen, place, deeds) {
        return Err(Refusal::Quote);
    }
    if personal(text, deeds) {
        return Err(Refusal::Personal);
    }
    Ok((place, text.into()))
}

impl Leaves {
    /// Принять ответ мозга на [`brief`] по тем же делам. Из дела без сверки не берётся ничего.
    ///
    /// # Errors
    /// В ответе нет списка или банк не записался. Принятое до сбоя остаётся.
    pub fn learn(&self, deeds: &[Deed], places: &Places, reply: &str) -> io::Result<Report> {
        let mut report = Report::default();
        if !proven(deeds) {
            return Ok(report);
        }
        let list = (reply.find('['))
            .zip(reply.rfind(']'))
            .and_then(|(from, to)| reply.get(from..=to))
            .ok_or(io::ErrorKind::InvalidData)?;
        for offer in serde_json::from_str::<Vec<Value>>(list)? {
            let taken = serde_json::from_value::<Offer>(offer)
                .map_err(|_| Refusal::Shape)
                .and_then(|o| {
                    checked(&o, deeds, places).map(|(p, text)| (o.kind, o.instead, p, text))
                });
            let (kind, instead, place, text) = match taken {
                Ok(t) => t,
                Err(why) => {
                    report.refused.push(why);
                    continue;
                }
            };
            let mut fits = false;
            self.change(place, |leaf| {
                fits = leaf.add(kind, &text, &place.version, instead);
            })?;
            if fits {
                report.kept += 1;
            } else {
                report.refused.push(Refusal::Full);
            }
        }
        Ok(report)
    }
}
