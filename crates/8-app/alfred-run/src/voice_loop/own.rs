//! Умение самого Альфреда, которое мозг узнал в словах хозяина: «сделай голос поспокойнее» это
//! «говори тише». Готовая фраза умения идёт той же дорогой, что и услышанная.

use alfred_desktop::Desktop;
use alfred_ear::Recognizer;
use alfred_turn::{Clock, IntentLog};
use alfred_voice::Tts;

use super::VoiceLoop;
use crate::own_words::OwnWords;

/// Чем занят цикл с фразой умения.
#[derive(Debug, Default)]
pub(super) enum OwnTurn {
    /// Её нет.
    #[default]
    None,
    /// Мозг выбрал умение: фразы ждут конца его хода.
    Asked(Vec<Box<str>>),
    /// Фраза исполняется. Второй раз мозг умение не зовёт, иначе ход мог бы не кончиться.
    Runs,
    /// Она исполнялась, и код её не понял: дальше решает мозг.
    Missed,
}

impl OwnTurn {
    /// Можно ли мозгу в этом ходе выбрать умение.
    pub(super) const fn is_open(&self) -> bool {
        matches!(self, Self::None)
    }
}

impl<R, T, D, C, L> VoiceLoop<R, T, D, C, L>
where
    R: Recognizer,
    T: Tts,
    D: Desktop,
    C: Clock,
    L: IntentLog,
{
    /// Ход мозга кончился выбором умения: исполнить его.
    pub(super) fn run_own(&mut self) {
        let key = self.words.as_mut().and_then(|w| w.asked.take());
        let OwnTurn::Asked(phrases) = &mut self.own else {
            return;
        };
        let phrases = std::mem::take(phrases);
        let mut ran = true;
        for phrase in &phrases {
            self.own = OwnTurn::Runs;
            if let Some(text) = self.beyond_voice(phrase) {
                if let Some(cmd) = alfred_voice_records::parse_command(text) {
                    self.bank_command(cmd, text);
                } else {
                    self.whole_turn((text, text, text));
                }
            }
            ran &= matches!(std::mem::take(&mut self.own), OwnTurn::Runs);
        }
        if let (Some(words), Some(key)) = (self.words.as_mut(), key) {
            if !ran {
                words.forget(&key);
            } else if words.find(&key).is_some() {
                words.last = Some(key);
            } else if let [phrase] = &*phrases
                && self.engine.own_was_alone()
            {
                words.keep(key.clone(), phrase);
                words.last = Some(key);
            }
        }
    }

    /// Мозг уже узнавал умение в этих словах: исполнить его сразу. `true`: мозг не нужен.
    pub(super) fn known_own(&mut self, text: &str) -> bool {
        if !self.own.is_open() {
            // Готовую фразу умения код не понял.
            self.own = OwnTurn::Missed;
            return false;
        }
        // Поправка и «продолжи» относятся к прошлому делу, в беседе слова слышит собеседник.
        if self.front.is_talking()
            || self.engine.amend_waits()
            || alfred_turn::is_resume_phrase(text)
        {
            return false;
        }
        let Some(words) = self.words.as_mut() else {
            return false;
        };
        words.asked = crate::own_words::key(text);
        let Some(phrase) = words.asked.as_deref().and_then(|key| words.find(key)) else {
            return false;
        };
        self.drop_guesses();
        self.own = OwnTurn::Asked(vec![phrase.into()]);
        true
    }

    /// Знает ли код эту фразу от мозга: заранее её мозгу не отдают.
    pub(super) fn knows_own(&self, text: &str) -> bool {
        let known = |words: &OwnWords| words.find(&crate::own_words::key(text)?);
        self.words.as_ref().and_then(known).is_some()
    }

    /// Новая фраза. «Нет, не так» сразу после умения: в тех словах его больше не узнавать.
    pub(super) fn doubt_own(&mut self, text: &str) {
        if let Some(words) = self.words.as_mut()
            && let Some(key) = words.last.take()
            && self.engine.amends(text)
        {
            words.forget(&key);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use alfred_plan::OwnSkill;

    use crate::looks::Stands;

    /// Остальные умения исполняет движок, его проверка рядом с ним.
    #[test]
    fn the_loop_understands_every_skill_phrase_of_its_own() {
        let stands = Stands {
            picture: false,
            figure: false,
        };
        for (skill, phrase) in OwnSkill::phrases() {
            let known = match skill.split(' ').next().unwrap() {
                "voice" => crate::manner::asked(phrase).is_some(),
                "hide" | "show" => crate::looks::asked(phrase, stands).is_some(),
                "answers" => crate::lively::asked(phrase).is_some(),
                "records" => alfred_voice_records::parse_command(phrase).is_some(),
                _ => true,
            };
            assert!(known, "{phrase}");
        }
    }
}
