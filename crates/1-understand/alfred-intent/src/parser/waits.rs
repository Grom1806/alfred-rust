//! Поручения с ожиданием: «скажи, когда скачается», «когда закончится установка, открой
//! программу», «сообщи, если закроется Excel», «через 10 минут закрой блокнот», «чего ты ждёшь?».
//!
//! Условие и дело разбираются порознь. Дело — обычная просьба: её понимает тот же разбор, и
//! берётся только то, что не зависит от окна впереди: к сроку впереди будет уже другое. Условие
//! или дело неясны — решает мозг; дело без условия здесь никогда не исполняется.

use alfred_domain::{
    ActionKind, Reversibility, SystemOp, Target, WaitOp, WaitPlan, WaitThen, WaitUntil,
};

use super::Parser;
use super::world::{clock_time, duration};
use crate::Parsed;
use crate::compound::{is_known_verb, split_with};
use crate::normalize::{eq_fold, trim_edges};
use crate::spoken;
use about::{calls_off_power, reminder_off};
pub use chat_report::{ReportOff, report_wish};
use words::{
    ALL_WORDS, CLOSED, DOWNLOAD_NOUN, DOWNLOADED, ENDS, FILE_WORDS, FILLER, INSTALL_NOUN,
    INSTALLED, MAX_STEPS, MAX_WORDS, NOT_PROGRAMS, OPENED, TELL_FILLER, THAT, is_tell, joined,
};
pub(super) use words::{TELL, WHEN, Word, any, at, index, starts_deed};

/// Что вышло из фразы.
pub(super) enum Waiting<'a> {
    /// Фраза не об ожидании.
    Absent,
    /// Об ожидании, но неясно каком: только мозг.
    Unclear,
    /// Понятно.
    Found(Parsed<'a>),
}

fn found(op: WaitOp, tail: Option<&str>) -> Waiting<'_> {
    Waiting::Found(Parsed {
        kind: ActionKind::Wait { op: Box::new(op) },
        tail,
        confidence: 1.0,
    })
}

