//! Строка, которую разбор не понял, а что она значит, видно по окну впереди и по просьбе.
//!
//! `browse Фотокружок «Диафрагма»`: адреса нет, но страница с таким заголовком уже открыта, и нужен её
//! текст. `write_file пчёлы > биология |`: текста нет, но просили сохранить, значит, открытый. Раньше
//! каждая такая строка возвращалась мозгу и стоила круга, а одна просьба осталась несделанной (25.12,
//! шесть просьб из 161).

use alfred_desktop::Desktop;
use alfred_domain::{ActionKind, NewFile, WalkOp};
use alfred_exec::{Clock, IntentLog};
use alfred_intent::{beginnings, site_named};
use alfred_plan::{PlanLine, parse_line};

use super::Run;
use super::walk::step_of;
use crate::TurnEngine;
use crate::provenance::{in_his_words, mentions};

/// Начала слов, которыми просят сохранить то, что открыто.
const SAVING: &[&str] = &["сохран", "save"];
/// Начала слов о том, что уже открыто. Без них сохранить просили слова самой просьбы или сочинённое, а
/// мозг потерял текст: открытое под этим именем было бы не тем, хотя Альфред сказал бы «сохранил».
const OPENED: &[&str] = &["это", "эту", "эти", "откры", "this", "open"];
/// Начала слов, которыми просят открыть.
const OPENING: &[&str] = &["откро", "открыть", "open"];

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Разобранная строка как есть, а вместо непонятой шаг, который мозг имел в виду. И его не видно:
    /// строка уходит ему назад с причиной.
    pub(super) fn step_meant(&self, parsed: PlanLine, line: &str, run: &Run<'_>) -> PlanLine {
        match parsed {
            PlanLine::Unknown => self.guessed(line, run).unwrap_or(PlanLine::Unknown),
            PlanLine::Act(kind) if !run.on_site() => PlanLine::Act(self.in_his_sight(kind)),
            known => known,
        }
    }

    /// «Открой в новой вкладке википедию про собор и скажи высоту»: мозг читал её `browse` в невидимом
    /// браузере, отвечал верно, а вкладки хозяин так и не увидел (проба на ПК 25.12). Сайт, который
    /// просили открыть, открывается перед ним, и текст мозг берёт оттуда.
    fn in_his_sight(&self, kind: ActionKind) -> ActionKind {
        match step_of(&kind) {
            Some(WalkOp::Open(url)) if asks_to_open(&self.check_task, url.as_str()) => {
                ActionKind::OpenSite { site: url.clone() }
            }
            _ => kind,
        }
    }

    fn guessed(&self, line: &str, run: &Run<'_>) -> Option<PlanLine> {
        let (word, rest) = line.trim().split_once(char::is_whitespace)?;
        match word.to_ascii_lowercase().as_str() {
            "browse" if !run.on_site() && self.front_is_called(rest) => {
                Some(PlanLine::Act(ActionKind::ReadPage))
            }
            // «Добавь в таблицу в Полке»: `open Полка`, а Полка это папка (большие дела 25.12).
            "open" | "focus" => {
                let how = if self.exec.kept_as(rest)? {
                    "open_folder"
                } else {
                    "open_file"
                };
                let parsed = parse_line(&format!("{how} {rest}"), self.parser.catalog());
                matches!(parsed, PlanLine::Act(_)).then_some(parsed)
            }
            "write_file"
                if mentions(&self.check_task, SAVING) && mentions(&self.check_task, OPENED) =>
            {
                let place = rest.trim_end().trim_end_matches('|').trim_end();
                // Черта осталась: за ней текст, и строка не понята из-за другого.
                if place.contains('|') {
                    return None;
                }
                let whole = format!("write_file {place} | {}", NewFile::OPEN);
                let parsed = parse_line(&whole, self.parser.catalog());
                matches!(parsed, PlanLine::Act(_)).then_some(parsed)
            }
            _ => None,
        }
    }

    /// Заголовок ли это окна впереди или слова из него. Имя самой программы в нём не в счёт.
    fn front_is_called(&self, name: &str) -> bool {
        let desktop = self.exec.desktop();
        let front = desktop.foreground().ok().flatten();
        let title = front.and_then(|w| desktop.window_title(w).ok().flatten());
        title.is_some_and(|t| {
            let page = t.rsplit_once(" - ").map_or(&*t, |(page, _)| page);
            name.trim() == t.trim() || in_his_words(name, page)
        })
    }
}

/// Просит ли хозяин открыть именно этот сайт. Глагол и имя сайта стоят в одной части просьбы: в «открой
/// ютуб и узнай на википедии» википедию он только читает.
fn asks_to_open(task: &str, url: &str) -> bool {
    let mut from = 0;
    let ends = beginnings(task).into_iter().map(str::len);
    ends.chain([task.len()]).any(|end| {
        let part = &task[from..end];
        from = end;
        mentions(part, OPENING) && site_named(part, url, true)
    })
}

#[cfg(test)]
mod tests {
    use super::asks_to_open;

    #[test]
    fn a_site_is_shown_only_when_he_asks_to_open_it() {
        const PAGE: &str = "https://ru.wikipedia.org/wiki/Кёльнский_собор";
        for (task, shown) in [
            (
                "открой рядом в новой вкладке википедию про Кёльнский собор и скажи высоту",
                true,
            ),
            ("узнай на википедии высоту Кёльнского собора", false),
            ("открой ютуб и узнай на википедии высоту собора", false),
            (
                "посмотри высоту собора на википедии, потом открой ютуб",
                false,
            ),
        ] {
            assert_eq!(asks_to_open(task, PAGE), shown, "{task}");
        }
    }
}
