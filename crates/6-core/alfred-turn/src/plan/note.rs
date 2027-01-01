//! «Сделай конспект этой страницы в файл», «выпиши новые слова в файл»: мозг пишет само содержимое,
//! файл создаёт код.
//!
//! Мозг видел чужую страницу, поэтому действий ему не даётся и здесь: имя, папку и само решение
//! записать файл берёт код из слов хозяина. Файл всегда новый и текстовый, готовый не
//! заменяется. Вслух и в разговор мозга текст конспекта не идёт.

use alfred_desktop::Desktop;
use alfred_domain::{
    ActionKind, ActionOutcome, ActionRequest, Channel, NewFile, Origin, PolicyDecision, Target,
    TurnEvent,
};
use alfred_exec::{CancelToken, Clock, Detail, IntentLog, PageNote};
use alfred_plan::PlanLine;

use super::{Run, run_one};
use crate::{TurnEngine, reply};

/// Знаков заголовка страницы в имени файла.
const NAME_CHARS: usize = 60;

/// Что лежит в файле; с этого начинается его имя.
const fn kind(note: &PageNote) -> &'static str {
    if note.digest {
        "Конспект"
    } else {
        "Выписка"
    }
}

/// Имя без чужих слов.
fn plain_name(kind: &str) -> String {
    format!("{kind} страницы")
}

/// Имя файла из заголовка: только буквы, цифры и пробелы, чужое расширение им не станет.
fn file_name(kind: &str, title: &str) -> String {
    let plain: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    let words: Vec<&str> = plain.split_whitespace().collect();
    let name: String = words.join(" ").chars().take(NAME_CHARS).collect();
    if name.is_empty() {
        plain_name(kind)
    } else {
        format!("{kind} {}", name.trim_end())
    }
}

/// Где лежит файл, словами. Названия в ответе нет: заголовок страницы чужой.
fn place(note: &PageNote, detail: Option<&Detail>) -> &'static str {
    let name = match detail {
        Some(Detail::File(name)) => &**name,
        _ => "",
    };
    match note.folder {
        "документы" => " в документах",
        "загрузки" => " в загрузках",
        "" if name.ends_with(" в открытой папке") => " в открытой папке",
        _ => " на рабочем столе",
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Строка мозга, если она не часть конспекта. Мозг взялся писать файл сам: из строки
    /// берётся только текст.
    pub(super) fn note_line(&self, line: PlanLine, run: &mut Run<'_>) -> Option<PlanLine> {
        if self.smart.note().is_none() {
            return Some(line);
        }
        match line {
            PlanLine::Say(text) => run.note.push(text.replace("\\n", "\n").into()),
            PlanLine::Act(ActionKind::WriteFile { file }) => {
                // Имя с чужой страницы файлу не даётся, только сказанное хозяином.
                let name = file.name.as_str();
                if crate::provenance::named_by_owner(name, self.for_the_brain()) {
                    run.note_name = Some(name.into());
                }
                run.note.push(file.text.as_str().into());
            }
            other => return Some(other),
        }
        None
    }

    /// Записать собранный конспект. Решает защита, как о файле, о котором хозяин просил сам.
    pub(super) fn save_note(&self, cancel: &CancelToken, run: &mut Run<'_>) {
        let Some(note) = self.smart.note().filter(|_| !run.note.is_empty()) else {
            return;
        };
        if cancel.is_cancelled() || run.pending.is_some() {
            return;
        }
        let mut text = format!(
            "{}\n{}\n\n{}",
            note.title,
            note.address,
            std::mem::take(&mut run.note).join("\n")
        );
        if note.cut {
            text.push_str("\n\n");
            text.push_str(reply::NOTE_CUT);
        }
        let named = run.note_name.take();
        let name = named
            .as_deref()
            .map_or_else(|| file_name(kind(note), &note.title), str::to_owned);
        let channel = if self.remote_task {
            Channel::Remote
        } else {
            Channel::Text
        };
        let mut req = ActionRequest {
            id: self.ids.action(),
            turn: run.turn,
            kind: ActionKind::WriteFile {
                file: Box::new(NewFile {
                    name: Target::new(&name),
                    folder: Target::new(note.folder),
                    text: Target::new(&text),
                }),
            },
            origin: Origin::Owner { channel },
        };
        run.events.push(TurnEvent::Intent {
            action: req.id,
            kind: req.kind.clone(),
            has_tail: false,
        });
        let decision = self.decide(&req);
        run.events.push(TurnEvent::Policy {
            action: req.id,
            decision: decision.clone(),
        });
        if decision != PolicyDecision::Allow {
            // После «да» имя файла прозвучит и останется в разговоре: чужого заголовка в нём нет.
            if let ActionKind::WriteFile { file } = &mut req.kind
                && named.is_none()
            {
                file.name = Target::new(&plain_name(kind(note)));
            }
            let _ = self.refuse_action(req, "", &decision, run);
            return;
        }
        let (outcome, detail) = run_one(&self.exec, &req, cancel);
        if matches!(outcome, ActionOutcome::Done { .. }) {
            let what = if note.digest { "конспект " } else { "" };
            let place = place(note, detail.as_ref());
            let called = named.map_or_else(String::new, |n| format!(" «{n}»"));
            run.say(&format!("Записал {what}в файл{called}{place}."));
            if note.cut {
                run.say(reply::NOTE_CUT);
            }
            if !run.finished {
                run.say(reply::NOTE_BROKEN);
            }
        } else {
            run.say(&reply::spoken(
                &outcome,
                &req.kind,
                self.parser.catalog(),
                detail.as_ref(),
            ));
        }
        run.events.push(TurnEvent::Outcome {
            action: req.id,
            outcome,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::file_name;

    #[test]
    fn a_foreign_title_is_only_a_plain_name() {
        assert_eq!(
            file_name("Конспект", "Дроби: урок 5 / «запуск.bat»"),
            "Конспект Дроби урок 5 запуск bat"
        );
        assert_eq!(file_name("Выписка", "../.."), "Выписка страницы");
    }
}
