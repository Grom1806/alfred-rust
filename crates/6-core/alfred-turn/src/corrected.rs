//! Поправка хозяина меняет выученное: прежний способ снимается, а что было не так и чем
//! исправлено, записывается в дневник опыта.
//!
//! Сам ремонт способом не становится: он чинит сделанное, а не делает дело с начала. Новый способ
//! докажут следующие такие же просьбы ([`alfred_plan_cache::SkillBook::doubt`]) или урок.

use alfred_desktop::Desktop;
use alfred_domain::{ActionKind, Channel, Origin, TurnEvent, kept_out};
use alfred_exec::{Clock, IntentLog};
use alfred_intent::{amended, mentions, only_number};
use alfred_methods::Experience;

use crate::{PlanReply, TurnEngine, TurnInput, TurnReply};

/// Последнее дело, сделанное мозгом или выученным способом.
#[derive(Debug, Clone)]
pub(crate) struct Deed {
    /// Просьба без поправок к ней.
    pub(crate) ask: String,
    /// Программа, в которой делалось: ключ книги навыков.
    app: String,
    /// Делал ли его `draw`: у него своя книга приёмов.
    drew: bool,
    /// Чем сделано, строками плана. Пусто: хранить их нельзя.
    done: Vec<Box<str>>,
    /// Запись дневника о нём, если она есть.
    noted: Option<Experience>,
}

/// Исправлена ли сама просьба: названное неверным стояло в ней, или сказано другое число. Способ
/// тогда ни при чём: сказали «кот», а хотели «пёс».
pub(crate) fn asked_otherwise(ask: &str, fix: &str, wrong: Option<&str>) -> bool {
    wrong.map_or_else(
        || only_number(fix) && amended(ask, fix, None).is_some(),
        |w| mentions(ask, w),
    )
}

/// Хозяин подтверждает сделанное, и больше ничего.
fn approves(text: &str, aloud: bool) -> bool {
    // «Верно?» спрашивает, а не подтверждает.
    if text.contains('?') {
        return false;
    }
    let low = text.to_lowercase().replace('ё', "е");
    let words: Vec<&str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    // В услышанном знаков нет: одно «верно» вслух может быть и вопросом.
    if aloud && words.len() == 1 {
        return false;
    }
    [
        "да так",
        "да верно",
        "да правильно",
        "верно",
        "все верно",
        "правильно",
        "все правильно",
        "вот так",
        "вот так верно",
        "вот так правильно",
        "вот так и надо",
        "так и надо",
        "теперь верно",
        "теперь правильно",
    ]
    .contains(&words.join(" ").as_str())
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Последнюю просьбу делает мозг или выученный способ, а не разбор фразы.
    pub(crate) fn deed_done(&mut self, plan: &PlanReply) {
        let app = self.smart.app_key().to_owned();
        self.deed_in(app, plan.lines.iter().any(|l| l.starts_with("draw ")));
        // Ремонт и хвост сорванного способа не дело с начала.
        let last = self.amend.last.as_ref().filter(|l| !l.mixed);
        let Some(ask) = last.and_then(|l| Some(l.deed.as_ref()?.ask.clone())) else {
            return;
        };
        if self.smart.broken.as_deref() == Some(&*ask) {
            return;
        }
        let keep = self.may_keep(&ask, plan);
        if let Some(deed) = self.amend.last.as_mut().and_then(|l| l.deed.as_mut()) {
            deed.done = if keep { plan.lines.clone() } else { Vec::new() };
        }
    }

    /// Разобранная кодом просьба, которую исполнил `draw`, мог сделать и выученный приём.
    pub(crate) fn deed_drawn(&mut self, events: &[TurnEvent]) {
        let draws = |e: &TurnEvent| {
            matches!(
                e,
                TurnEvent::Intent {
                    kind: ActionKind::Draw { .. },
                    ..
                }
            )
        };
        if events.iter().any(draws) {
            let app = self.exec.foreground_app();
            self.deed_in(
                app.map_or_else(String::new, |a| a.as_str().to_owned()),
                true,
            );
        }
    }

    fn deed_in(&mut self, app: String, drew: bool) {
        if let Some(l) = self.amend.last.as_mut() {
            let ask = &l.request;
            let deed = l.deed.get_or_insert_with(|| Deed {
                ask: ask.clone(),
                app,
                drew,
                done: Vec::new(),
                noted: None,
            });
            deed.drew |= drew;
        }
    }

    /// «Верно», «да, так» о только что сделанном: новый способ вместо забракованного получил голос
    /// хозяина. `None`: такого способа нет, слова идут обычным путём.
    pub(crate) fn owner_approved(&mut self, input: TurnInput<'_>) -> Option<TurnReply> {
        let Origin::Owner { channel } = input.origin else {
            return None;
        };
        if !approves(input.text, channel == Channel::Voice) {
            return None;
        }
        let deed = self.amendable()?.deed.clone()?;
        let book = self.smart.book.as_mut();
        let way = book.is_some_and(|b| b.vouch(&deed.ask, &deed.app));
        let drawn = deed.drew && self.exec.drawing_approved();
        (way || drawn).then(|| self.plain_reply(input, "Хорошо."))
    }

    /// Дело записано в дневник: по записи потом видно, что поправил хозяин.
    pub(crate) fn deed_noted(&mut self, one: &Experience) {
        if let Some(deed) = self.amend.last.as_mut().and_then(|l| l.deed.as_mut()) {
            deed.noted = Some(one.clone());
        }
    }

    pub(crate) fn forget_noted(&mut self) {
        self.amend.fixing = None;
        if let Some(deed) = self.amend.last.as_mut().and_then(|l| l.deed.as_mut()) {
            deed.noted = None;
        }
    }

    /// Хозяин прямо назвал сделанное неверным словами `said`.
    pub(crate) fn owner_corrected(&mut self, said: &str) {
        let Some(deed) = self.amend.last.as_ref().and_then(|l| l.deed.clone()) else {
            return;
        };
        self.leaf_corrected(&deed.ask, said);
        let now = crate::smart::now_secs();
        let done: Vec<&str> = deed.done.iter().map(|l| &**l).collect();
        if let Some(book) = self.smart.book.as_mut() {
            let _ = book.doubt(&deed.ask, &deed.app, &done, now);
        }
        self.exec.way_corrected(&deed.app, &deed.ask, deed.drew);
        // Ремонт может и не дойти до конца: что так нельзя, записано сразу.
        if let Some(was) = deed.noted.filter(|_| !kept_out(said)) {
            self.keep_note(was.amended(said, None));
            self.amend.fixing = Some((said.to_owned(), was));
        }
    }

    /// Мозг закончил исправлять по словам хозяина: записать, чем исправлено.
    pub(crate) fn correction_done(&mut self, plan: &PlanReply) {
        let Some((said, was)) = self.amend.fixing.take() else {
            return;
        };
        if let Some(now) = self.experience_of(&said, plan, alfred_methods::WORK)
            && now.app == was.app
        {
            let one = was.amended(&said, Some(&now));
            self.deed_noted(&one);
            self.keep_note(one);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::approves;

    #[test]
    fn a_question_is_not_a_yes() {
        assert!(approves("Верно", false) && !approves("Верно?", false));
        // Услышанное приходит без знаков.
        assert!(!approves("верно", true) && !approves("правильно", true));
        assert!(approves("да верно", true) && approves("всё верно", true));
    }
}
