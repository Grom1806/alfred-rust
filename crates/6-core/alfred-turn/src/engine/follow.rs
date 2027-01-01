//! Делать, пока хозяин говорит.
//!
//! «Открой последний документ и скажи, сколько в нём страниц»: первую просьбу он уже договорил, и мозг
//! берётся за неё, не дожидаясь второй. Это начало того же дела, а не отдельная просьба: когда фраза
//! дослушана, мозг получает её целиком вместе со списком сделанного ([`Resume`]), как после «да»
//! посреди дела. Раньше конца фразы исполняется только то, что ничего не меняет ([`Phrase`]).

use alfred_domain::{AppId, Origin, PAGE_MARK, TurnEvent};
use alfred_exec::Phrase;

use super::{CancelToken, Clock, Desktop, IntentLog, TurnEngine};
use crate::checkpoint::has_steps;
use crate::rest::Begun;
use crate::{PlanReply, Resume, Rounds, ScreenBuilt, TurnReply};

/// Мозгу, когда начало фразы сделано и остался её конец.
const REST: &str = "The owner was still speaking when you began: this is from the beginning of this \
    very request and is ALREADY DONE. Do not repeat it, look at the screen and do only the rest.\n";

/// То же, когда начало не доделано или фраза кончилась не так, как начиналась.
const OTHERWISE: &str = "You began before the owner finished speaking, and only now the whole \
    request is known. These steps are ALREADY DONE. Keep what the request asks for, take back what \
    it does not (close what you opened, `undo` returns a changed setting), then do what is left and \
    answer the whole request.\n";

/// Ответ на начало фразы, которого хозяин не слышал: прозвучит только то, что мозг скажет теперь.
const UNHEARD: &str = "You prepared this answer, but the owner has NOT heard it. Say it again if the \
    whole request still asks for it: ";

/// Что сделано по началу фразы, пока хозяин говорил дальше.
#[derive(Debug, Clone)]
pub struct HeadStart {
    /// Начало сделано целиком: последний шаг вышел, и ни вопроса, ни умения кода в нём не было.
    whole: bool,
    /// Шаги с итогами.
    steps: String,
    /// Что сказал мозг.
    said: String,
    /// Чужие слова, которые мозг видел.
    seen: String,
    /// Видел ли он и картинку.
    pictured: bool,
    /// Чужое, после которого остаток делается строже.
    read: Read,
    /// Окно, с которого мозг начал, и его план: вместе с остатком это способ на всю просьбу.
    first: (Option<AppId>, PlanReply),
}

/// Что прочитано в начале фразы.
#[derive(Debug, Clone, Copy)]
struct Read {
    /// Имена со страницы браузера.
    page: bool,
    /// Переписка.
    letters: bool,
    /// Чужой текст.
    foreign: bool,
}

impl HeadStart {
    /// Сделан ли хоть один шаг.
    fn did(&self) -> bool {
        has_steps(&self.steps)
    }

    /// Было ли у начала хоть что-то: шаг или ответ. Ответа хозяин ещё не слышал, а мозг свои слова
    /// помнит и сам их не повторит.
    #[must_use]
    pub fn began(&self) -> bool {
        self.did() || !self.said.is_empty()
    }

    /// Сделано ли начало целиком: тогда мозгу нужен только остаток фразы. Ответ на вопрос тоже дело.
    #[must_use]
    pub fn is_whole(&self) -> bool {
        self.whole && self.began()
    }

