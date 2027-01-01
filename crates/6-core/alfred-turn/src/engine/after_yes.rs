//! Вопрос хозяину посреди дела мозга.
//!
//! «Удали старый отчёт и открой новый»: «да» исполняет только спрошенный шаг, а строки после него
//! писались под экран, которого ещё не было. Поэтому остальное мозг доделывает заново: он видит
//! свежий экран, всю просьбу и список сделанного. Согласия на следующие шаги в этом «да» нет:
//! каждый судит та же защита по тем же словам хозяина. Чужой текст, прочитанный до вопроса, остаётся
//! чужим и после «да».

use alfred_domain::{Origin, PAGE_MARK};

use super::{CancelToken, Clock, Desktop, IntentLog, TurnEngine, TurnInput, TurnReply};
use crate::{Resume, Rounds};

/// Мозгу после «да»: чего повторять нельзя и что осталось.
const NOTE: &str = "You asked the owner about one step, the owner said yes, and it is done now. \
    These steps are ALREADY DONE, do not repeat them. What you wrote after them was NOT executed: \
    look at the screen and do only what is left of the request, or just `done` if nothing is.\n";

/// То же для мозга, которому подписи с экрана не показывают.
const BLIND_NOTE: &str = "The owner said yes to the step you asked about, and it is done now. \
    What you wrote after it was NOT executed: do only what is left of the request, or just `done`.\n";

/// Дело, которое ждёт ответа хозяина на вопрос о своём шаге.
#[derive(Debug, Clone)]
pub(super) struct Deed {
    /// Слова, по которым защита судила это дело.
    told: String,
    /// Прежняя просьба, если эта была ответом на слова мозга о ней.
    answered: Option<crate::last_word::Answered>,
    /// Просьба, как её видел мозг.
    said: String,
    /// Только слова хозяина.
    words: String,
    /// Сделанное вместе со спрошенным шагом.
    steps: String,
    /// Чужие слова, которые мозг видел до вопроса.
    seen: String,
    /// Видел ли он и картинку.
    pictured: bool,
    /// Видел ли он переписку.
    letters: bool,
    /// Прочитал ли он чужой текст.
    foreign: bool,
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// План мозга спросил хозяина, а дальше в нём были ещё шаги: после «да» мозг их доделает.
    /// `said` это просьба, как её видел мозг, `words` слова хозяина. Звать после каждого дела:
    /// если вопроса не было или он последний, ничего не меняется.
    pub fn deed_waits(&mut self, (said, words): (&str, &str), rounds: &Rounds) {
        let Some((line, seen, pictured)) = rounds.asked() else {
            return;
        };
        let foreign = self
            .asked
            .as_ref()
            .is_some_and(|asked| asked.req.origin == Origin::Model { foreign_seen: true });
        let deed = Deed {
            told: self.check_task.clone(),
            answered: self.answered.clone(),
            said: said.to_owned(),
            words: words.to_owned(),
            steps: format!(
                "{}{line} - done, the owner said yes\n",
                self.checkpoint_steps(rounds)
            ),
            seen: seen.to_owned(),
            pictured,
            letters: self.exec.letters_seen(),
            foreign,
        };
        if let Some(asked) = self.asked.as_mut() {
            asked.deed = Some(Box::new(deed));
        }
    }

    /// Спрошенный шаг сделан: остальное доделает мозг ([`TurnEngine::checkpoint_resume`]).
    pub(super) fn carry_on(
        &mut self,
        deed: Deed,
        input: TurnInput<'_>,
        cancel: &CancelToken,
        reply: &mut TurnReply,
    ) {
        // Прочитанная страница чужая: после неё мозг больше ничего не делает.
        if !reply.went_well() || reply.page.is_some() || cancel.is_cancelled() {
            return;
        }
        let Deed {
            told,
            answered,
            said,
            words,
            steps,
            seen,
            pictured,
            letters,
            foreign,
        } = deed;
        self.set_check_task(&told, input.origin);
        self.answered = answered;
        self.checkpoint_carry(&words, &steps);
        self.agreed = Some(Resume {
            request: said,
            // Среди подписей могли быть имена со страницы браузера.
            screen_block: format!("{NOTE}{PAGE_MARK}\n{steps}"),
            blind_block: BLIND_NOTE.to_owned(),
            words: words.clone(),
            seen,
            pictured,
            letters,
            foreign,
        });
        self.resumed = Some(words.clone());
        reply.tail = Some(words);
    }
}