impl Parser {
    /// Разобрать фразу об ожидании целиком (условие относится ко всему делу, поэтому на части по
    /// « и » она раньше не делится).
    pub(super) fn waiting<'a>(&mut self, text: &'a str) -> Waiting<'a> {
        let words = index(text);
        if words.is_empty() {
            return Waiting::Absent;
        }
        if calls_off_power(&words) {
            return Waiting::Found(Parsed {
                kind: ActionKind::System {
                    op: SystemOp::AbortShutdown,
                },
                tail: None,
                confidence: 1.0,
            });
        }
        if words.len() <= MAX_WORDS {
            if let Some(pick) = reminder_off(&words) {
                return found(WaitOp::Cancel(pick), None);
            }
            if let Some(op) = planned::asked(text, &words) {
                return found(op, None);
            }
            match self.chat_report(text, &words) {
                Waiting::Absent => {}
                report => return report,
            }
            if let Some(op) = self.about_waits(&words) {
                return op.map_or(Waiting::Unclear, |op| found(op, None));
            }
            if let Some(plan) = self.on_a_day(text, &words) {
                return plan.map_or(Waiting::Unclear, |plan| found(WaitOp::Start(plan), None));
            }
            if let Some(plan) = self.at_a_time(text, &words) {
                return found(WaitOp::Start(plan), None);
            }
        }
        let Some((when, len)) = (0..words.len()).find_map(|i| {
            let p = WHEN.iter().find(|p| at(&words[i..], p))?;
            Some((i, p.len()))
        }) else {
            return Waiting::Absent;
        };
        let start = (0..when)
            .find(|&i| any(&words[i], TELL) || starts_deed(&words, i))
            .unwrap_or(when);
        let leads = start == when;
        // «Найди, когда родился Пушкин», «запомни, если …»: слово о времени внутри чужого текста.
        if words.len() > MAX_WORDS {
            return if leads {
                Waiting::Unclear
            } else {
                Waiting::Absent
            };
        }
        // «Открой блокнот и скажи, когда …» — две просьбы. А «закрой блокнот и открой телеграм,
        // когда …» ждёт целиком: раньше срока лучше не делать ничего.
        if !leads && let Some((now, later)) = first_goes_now(text, &words[..when]) {
            return match self.parse_clause(now) {
                Some(p) if p.tail.is_none() => Waiting::Found(Parsed {
                    tail: Some(later),
                    ..p
                }),
                _ => Waiting::Unclear,
            };
        }
        let after = &words[when + len..];
        let plan = if leads {
            // Дело идёт после условия и начинается с глагола; «то» между ними не слово условия.
            (0..after.len())
                .find(|&i| starts_deed(after, i))
                .and_then(|i| {
                    let cond = &after[..i];
                    let cond = cond
                        .split_last()
                        .filter(|(w, _)| any(w, &["то", "тогда", "и"]))
                        .map_or(cond, |(_, c)| c);
                    let until = self.condition(cond)?;
                    self.plan(until, &text[after[i].from..])
                })
        } else {
            self.condition(after).and_then(|until| {
                let deed = trim_edges(&text[words[start].from..words[when].from]);
                self.plan(until, deed)
            })
        };
        if let Some(mut plan) = plan {
            // Выключение посреди второй загрузки оборвало бы её: ждём все.
            if let (WaitUntil::Downloaded { all }, Some(WaitThen::Power { .. })) =
                (&mut plan.until, &plan.then)
            {
                *all = true;
            }
            return found(WaitOp::Start(plan), None);
        }
        if leads || is_tell(&words[start]) && self.condition(after).is_some() {
            return Waiting::Unclear;
        }
        // «Открой телеграм, когда я вернусь»: условие непонятно, но исполнять сразу нельзя.
        if any(
            &words[start],
            &["открой", "закрой", "запусти", "выключи", "включи", "сверни"],
        ) {
            return Waiting::Unclear;
        }
        Waiting::Absent
    }

    /// Условие словами после «когда». `None` — неясно.
    fn condition(&mut self, words: &[Word<'_>]) -> Option<WaitUntil> {
        if words.iter().any(|w| any(w, &["не", "ли", "или"])) {
            return None;
        }
        let rest = |skip: &[&[&str]]| -> Vec<&Word<'_>> {
            words
                .iter()
                .filter(|w| !any(w, FILLER) && !skip.iter().any(|l| any(w, l)))
                .collect()
        };
        let has = |list: &[&str]| words.iter().any(|w| any(w, list));
        let ends = has(ENDS);
        let all = has(ALL_WORDS);
        if has(DOWNLOADED) || (ends && has(DOWNLOAD_NOUN)) {
            let left = rest(&[DOWNLOADED, ENDS, DOWNLOAD_NOUN, FILE_WORDS, ALL_WORDS]);
            // «Загрузки закончатся», «файлы скачаются»: все, а не первая.
            let many = has(&["загрузки", "файлы", "скачаются", "докачаются", "догрузятся"]);
            return left
                .is_empty()
                .then_some(WaitUntil::Downloaded { all: all || many });
        }
        if has(INSTALLED) || (ends && has(INSTALL_NOUN)) {
            let left = rest(&[INSTALLED, ENDS, INSTALL_NOUN]);
            let program = !left
                .iter()
                .any(|w| NOT_PROGRAMS.iter().any(|p| w.folded.starts_with(p)));
            return (program && left.len() <= 3).then(|| WaitUntil::Installed {
                name: Target::new(&joined(&left)),
            });
        }
        let closed = has(CLOSED);
        if closed || has(OPENED) {
            let left = rest(&[CLOSED, OPENED]);
            let name = joined(&left);
            let app = self.resolve_app(&name)?;
            let name = Target::new(&name);
            return Some(if closed {
                WaitUntil::Closed { app, name }
            } else {
                WaitUntil::Opened { app, name }
            });
        }
        // «Когда пройдёт 10 минут», «когда будет восемь вечера».
        let said: Vec<&str> = words.iter().map(|w| w.said).collect();
        if any(words.first()?, &["пройдет", "пройдут"]) {
            let (secs, from, to) = duration(&said[1..])?;
            return (from == 0 && to + 1 == said.len()).then_some(WaitUntil::After { secs });
        }
        if any(words.first()?, &["будет", "наступит", "настанет"]) {
            let mut clock = vec!["в"];
            clock.extend(&said[1..]);
            let t = clock_time(&clock)?;
            return (t.cut.len() == clock.len()).then_some(WaitUntil::At {
                minute: t.minute,
                either_half: t.either_half,
                tomorrow: t.tomorrow,
            });
        }
        None
    }

    /// Дело словами хозяина: сказать, сделать или и то и другое.
    fn plan(&mut self, until: WaitUntil, deed: &str) -> Option<WaitPlan> {
        let words = index(deed);
        let first = words.first()?;
        let tells = is_tell(first) || at(&words, &["дай", "знать"]);
        if !tells {
            let then = self.deed(&until, deed)?;
            return Some(WaitPlan {
                until,
                say: None,
                then: Some(then),
            });
        }
        let mut i = 1;
        while words.get(i).is_some_and(|w| any(w, TELL_FILLER)) {
            i += 1;
        }
        let Some(next) = words.get(i) else {
            return Some(WaitPlan {
                until,
                say: Some(Target::new("")),
                then: None,
            });
        };
        // «Скажи и открой телеграм».
        if any(next, &["и", "а", "потом"]) {
            let then = words[i..].iter().find(|w| !any(w, &["и", "а", "потом"]))?;
            let then = self.deed(&until, &deed[then.from..])?;
            return Some(WaitPlan {
                until,
                say: Some(Target::new("")),
                then: Some(then),
            });
        }
        // «Скажи, что пора обедать», «напомни выключить плиту»: слова хозяина. Остальное
        // («скажи погоду») надо узнавать, это мозгу.
        let text = if any(next, &["что", "чтобы"]) {
            &deed[words.get(i + 1)?.from..]
        } else if any(first, &["напомни", "напомнить"]) {
            &deed[next.from..]
        } else {
            return None;
        };
        Some(WaitPlan {
            until,
            say: Some(Target::new(trim_edges(text))),
            then: None,
        })
    }

    /// Последняя часть просьбы — поиск: всё, что сказано после, относится к запросу.
    fn last_is_search(&mut self, deed: &str) -> bool {
        let mut rest = trim_edges(deed);
        for _ in 0..MAX_STEPS {
            match self.parse_joined(rest) {
                Some(Parsed {
                    tail: Some(tail), ..
                }) => rest = tail,
                last => {
                    return last.is_some_and(|p| matches!(p.kind, ActionKind::WebSearch { .. }));
                }
            }
        }
        false
    }

    /// Просьба на потом: каждая её часть понятна кодом и не зависит от того, что будет впереди.
    fn deed(&mut self, until: &WaitUntil, deed: &str) -> Option<WaitThen> {
        let deed = trim_edges(deed);
        let words = index(deed);
        let opens = any(
            words.first()?,
            &["открой", "запусти", "откройте", "открыть"],
        );
        let that = opens
            && words.len() > 1
            && words[1..]
                .iter()
                .all(|w| any(w, THAT) || any(w, &["мне", "сразу"]));
        let ask = match until {
            WaitUntil::Installed { .. } if that => return Some(WaitThen::OpenInstalled),
            WaitUntil::Closed { name, .. } if that => format!("открой {}", name.as_str()),
            WaitUntil::Downloaded { .. } if opens && words.len() == 2 => {
                match words[1].folded.as_str() {
                    "его" | "файл" | "документ" | "ее" => {
                        "открой последний скачанный файл".into()
                    }
                    "папку" | "загрузки" => "открой папку загрузки".into(),
                    _ => deed.to_owned(),
                }
            }
            _ => deed.to_owned(),
        };
        let mut rest = ask.as_str();
        for _ in 0..MAX_STEPS {
            let p = self.parse_joined(rest)?;
            // Выключение — только отдельной просьбой: после него делать уже нечего.
            if let ActionKind::System {
                op: op @ (SystemOp::Shutdown | SystemOp::Restart),
            } = p.kind
                && p.tail.is_none()
                && rest.len() == ask.len()
            {
                return Some(WaitThen::Power {
                    restart: op == SystemOp::Restart,
                });
            }
            if !can_wait(&p.kind) {
                return None;
            }
            match p.tail {
                Some(t) => rest = t,
                None => return Some(WaitThen::Ask(Target::new(&ask))),
            }
        }
        None
    }

    /// Годится ли просьба, чтобы исполнить её в срок без хозяина: каждая её часть из того, что
    /// можно отложить. На «да» надежды нет: хозяин мог разрешить удалять без вопроса. Часть, которой
    /// код не понял, он и не исполнит.
    pub fn may_run_alone(&mut self, deed: &str) -> bool {
        let mut rest = trim_edges(deed);
        for _ in 0..MAX_STEPS {
            let Some(p) = self.parse(rest) else {
                return true;
            };
            if !can_wait(&p.kind) {
                return false;
            }
            match p.tail {
                Some(t) => rest = t,
                None => return true,
            }
        }
        false
    }

    /// «Через 10 минут закрой блокнот», «в 8 вечера открой телеграм», «закрой блокнот через час».
    /// Напоминания и таймеры сюда не относятся: у них свой разбор.
    fn at_a_time(&mut self, text: &str, words: &[Word<'_>]) -> Option<WaitPlan> {
        let deed_at = (0..words.len()).find(|&i| starts_deed(words, i))?;
        if is_tell(&words[deed_at]) || words.iter().any(|w| WHEN.iter().any(|p| w.folded == p[0])) {
            return None;
        }
        let said: Vec<&str> = words.iter().map(|w| w.said).collect();
        let lead = |i: usize| words[..i].iter().all(|w| spoken::is_lead(&w.folded));
        // Время стоит в начале, перед делом, или в самом конце, после него.
        let (until, deed) = if let Some(i) = said.iter().position(|w| eq_fold(w, "через")) {
            let (secs, from, to) = duration(&said[i..])?;
            if from != 0 {
                return None;
            }
            let deed = if lead(i) && i + to == deed_at {
                &text[words[deed_at].from..]
            } else if i + to == said.len() && deed_at < i {
                &text[words[deed_at].from..words[i].from]
            } else {
                return None;
            };
            (WaitUntil::After { secs }, deed)
        } else {
            // Время целиком в конце («… в 9 вечера», «… завтра в 9») или в начале перед делом.
            let whole = |from: usize, to: usize| {
                clock_time(&said[from..to]).filter(|t| t.cut.len() == to - from)
            };
            let ending = (deed_at + 1..said.len()).find_map(|i| Some((i, whole(i, said.len())?)));
            let (t, deed) = if let Some((i, t)) = ending {
                (t, &text[words[deed_at].from..words[i].from])
            } else {
                let first = (0..deed_at).find(|&i| !spoken::is_lead(&words[i].folded))?;
                (whole(first, deed_at)?, &text[words[deed_at].from..])
            };
            let until = WaitUntil::At {
                minute: t.minute,
                either_half: t.either_half,
                tomorrow: t.tomorrow,
            };
            (until, deed)
        };
        let then = self.deed(&until, deed)?;
        // «Найди матч сегодня в 21:00»: время в конце поиска это слова запроса, а не срок.
        let ends = deed.as_ptr() as usize - text.as_ptr() as usize + deed.len() == text.len();
        if !ends && self.last_is_search(deed) {
            return None;
        }
        Some(WaitPlan {
            until,
            say: None,
            then: Some(then),
        })
    }
}

