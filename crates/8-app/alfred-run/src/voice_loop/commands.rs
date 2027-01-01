//! Команды банка голоса, удаление записей с подтверждением, навыки.

use std::time::Instant;

use alfred_desktop::Desktop;
use alfred_domain::Origin;
use alfred_ear::Recognizer;
use alfred_turn::{CancelToken, Clock, IntentLog, SkillRun, TurnReply};
use alfred_voice::{MannerStep, Tts};
use alfred_voice_records::Command;

use super::{DELETE_CONFIRM_TTL, VoiceLoop};
use crate::{LoopEvent, manner};

impl<R, T, D, C, L> VoiceLoop<R, T, D, C, L>
where
    R: Recognizer,
    T: Tts,
    D: Desktop,
    C: Clock,
    L: IntentLog,
{
    /// «Сколько записей голоса» и «удали мои записи голоса»: отвечает цикл, ход не нужен.
    /// Звук самой команды в банк не идёт.
    pub(super) fn bank_command(&mut self, cmd: Command, heard: &str) {
        if matches!(cmd, Command::Pause | Command::Resume) {
            let phrase = self.switch_recording(cmd == Command::Pause);
            self.say_bank(&phrase, heard);
            return;
        }
        let first = self.first_count();
        let phrase = match self.notes.as_mut() {
            None if first == 0 => alfred_voice_records::disabled_phrase().to_owned(),
            _ if cmd == Command::Delete => {
                self.pending_delete = Some(Instant::now());
                alfred_voice_records::confirm_delete_phrase().to_owned()
            }
            None => format!("Записей голоса: {first}, это фразы первого знакомства."),
            // Редкая команда: ждём, пока принятое дойдёт до диска, чтобы счёт был честным.
            Some(n) => {
                n.bank().flush();
                alfred_voice_records::count_phrase(&n.bank().stats())
            }
        };
        self.say_bank(&phrase, heard);
    }

    /// «Говори медленнее», «повтори помедленнее». `false`: просят громче, а громче голос не может.
    pub(super) fn speaks_otherwise(&mut self, asked: manner::Asked, heard: &str) -> bool {
        let moved = self.front.manner.step(asked.step);
        if !moved && asked.step == MannerStep::Louder {
            return false;
        }
        #[cfg(feature = "brain")]
        self.drop_guesses();
        // Просили повторить: сам повтор и покажет, что голос стал другим.
        let again = self.front.last_said().filter(|_| asked.again);
        let text = again.unwrap_or_else(|| manner::answer(asked.step, moved).to_owned());
        self.sound(&text, heard);
        true
    }

    /// «Отвечай коротко и одинаково», «отвечай по-разному». `false`: фраза о другом.
    pub(super) fn answers_otherwise(&mut self, heard: &str) -> bool {
        let Some((lively, same)) = self.front.lively.as_ref().zip(crate::lively::asked(heard))
        else {
            return false;
        };
        lively.keep_same(same);
        #[cfg(feature = "brain")]
        self.drop_guesses();
        self.sound(crate::lively::answer(same), heard);
        true
    }

    /// «Не показывай это», «верни точки». `false`: фраза о другом.
    pub(super) fn looks_otherwise(&mut self, heard: &str) -> bool {
        let Some(looks) = self.front.looks_asked(heard) else {
            return false;
        };
        #[cfg(feature = "brain")]
        self.drop_guesses();
        self.front.emit(LoopEvent::Looks(looks));
        self.sound(looks.answer(), heard);
        true
    }

    /// «Напиши привет и дальше говори потише»: дело без последней просьбы и сама эта просьба, если
    /// она о голосе, об ответах или о виде. Иначе слова о голосе печатались бы вместе с приветом.
    pub(super) fn asks_after<'a>(&self, text: &'a str) -> (&'a str, Option<&'a str>) {
        const LINKS: &[&str] = &["и", "а", "потом", "затем", "дальше", "теперь", "еще", "ещё"];
        /// Начала слов, за которыми идёт чужой текст.
        const TEXTS: &[&str] = &[
            "напиш",
            "допиш",
            "запиш",
            "впиш",
            "напечат",
            "набер",
            "отправ",
            "ответ",
            "перешл",
            "пошл",
            "скин",
            "передай",
            "скаж",
            "сообщ",
            "перевед",
            "поздрав",
            "напомн",
            "запомн",
        ];
        // «Напиши: сиди и говори тише»: это слова письма, а не просьба.
        if text.contains([':', '«', '"']) {
            return (text, None);
        }
        // Вслух двоеточия нет: «напиши маме не жди и говори тише» отличает только «дальше» или
        // «теперь». Без них решает мозг, целое письмо важнее.
        let low = text.to_lowercase();
        let writes = low
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| TEXTS.iter().any(|start| w.starts_with(start)));
        let is_link = |w: &str| LINKS.contains(&w.to_lowercase().as_str());
        let turns = |w: &str| matches!(&*w.to_lowercase(), "дальше" | "теперь");
        for (at, _) in text.rmatch_indices(' ') {
            let (mut deed, mut ask) = (&text[..at], &text[at + 1..]);
            let mut linked = false;
            while let Some((word, next)) = ask.split_once(' ').filter(|(w, _)| is_link(w)) {
                linked |= !writes || turns(word);
                ask = next.trim_start();
            }
            let own = manner::asked(ask).is_some()
                || crate::lively::asked(ask).is_some()
                || self.front.looks_asked(ask).is_some();
            if linked && own {
                while let Some((rest, _)) = deed.rsplit_once(' ').filter(|(_, w)| is_link(w)) {
                    deed = rest.trim_end();
                }
                return (deed.trim_end_matches([',', '.']), Some(ask));
            }
        }
        (text, None)
    }

    /// «Не записывай мой голос» и «записывай снова». Ещё не записанное при запрете пропадает.
    fn switch_recording(&mut self, pause: bool) -> String {
        let Some(n) = self.notes.as_mut().filter(|n| !n.bank().is_off()) else {
            // Банк выключен переменной `ALFRED_VOICEBANK=0`: голосом его не включить.
            return alfred_voice_records::disabled_phrase().to_owned();
        };
        let saved = n.bank().set_paused(pause).is_ok();
        if pause {
            n.forget();
        }
        self.front.capture_audio(!pause);
        alfred_voice_records::recording_phrase(pause, saved)
    }

    /// Ответ на вопрос об удалении записей. Удаляет только «да» в срок; любая другая фраза
    /// отменяет вопрос. `false`: фраза не ответ, разбирать её как обычную.
    pub(super) fn answer_delete(&mut self, asked: Instant, heard: &str) -> bool {
        let phrase = if alfred_turn::is_yes(heard) {
            let first = self.first_count();
            match self.notes.as_mut() {
                _ if asked.elapsed() > DELETE_CONFIRM_TTL => alfred_turn::QUESTION_STALE.to_owned(),
                notes => {
                    let mut count = first;
                    let mut left = 0;
                    if let Some(n) = notes {
                        n.bank().flush();
                        count += n.bank().stats().total();
                        n.forget();
                        n.bank().clear();
                        n.bank().flush();
                        left = n.bank().stats().total();
                    }
                    let erased = self.first.as_ref().is_none_or(|f| f.erase().is_ok());
                    if left == 0 && erased {
                        alfred_voice_records::deleted_phrase(count)
                    } else {
                        "Не все записи удалось удалить.".to_owned()
                    }
                }
            }
        } else if alfred_turn::is_consent_answer(heard) {
            "Хорошо, записи оставляю.".to_owned()
        } else {
            return false;
        };
        self.say_bank(&phrase, heard);
        true
    }

    /// Сколько лежит записей первого знакомства.
    fn first_count(&self) -> usize {
        self.first
            .as_ref()
            .map_or(0, alfred_voice_records::FirstPhrases::count)
    }

    pub(super) fn say_bank(&mut self, phrase: &str, heard: &str) {
        self.front.begin_turn();
        let cancel = self.front.cancel.clone();
        self.front.say(phrase, &cancel);
        self.front.finish_speech(&cancel);
        self.front.end_turn();
        self.hearing.after_turn(heard, true);
    }

    /// Выученный навык: исполняется кодом, без мозга и без токенов. `true` — фраза обработана.
    /// Сбой навыка отдаёт фразу мозгу в том же ходу.
    pub(super) fn try_skill(&mut self, text: &str, cancel: &CancelToken) -> bool {
        let run = self
            .engine
            .run_skill_from(text, Origin::OWNER_VOICE, cancel);
        self.skill_ran(text, run, cancel)
    }

    /// То же для остатка `rest` фразы `whole`, начало которой сделал код (`reply`).
    pub(super) fn try_skill_rest(
        &mut self,
        (whole, rest): (&str, &str),
        reply: &TurnReply,
        cancel: &CancelToken,
    ) -> bool {
        let owner = Origin::OWNER_VOICE;
        let run = self
            .engine
            .run_skill_rest((whole, rest), reply, owner, cancel);
        self.skill_ran(rest, run, cancel)
    }

    #[cfg_attr(not(feature = "brain"), allow(unused_variables))]
    fn skill_ran(&mut self, text: &str, run: SkillRun, cancel: &CancelToken) -> bool {
        match run {
            SkillRun::Miss => false,
            SkillRun::Done(plan) => {
                #[cfg(feature = "brain")]
                if let Some(b) = self.brain.as_mut() {
                    b.done_without(text, &plan.events);
                }
                // Спекуляция мозга по этой фразе больше не нужна.
                #[cfg(feature = "brain")]
                self.drop_guesses();
                self.forward(&plan.events);
                self.front.say(&plan.text, cancel);
                if let Some(read) = plan.aloud() {
                    self.front.say(&read, cancel);
                }
                true
            }
            SkillRun::Failed(plan) => {
                // Догадка не знает, что способ успел сделать: мозг ответит заново, по новому экрану.
                #[cfg(feature = "brain")]
                self.drop_guesses();
                self.forward(&plan.events);
                false
            }
        }
    }
}
