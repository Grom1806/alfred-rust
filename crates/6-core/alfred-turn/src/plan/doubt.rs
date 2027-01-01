//! Сомнение в конце дела: сперва спросить того, кто его вёл, а не хозяина.
//!
//! Строка сорвалась, мозг сделал то же другой и кончил дело, а код замены не узнаёт: громкость не
//! пошла командой и встала числом, кнопки «ОК» не нашлось, потому что окно уже закрыл Enter. На
//! снимке этого не видно, и хозяин слышал «Не смог проверить, что получилось, посмотрите сами» о
//! верном деле (24.12: 11 срывов из 103). Что чем заменено, знает мозг: он читал итог сорванной
//! строки и сам писал следующую. Поэтому один раз за дело она называется ему ещё раз. Повторил
//! `done`: дело кончено, и звучат слова, которые уже были сказаны. И правда забыл: доделает или сам
//! скажет, чего нет.
//!
//! Хозяин слышит о сомнении, только когда спросить нельзя (предел дела, личное окно) или когда после
//! вопроса пропало что-то ещё. Мозг сорвался на самом вопросе: дело уже кончено, и звучит готовый
//! итог ([`Rounds::last_words`]).

use alfred_desktop::Desktop;
use alfred_exec::{Clock, IntentLog};

use super::verdict::UNVERIFIED;
use super::{PlanReply, Rounds, Run};
use crate::TurnEngine;

/// Чем кончить верное дело. Слова мозга уже есть и ждут ответа, уже прозвучали, или их ещё не было, а
/// итог мог назвать и код: дважды хозяин его не слышит.
const WAIT: &str = "write only `done`, he hears your last words then";
const HEARD: &str = "write only `done`, he has heard your words";
const NONE: &str = "write `done`, `say` only what he has not heard yet";

/// Вопрос мозгу об одном деле.
#[derive(Debug, Default)]
pub(super) struct Doubt {
    /// Круг, в конце которого спросили (0: ещё не спрашивали).
    asked: u32,
    /// Слова мозга, которые хозяин услышит, когда дело кончится; новые слова их сменяют.
    words: String,
    /// Круг, в конце которого хозяин уже знал итог дела (0: ещё не знал).
    told: u32,
    /// Вопрос ещё без ответа: пропало ли что-то и прошёл ли последний шаг, никто не видел.
    unseen: bool,
}

impl Rounds {
    /// Спросить ещё можно: один раз за дело, и ответу есть куда прийти.
    fn may_ask(&self) -> bool {
        self.doubt.asked == 0 && !self.is_last()
    }

    /// Спросили только что, или этот круг и есть ответ.
    pub(super) const fn doubted(&self) -> bool {
        self.doubt.asked > 0 && self.doubt.asked + 1 >= self.number()
    }

    /// Вопрос задан, а круг на него ещё не начался.
    pub(super) const fn asks(&self) -> bool {
        self.doubt.asked > 0 && self.doubt.asked == self.number()
    }

    /// Круги оборвались: мозг замолчал или хозяин занял окно. Найденное до того хозяин ещё не слышал.
    /// Отдаёт эти слова и дописывает их к `plan`, имена из папки кладёт в [`PlanReply::page`].
    pub fn untold(&mut self, plan: &mut PlanReply) -> Option<String> {
        self.hush.untold(plan)
    }

    /// Кругов больше не будет. Если дело кончилось на самом вопросе (мозг его не взял, сорвался на нём,
    /// или окно занял хозяин), итог уже готов, и хозяин слышит его, а не сбой мозга. Отдаёт то, что ещё
    /// не прозвучало, и дописывает к `plan`; пусто: он всё слышал. `None`: дело кончилось не на вопросе.
    pub fn last_words(&mut self, plan: &mut PlanReply) -> Option<String> {
        let mut words = String::new();
        if self.asks() {
            words = std::mem::take(&mut self.doubt.words);
            if self.doubt.unseen {
                join(&mut words, UNVERIFIED);
            }
        }
        let known = self.doubt.told > 0 && self.doubt.told == self.number();
        if words.is_empty() && !known {
            return None;
        }
        join(&mut plan.text, &words);
        Some(words)
    }
}

fn join(text: &mut String, more: &str) {
    if !text.is_empty() && !more.is_empty() {
        text.push(' ');
    }
    text.push_str(more);
}

