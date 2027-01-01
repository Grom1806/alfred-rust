//! Доказательства дела: `need …` мозг пишет вместе с шагами, код сверяет их на `done`.
//!
//! Сошлись все, и их не меньше, чем частей в просьбе: «готово» доказано, взгляд на снимок (2-3 с) не
//! нужен. Не сошлось: дело возвращается мозгу с тем, что стоит на этом месте сейчас, до двух раз,
//! потом хозяин слышит правду. Прочитать нельзя или ничего не названо: решает взгляд, как раньше.

use alfred_desktop::Desktop;
use alfred_domain::{CheckCode, EndedBy};
use alfred_exec::{CancelToken, Clock, IntentLog, Need, Proven};

use super::Run;
use super::steps::Heard;
use crate::{TurnEngine, reply};

/// Больше доказательств одному делу не нужно.
const MAX_NEEDS: usize = 8;
/// Итог доказательства, которое не сошлось.
const MISSED: &str = "not so: code has read this place itself";
/// С чем дело возвращается мозгу.
const UNPROVEN: &str = "not finished: the proof above does not hold; do or put right only that, by \
     another way than before, or write a right `need` if that line itself is wrong; then `done`";

/// Что мозг назвал доказательством, и не сошлось ли оно в прошлый раз; первый экран дела.
#[derive(Debug, Default)]
pub(super) struct Needs(Vec<(Need, bool)>, Box<str>);

impl Needs {
    /// Дело началось с этого экрана.
    pub(super) fn start(&mut self, screen: &str) {
        self.1 = screen.into();
    }

    /// После несошедшегося мозг пишет, как правильно: прежняя запись больше не нужна.
    fn add(&mut self, need: Need) {
        self.0
            .retain(|(old, missed)| !missed && !old.same_place(&need));
        if self.0.len() < MAX_NEEDS {
            self.0.push((need, false));
        }
    }
}

impl Run<'_> {
    /// Мозг назвал, что должно найтись. Непонятное доказательством не считается: решит взгляд.
    pub(super) fn need(&mut self, line: &str) {
        if let Some(r) = self.rounds.as_mut()
            && let Some(need) = Need::parse(line)
        {
            r.needs.add(need);
        }
    }

    /// Есть ли что сверять: до сверки слова об итоге не звучат.
    pub(super) fn has_needs(&self) -> bool {
        self.rounds.as_ref().is_some_and(|r| !r.needs.0.is_empty())
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Сверить названное мозгом, если дело на этом кончается.
    pub(super) fn prove(&self, cancel: &CancelToken, run: &mut Run<'_>, ended: bool) {
        let over = ended
            && run.finished
            && !run.more
            && run.pending.is_none()
            && !run.lost_command()
            && !run.is_told()
            // Конспект код запишет сам и только потом: сейчас такого файла ещё нет.
            && run.note.is_empty()
            && !self.exec.owner_took_over();
        let Some(rounds) = run.rounds.as_ref().filter(|_| over) else {
            return;
        };
        let needs: Vec<Need> = rounds.needs.0.iter().map(|(n, _)| n.clone()).collect();
        if needs.is_empty() {
            return;
        }
        let mut told = self.exec.prove(&needs, cancel);
        for (told, need) in told.iter_mut().zip(&needs) {
            if *told == Proven::Yes && need.was_there(&rounds.needs.1) {
                *told = Proven::Blind;
            }
        }
        if cancel.is_cancelled() {
            return;
        }
        if told.iter().any(|p| matches!(p, Proven::No(_))) {
            self.unproven(&told, run);
        } else if told.iter().all(|p| *p == Proven::Yes) {
            run.checked(CheckCode::Proven);
            // Доказана может быть и одна часть просьбы из двух: тогда смотрит ещё и взгляд.
            let whole = needs.len() >= alfred_intent::parts(self.for_the_brain());
            if whole && !run.in_debt() {
                self.leaf_proven();
                run.group.take();
                if let Some(r) = run.rounds.as_mut() {
                    r.verdict().compare();
                    r.verdict().verified();
                }
            }
        }
    }

    /// Не сошлось: мозг доделывает, а если продолжать нельзя, хозяин слышит правду.
    fn unproven(&self, told: &[Proven], run: &mut Run<'_>) {
        run.checked(CheckCode::Unproven);
        // Код уже прочитал, что вышло не то: взгляд на снимок ничего не добавит.
        run.group.take();
        let allowed = self.may_return(run);
        let mut goes = false;
        if let Some(r) = run.rounds.as_mut() {
            let mut lines = Vec::new();
            for ((need, missed), told) in r.needs.0.iter_mut().zip(told) {
                *missed = matches!(told, Proven::No(_));
                if let Proven::No(now) = told {
                    // Слова из окна чужие: мозг видит их в кавычках, на диск они не идут.
                    let now = now.as_deref().map(|v| format!("now there is: {v}"));
                    lines.push((format!("need {}", need.line()), now));
                }
            }
            for (line, now) in lines {
                r.note_heard(&line, MISSED, now.as_deref().and_then(Heard::lacks));
            }
            goes = r.go_on(allowed, UNPROVEN, None);
        }
        run.more |= goes;
        if !goes {
            run.not_whole(reply::NOT_SEEN);
        }
        let _ = run.stop_for(EndedBy::Check);
    }
}