/// «Открой блокнот и скажи, когда …»: первая просьба исполняется сразу, ожидание во второй.
fn first_goes_now<'a>(text: &'a str, before: &[Word<'_>]) -> Option<(&'a str, &'a str)> {
    let (now, tail) = split_with(text, true, &mut |w| {
        let w = trim_edges(w);
        spoken::is_command_verb(w) || is_known_verb(w) || TELL.iter().any(|t| eq_fold(w, t))
    });
    let tail = tail?;
    let cut = tail.as_ptr() as usize - text.as_ptr() as usize;
    let first = before.iter().find(|w| w.from >= cut)?;
    (is_tell(first) && !before.iter().take_while(|w| w.from < cut).any(is_tell))
        .then_some((now, tail))
}

/// Одно имя, а не ещё одна просьба следом: без связок, запятых и глаголов.
#[must_use]
pub fn is_one_thing(name: &str) -> bool {
    const JOINS: &[&str] = &[
        "и",
        "а",
        "но",
        "потом",
        "затем",
        "после",
        "также",
        "and",
        "then",
    ];
    !name.trim().is_empty()
        && !name.contains([',', ';', '\n', '\r'])
        && name.split_whitespace().map(trim_edges).all(|w| {
            let folded = w.to_lowercase();
            !JOINS.contains(&&*folded)
                && !crate::compound::is_known_verb(w)
                && !crate::spoken::is_command_verb(w)
                && crate::spoken::imperative_of(&folded).is_none()
        })
}

/// Можно ли сделать это позже без хозяина: не зависит от окна впереди и не спросит «да».
fn can_wait(kind: &ActionKind) -> bool {
    kind.reversibility() == Reversibility::Reversible
        && !kind.always_asks()
        && !kind.cuts_off()
        && matches!(
            kind,
            ActionKind::OpenApp { .. }
                | ActionKind::CloseApp { .. }
                | ActionKind::MinimizeApp { .. }
                | ActionKind::MaximizeApp { .. }
                | ActionKind::FocusApp { .. }
                | ActionKind::SetSetting(_)
                | ActionKind::OpenSite { .. }
                | ActionKind::UseBrowser { .. }
                | ActionKind::WebSearch { .. }
                | ActionKind::OpenFile { .. }
                | ActionKind::System { .. }
                | ActionKind::Timer { .. }
        )
}

mod about;
mod chat_report;
mod planned;
mod words;