    /// Дело для мозга, когда фраза `words` дослушана. `request`: она же, как её увидит он.
    fn resume(&self, request: &str, words: &str, rest: bool) -> Resume {
        let note = if rest { REST } else { OTHERWISE };
        let page = if self.read.page {
            format!("{PAGE_MARK}\n")
        } else {
            String::new()
        };
        let said = match (self.said.is_empty(), rest) {
            (true, _) => String::new(),
            (false, true) => format!("You said: {}\n", self.said),
            (false, false) => format!("{UNHEARD}{}\n", self.said),
        };
        Resume {
            request: request.to_owned(),
            screen_block: format!("{note}{page}{}{said}", self.steps),
            blind_block: note.to_owned(),
            words: words.to_owned(),
            seen: self.seen.clone(),
            pictured: self.pictured,
            letters: self.read.letters,
            foreign: self.read.foreign,
        }
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Хозяин договорил просьбу `part` и говорит следующую; `phrase`: вся его фраза. Дальше мозг
    /// исполняет `part` кругами, как обычное дело, и кончает его [`Self::head_ends`].
    pub fn head_begins(&mut self, part: &str, phrase: &Phrase, cancel: &CancelToken) {
        self.sync_safety();
        self.exec.stop_with(cancel);
        self.picture.clear();
        self.resumed = None;
        self.agreed = None;
        self.smart.request_begins(self.exec.letters_seen());
        self.set_check_task(part, Origin::OWNER_VOICE);
        self.amend_reset();
        self.checkpoint_reopen();
        self.deed_is_new(part);
        // Код мог сделать начало и этой просьбы: «открой хром, найди в нём …».
        self.checkpoint_carry(part, &self.early.told(self.parser.catalog()));
        self.exec.forget_ahead();
        self.told = None;
        self.smart.begin_phrase();
        // Отметка остаётся и для всей фразы: «верни как было» после неё относится и к началу.
        let mark = self.amend.heard_mark;
        let mark = mark.unwrap_or_else(|| self.exec.undo_mark());
        self.remember_turn(part, mark, &unsaid());
        self.smart.keeps = Some(<_>::default());
        self.exec.while_said(Some(phrase.clone()));
    }

    /// Мозг кончил с началом фразы: `finished`, если сам и до конца.
    pub fn head_ends(&mut self, rounds: &Rounds, plan: &PlanReply, finished: bool) -> HeadStart {
        self.exec.while_said(None);
        self.end_rounds();
        let asked = self.awaiting_consent() || plan.pending_consent.is_some();
        // Спрошенное до конца фразы мозг решит заново, когда услышит её всю.
        self.drop_consent();
        let (seen, pictured) = self.smart.kept();
        // «Который из двух?» решится, когда мозг услышит всю фразу.
        let asked = asked || plan.text.trim_end().ends_with('?');
        let last = plan.events.iter().rev().find_map(|e| match e {
            TurnEvent::Outcome { outcome, .. } => Some(outcome.is_success()),
            _ => None,
        });
        HeadStart {
            whole: finished && !asked && last != Some(false) && !rounds.named_own(),
            steps: self.checkpoint_steps(rounds),
            said: plan.text.replace('\n', " ").trim().to_owned(),
            seen,
            pictured,
            read: Read {
                page: self.smart.paged(),
                letters: self.exec.letters_seen(),
                foreign: plan.foreign,
            },
            first: (self.smart.began_in().cloned(), plan.clone()),
        }
    }

    /// Экран для остатка `rest` фразы `whole`: мозг берётся за него в паузе, ещё не зная, всё ли
    /// сказано.
    pub fn head_screen(&mut self, whole: &str, rest: &str, head: &HeadStart) -> ScreenBuilt {
        self.smart.begun = Some(Begun::by_brain(whole, rest));
        self.screen_context_resume(&head.resume("", whole, true))
    }

    /// Фраза `whole` дослушана, её начало сделано, `rest` осталось; `None`: кончилась она не так, как
    /// начиналась, и мозг решает о ней заново. `said`: просьба, как её увидит он. Звать вместо
    /// [`Self::handle`]; дальше дело идёт как продолженное ([`Self::checkpoint_resume`]).
    pub fn head_goes_on(
        &mut self,
        (whole, said): (&str, &str),
        rest: Option<&str>,
        head: &HeadStart,
        cancel: &CancelToken,
    ) {
        self.phrase_ends(whole, cancel);
        self.checkpoint_carry(whole, &head.steps);
        self.smart.begun = rest.map(|rest| Begun::by_brain(whole, rest));
        self.smart.first = rest.map(|_| head.first.clone());
        self.agreed = Some(head.resume(said, whole, rest.is_some()));
    }

    /// Фраза `whole` дослушана, и всё в ней уже сделано.
    pub fn head_is_all(&mut self, whole: &str, cancel: &CancelToken) {
        self.phrase_ends(whole, cancel);
        self.checkpoint_done();
    }

    /// Теперь дело называется всей фразой, а шаги её начала остаются за ним.
    fn phrase_ends(&mut self, whole: &str, cancel: &CancelToken) {
        self.exec.stop_with(cancel);
        self.picture.clear();
        self.smart.request_begins(self.exec.letters_seen());
        self.set_check_task(whole, Origin::OWNER_VOICE);
        self.early.discard();
        self.amend.heard_mark = None;
        self.amend_whole(whole);
        if let Some(last) = self.amend.last.as_mut() {
            last.deed = None;
        }
    }
}

/// Хозяин ещё ничего не услышал: итог начала фразы прозвучит вместе с остальным.
const fn unsaid() -> TurnReply {
    TurnReply {
        text: String::new(),
        events: Vec::new(),
        tail: None,
        needs_brain: true,
        pending_consent: None,
        page: None,
    }
}