impl Run<'_> {
    /// Мозг ответил, что всё сделано, и новых шагов нет: смотреть второй раз не на что.
    pub(super) fn confirmed(&self) -> bool {
        self.rounds.as_ref().is_some_and(|r| r.doubted())
            && self.actions == 0
            && !self.in_debt()
            && !self.lost_command()
    }

    /// Мозг говорит заново: прежние слова больше не нужны, и о спрошенном шаге он сказал сам.
    pub(super) fn drop_words(&mut self) {
        if let Some(r) = self.rounds.as_mut() {
            let asked = r.doubt.asked;
            r.doubt = Doubt {
                asked,
                ..Doubt::default()
            };
        }
    }

    /// Дело кончается: слова, которые ждали ответа мозга, снова на очереди.
    pub(super) fn take_words_back(&mut self) {
        let (over, answered) = (self.confirmed(), self.finished);
        let Some(r) = self.rounds.as_mut() else {
            return;
        };
        let words = std::mem::take(&mut r.doubt.words);
        if over && (r.doubt.told > 0 || r.doubt.unseen || !words.is_empty()) {
            r.doubt.told = r.number();
            // Мозг оборвался, не сказав, всё ли вышло.
            if r.doubt.unseen && !answered {
                r.verdict().weak_step();
            }
        }
        if !words.is_empty() {
            self.held.add(&words);
        }
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Дело кончается сомнением: вернуть его мозгу с вопросом. Ложь: сомневаться не в чем или
    /// спросить нельзя, и тогда о сомнении слышит хозяин ([`Run::close_verdict`]).
    pub(super) fn asks_if_done(&self, run: &mut Run<'_>) -> bool {
        let lost = run.lost_names();
        let weak = run.rounds.as_mut().is_some_and(|r| r.verdict().is_weak());
        let gone = run.rounds.as_mut().map(|r| r.verdict().gone_names());
        let gone = gone.unwrap_or_default();
        let open = !run.more && run.pending.is_none() && !run.is_told() && !run.held.admitted();
        let may = open && run.rounds.as_ref().is_some_and(|r| r.may_ask());
        if !may || lost.is_empty() && !weak {
            return false;
        }
        // Свои строки мозг помнит и без экрана, а что показало окно, без экрана не узнать.
        let goes = if lost.is_empty() {
            self.may_go_on()
        } else {
            self.may_return(run)
        };
        if !goes {
            return false;
        }
        let spoke = run.held.spoke();
        let words = run.held.take().unwrap_or_default();
        let end = match (words.is_empty(), spoke) {
            (false, _) => WAIT,
            (true, true) => HEARD,
            (true, false) => NONE,
        };
        run.forgive();
        run.more = true;
        if let Some(r) = run.rounds.as_mut() {
            r.note("done", &question(&lost, &gone, end));
            r.doubt = Doubt {
                asked: r.number(),
                words,
                told: if spoke { r.number() } else { 0 },
                unseen: true,
            };
            // Вслепую мозг окна не увидит: недоказанное в нём так и останется сомнением.
            if !r.goes_blind() {
                r.shows_itself(weak);
            }
        }
        true
    }
}

/// Вопрос мозгу; `lost`: строки, замены которым не видно, `gone`: шаги, которых не вернуть и никто не
/// видел. О них мозг только смотрит: второе письмо хуже слов «не вижу, ушло ли». «Позвонить» и «Удалить
/// строку» такими не считаются, поэтому про второй раз сказано и в обычном вопросе.
fn question(lost: &str, gone: &str, end: &str) -> String {
    if !gone.is_empty() {
        let also = if lost.is_empty() {
            String::new()
        } else {
            format!(". {lost} did not run: if he still needs it, `say` that too")
        };
        format!(
            "not the end yet: nobody could tell whether {gone} went through, and it cannot be taken \
             back. Write no more steps, only look at the window below. If you see there that it went \
             through: {end}. If you do not: `say` that you did it and do not see whether it went \
             through{also}"
        )
    } else if lost.is_empty() {
        format!(
            "not the end yet: nobody could tell what your last steps gave, look at the window below \
             yourself. If all he asked for is there: {end}. Only if you see a part is missing: do \
             just that, the steps marked done are done. Never send, call or delete a second time"
        )
    } else {
        format!(
            "not the end yet: {lost} did not run, and the code sees nothing later in its place. If a \
             later step did the same, or it is not needed: {end}. Only if you see it is still \
             missing: do just that, another way, or `say` it cannot be done"
        )
    }
}
